//! SpaceBench v2 Phase 5a — 12-State Joseph-Form ES-EKF / MEKF V&V Suite.
//!
//! Verifies:
//! 1. **Exact Finite-Difference Jacobian Verification:** Verifies every column of
//!    continuous dynamics Jacobian `F` (including `-omega_d_dot x p_com`), DragonEye
//!    LIDAR Jacobian `H_lidar` (exact CoM-to-ring lever arm), and Optical PDT
//!    position Jacobian `H_optical_pos` against central finite differences (`< 1e-6`).
//! 2. **Exact Same-Epoch NEES Statistical Consistency (`N = 20` independent runs):**
//!    Evaluates 12-state CoM Normalized Estimation Error Squared at identical epochs
//!    and verifies the 20-run ensemble average lies inside the exact 95% two-sided
//!    chi-squared bounds `[9.94919, 14.24012]` (`chi^2(240) / 20`).
//! 3. **Orbital Eclipse + 20 s LIDAR Dropout Recovery & Spike Gating:** Verifies
//!    strict Cholesky SPD covariance and 3-sigma tracking across a 20 s complete
//!    relative-sensor blackout in Earth umbra, rapid re-convergence on recovery,
//!    and Mahalanobis rejection of `+0.34 m` saturation spikes & non-finite inputs.
//! 4. **Full-Field Hash Coverage:** Every field of `EsEkf12` (including `config`,
//!    `last_tick`, `last_imu`, nominal state, `cov`, and counters) is verified
//!    mutation-sensitive in `hash_esekf_state`.

use spacebench_core::{DT, FNV_OFFSET, Wrench};
use spacebench_dock2::esekf::{
    ESEKF_DIM, EsEkf12, EsEkfConfig, TargetOrbitalContext, hash_esekf_state, quat_log,
};
use spacebench_dock2::scenario2::{
    ESTIMATE_CHASER_RING_BODY_M, ESTIMATE_TARGET_RING_IN_D_M, compute_dock2_kinematics,
    generate_as_flown_scenario, initial_state_from_scenario,
};
use spacebench_dock2::sensors::{
    ImuMeasurement, LidarMeasurement, RelNavSensorSuite, SensorStatus, SensorSuiteConfig,
};
use spacebench_env::atmosphere::drag_accel;
use spacebench_env::attitude_env::evaluate_iss_tea_attitude_with_accel;
use spacebench_env::constants::{MU_EARTH_M3_S2, R_EARTH_WGS84_M};
use spacebench_env::gravity::total_gravity_accel;
use spacebench_env::math::{
    quat_conj, quat_exp, quat_mul, quat_normalize, quat_rotate_inv, vec_add, vec_cross, vec_norm,
    vec_scale, vec_sub,
};
use spacebench_env::propagator::rk4_step_relative_6dof;
use spacebench_env::srp_eclipse::{EclipseRegime, srp_accel};

const DEG: f64 = core::f64::consts::PI / 180.0;

fn splitmix64(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn rand_normal(s: &mut u64) -> f64 {
    let u1 = (((splitmix64(s) >> 12) as f64) + 0.5) * (1.0 / 4_503_599_627_370_496.0);
    let u2 = (((splitmix64(s) >> 12) as f64) + 0.5) * (1.0 / 4_503_599_627_370_496.0);
    libm::sqrt(-2.0 * libm::log(u1)) * libm::cos(2.0 * core::f64::consts::PI * u2)
}

fn true_com_in_d(
    state: &spacebench_env::propagator::Relative6DofState,
    q_d_to_eci: &[f64; 4],
    omega_d_in_d: &[f64; 3],
) -> ([f64; 3], [f64; 3]) {
    let p_com_d = quat_rotate_inv(q_d_to_eci, &state.rel_position);
    let v_rel_d = quat_rotate_inv(q_d_to_eci, &state.rel_velocity);
    let v_com_d = vec_sub(&v_rel_d, &vec_cross(omega_d_in_d, &p_com_d));
    (p_com_d, v_com_d)
}

fn perturb_ekf(base: &EsEkf12, col: usize, eps: f64) -> EsEkf12 {
    let mut e = *base;
    match col {
        0..=2 => e.p_com_d_hat[col] += eps,
        3..=5 => e.v_com_d_hat[col - 3] += eps,
        6..=8 => {
            let mut dth = [0.0; 3];
            dth[col - 6] = eps;
            e.q_body_to_d_hat = quat_normalize(&quat_mul(&e.q_body_to_d_hat, &quat_exp(&dth)));
        }
        9..=11 => e.b_g_hat[col - 9] += eps,
        _ => unreachable!(),
    }
    e
}

#[test]
fn vv_p5_esekf_finite_difference_jacobians() {
    let mut cfg = EsEkfConfig::FLIGHT_DEFAULT;
    cfg.ring_offset_body_m = [4.0, 0.25, -0.15];
    cfg.target_ring_in_d_m = [-5.0, 0.10, -0.05];

    let q0 = quat_normalize(&quat_exp(&[0.14, -0.22, 0.31]));
    let ekf = EsEkf12::from_com_state(
        cfg,
        [-26.5, 1.4, -0.85],
        [0.18, -0.04, 0.03],
        q0,
        [1.2e-4, -0.8e-4, 0.5e-4],
        0.1,
        0.01,
        0.01,
        1e-5,
    );

    let imu = ImuMeasurement {
        omega_body_meas: [0.015, -0.022, 0.009],
        specific_force_body_meas: [-0.08, 0.03, -0.02],
        gyro_bias_rad_s: [0.0; 3],
    };
    let ctx = TargetOrbitalContext {
        target_pos_eci_m: [-3_439_960.5, -3_514_320.2, 4_675_675.4],
        q_d_to_eci: quat_normalize(&quat_exp(&[0.35, -0.45, 0.25])),
        omega_d_in_d: [0.0004, -0.00113, 0.0002],
        omega_d_dot_in_d: [2.5e-5, -1.8e-5, 3.1e-5],
        target_nongrav_accel_d_m_s2: [-1.2e-5, 3.0e-6, -2.0e-6],
    };

    let (_, f_ana) = ekf.continuous_dynamics_and_jacobian(&imu, &ctx);
    let (_, h_lidar_ana) = ekf
        .lidar_prediction_and_jacobian()
        .expect("valid LIDAR geometry");
    let (_, h_opt_ana) = ekf.optical_pos_prediction_and_jacobian();

    let eps = 1.0e-6_f64;
    let mut max_f_err = 0.0_f64;
    let mut max_lidar_err = 0.0_f64;
    let mut max_opt_err = 0.0_f64;

    // 1. Central finite-difference check of F (rows 0..6 and attitude rate rows 6..9):
    let dt_probe = 1.0e-4_f64;
    let mut e_base_step = ekf;
    e_base_step.propagate(&imu, &ctx, dt_probe);

    for col in 0..ESEKF_DIM {
        let ep = perturb_ekf(&ekf, col, eps);
        let em = perturb_ekf(&ekf, col, -eps);

        // Velocity dynamics (rows 3..6) via continuous_dynamics_and_jacobian:
        let (ap, _) = ep.continuous_dynamics_and_jacobian(&imu, &ctx);
        let (am, _) = em.continuous_dynamics_and_jacobian(&imu, &ctx);
        for row in 0..3 {
            let num_p = (ep.v_com_d_hat[row] - em.v_com_d_hat[row]) / (2.0 * eps);
            let err_p = (num_p - f_ana[row][col]).abs();
            if err_p > max_f_err {
                max_f_err = err_p;
            }
            let num_v = (ap[row] - am[row]) / (2.0 * eps);
            let err_v = (num_v - f_ana[3 + row][col]).abs();
            if err_v > max_f_err {
                max_f_err = err_v;
            }
        }

        // Attitude kinematics (rows 6..9): d(dtheta)/dt = (log(q_base(dt)^* q_pert(dt)) - dtheta(0)) / dt
        let mut ep_s = ep;
        let mut em_s = em;
        ep_s.propagate(&imu, &ctx, dt_probe);
        em_s.propagate(&imu, &ctx, dt_probe);
        let dth_p = quat_log(&quat_mul(&quat_conj(&e_base_step.q_body_to_d_hat), &ep_s.q_body_to_d_hat));
        let dth_m = quat_log(&quat_mul(&quat_conj(&e_base_step.q_body_to_d_hat), &em_s.q_body_to_d_hat));
        let mut dth0_p = [0.0; 3];
        let mut dth0_m = [0.0; 3];
        if (6..9).contains(&col) {
            dth0_p[col - 6] = eps;
            dth0_m[col - 6] = -eps;
        }
        for row in 0..3 {
            let rate_p = (dth_p[row] - dth0_p[row]) / dt_probe;
            let rate_m = (dth_m[row] - dth0_m[row]) / dt_probe;
            let num_th = (rate_p - rate_m) / (2.0 * eps);
            let err_th = (num_th - f_ana[6 + row][col]).abs();
            if err_th > max_f_err {
                max_f_err = err_th;
            }
        }

        // 2. Central finite-difference check of H_lidar:
        let (lp, _) = ep.lidar_prediction_and_jacobian().expect("lidar +eps");
        let (lm, _) = em.lidar_prediction_and_jacobian().expect("lidar -eps");
        for row in 0..3 {
            let num = (lp[row] - lm[row]) / (2.0 * eps);
            let err = (num - h_lidar_ana[row][col]).abs();
            if err > max_lidar_err {
                max_lidar_err = err;
            }
        }

        // 3. Central finite-difference check of H_optical_pos:
        let (op, _) = ep.optical_pos_prediction_and_jacobian();
        let (om, _) = em.optical_pos_prediction_and_jacobian();
        for row in 0..3 {
            let num = (op[row] - om[row]) / (2.0 * eps);
            let err = (num - h_opt_ana[row][col]).abs();
            if err > max_opt_err {
                max_opt_err = err;
            }
        }
    }

    println!(
        "VV_P5_ESEKF_JACOBIANS: max_F_err={max_f_err:.3e} max_H_lidar_err={max_lidar_err:.3e} max_H_opt_err={max_opt_err:.3e}"
    );
    assert!(max_f_err < 1.0e-5, "F Jacobian mismatch: {max_f_err:.3e}");
    assert!(max_lidar_err < 1.0e-6, "H_lidar Jacobian mismatch: {max_lidar_err:.3e}");
    assert!(max_opt_err < 1.0e-6, "H_optical_pos Jacobian mismatch: {max_opt_err:.3e}");
}

#[test]
fn vv_p5_esekf_nees_chi_squared_consistency_20_mc() {
    // Run N = 20 independent Monte Carlo trajectories (15 s = 3,000 ticks each) with exact
    // prior initialization drawn from N(0, P_0) on CoM state and full 200 Hz IMU + 5 Hz LIDAR
    // + 10 Hz Optical + 5 Hz ST.
    // Under a consistent 12-state filter, the N-run ensemble average NEES at any fixed epoch
    // follows chi^2(12*N)/N = chi^2(240)/20:
    // exact 95% two-sided interval for chi^2(240)/20 is [9.94919, 14.24012] (expected mean = 12.0).
    const N_MC: usize = 20;
    const TICKS: u64 = 3_000; // 15 s
    const CHI2_LO: f64 = 9.94919;
    const CHI2_HI: f64 = 14.24012;

    let sigma_p0 = 0.08;
    let sigma_v0 = 0.008;
    let sigma_a0 = 0.15 * DEG;
    let sigma_bg0 = 0.01 * DEG / 3600.0;

    let mut epoch_5s_nees_sum = 0.0_f64;
    let mut epoch_10s_nees_sum = 0.0_f64;
    let mut epoch_15s_nees_sum = 0.0_f64;
    let mut final_pos_err_sum = 0.0_f64;
    let mut final_att_err_deg_sum = 0.0_f64;

    for run in 0..N_MC {
        let seed = 7000 + (run as u64) * 37;
        let mut sc = generate_as_flown_scenario(seed, 18.0);
        // Place Sun off docking boresight (+z) so all 3 sensors operate nominally:
        sc.env_model.sun_dir_eci = [0.0, 0.0, 1.0];
        let mut state = initial_state_from_scenario(&sc);
        let mass = sc.mass_state;
        let com = mass.com_body_m();
        let inertia = mass.inertia_about_com_kg_m2();
        let m_kg = mass.total_mass_kg();

        let s_cfg = SensorSuiteConfig::flight_realistic(seed ^ 0xA11A);
        let mut sensors = RelNavSensorSuite::new(s_cfg);
        // Zero out constant turn-on accel bias for the pure zero-mean Gaussian NEES test
        // (constant accel bias is a systematic error covered in blackout & closed-loop tests):
        sensors.accel_bias_m_s2 = [0.0; 3];

        let a_t0 = total_gravity_accel(&state.target_position, &sc.env_model.gravity);
        let kin0 = compute_dock2_kinematics(&state, 0.0, &sc.iss_tea, &com, &a_t0);
        let iss0 = evaluate_iss_tea_attitude_with_accel(
            &state.target_position,
            &state.target_velocity,
            &a_t0,
            0.0,
            &sc.iss_tea,
        );
        let (p_com0, v_com0) = true_com_in_d(&state, &iss0.q_d_to_eci, &iss0.omega_d_in_d);

        let mut rng = seed ^ 0xBEEF_1234_5678;
        let p_init = [
            p_com0[0] + sigma_p0 * rand_normal(&mut rng),
            p_com0[1] + sigma_p0 * rand_normal(&mut rng),
            p_com0[2] + sigma_p0 * rand_normal(&mut rng),
        ];
        let v_init = [
            v_com0[0] + sigma_v0 * rand_normal(&mut rng),
            v_com0[1] + sigma_v0 * rand_normal(&mut rng),
            v_com0[2] + sigma_v0 * rand_normal(&mut rng),
        ];
        let dq0 = quat_exp(&[
            sigma_a0 * rand_normal(&mut rng),
            sigma_a0 * rand_normal(&mut rng),
            sigma_a0 * rand_normal(&mut rng),
        ]);
        let q_init = quat_normalize(&quat_mul(&kin0.q_body_to_d, &dq0));
        // Initial b_g_hat = 0 while true turn-on b_g ~ N(0, sigma_bg0^2) -> exact prior match!

        let mut e_cfg = EsEkfConfig::FLIGHT_DEFAULT;
        e_cfg.ring_offset_body_m = vec_sub(&ESTIMATE_CHASER_RING_BODY_M, &com);
        e_cfg.target_ring_in_d_m = ESTIMATE_TARGET_RING_IN_D_M;
        e_cfg.star_tracker_boresight_body = s_cfg.star_tracker_boresight_body;
        e_cfg.lidar_quantization_enabled = s_cfg.enable_lidar_quantization;
        // Match continuous accel noise PSD exactly to IMU VRW (1.0e-4 m/s^1.5) for strict chi-squared NEES:
        e_cfg.sigma_accel_proc_m_s32 = spacebench_dock2::esekf::ESEKF_IMU_ACCEL_VRW_M_S32;

        let mut ekf = EsEkf12::from_com_state(
            e_cfg, p_init, v_init, q_init, [0.0; 3], sigma_p0, sigma_v0, sigma_a0, sigma_bg0,
        );

        let mut prev_omega_d = iss0.omega_d_in_d;

        for tick in 0..=TICKS {
            let t_s = (tick as f64) * DT;
            let a_t = total_gravity_accel(&state.target_position, &sc.env_model.gravity);
            let kin = compute_dock2_kinematics(&state, t_s, &sc.iss_tea, &com, &a_t);
            let iss = evaluate_iss_tea_attitude_with_accel(
                &state.target_position,
                &state.target_velocity,
                &a_t,
                t_s,
                &sc.iss_tea,
            );
            let omega_d_dot = if tick > 0 {
                vec_scale(&vec_sub(&iss.omega_d_in_d, &prev_omega_d), 1.0 / DT)
            } else {
                [0.0; 3]
            };
            prev_omega_d = iss.omega_d_in_d;

            let r_c = vec_add(&state.target_position, &state.rel_position);
            let v_c = vec_add(&state.target_velocity, &state.rel_velocity);
            let a_ng_c_eci = vec_add(
                &drag_accel(&r_c, &v_c, &sc.env_model.chaser_drag, sc.env_model.solar_activity),
                &srp_accel(
                    &r_c,
                    &sc.env_model.sun_dir_eci,
                    &sc.env_model.chaser_srp,
                    sc.env_model.eclipse_model,
                ),
            );
            let a_ng_t_eci = vec_add(
                &drag_accel(
                    &state.target_position,
                    &state.target_velocity,
                    &sc.env_model.target_drag,
                    sc.env_model.solar_activity,
                ),
                &srp_accel(
                    &state.target_position,
                    &sc.env_model.sun_dir_eci,
                    &sc.env_model.target_srp,
                    sc.env_model.eclipse_model,
                ),
            );
            let spec_f_b = quat_rotate_inv(&state.attitude, &a_ng_c_eci);
            let a_ng_t_d = quat_rotate_inv(&iss.q_d_to_eci, &a_ng_t_eci);

            let pkt = sensors.sample(&state, &kin, &spec_f_b, &sc.env_model.sun_dir_eci, tick);
            let ctx = TargetOrbitalContext {
                target_pos_eci_m: state.target_position,
                q_d_to_eci: iss.q_d_to_eci,
                omega_d_in_d: iss.omega_d_in_d,
                omega_d_dot_in_d: omega_d_dot,
                target_nongrav_accel_d_m_s2: a_ng_t_d,
            };
            ekf.step_packet(&pkt, &ctx, DT);

            // Evaluate exact SAME-EPOCH NEES at t_k against true CoM state at t_k:
            if tick > 0 && tick % 200 == 0 {
                let (p_true, v_true) = true_com_in_d(&state, &iss.q_d_to_eci, &iss.omega_d_in_d);
                let nees = ekf
                    .compute_nees_com(&p_true, &v_true, &kin.q_body_to_d, &sensors.gyro_bias_rad_s)
                    .expect("covariance must stay strictly Cholesky SPD");
                assert!(nees.is_finite());
                if tick == 1_000 {
                    epoch_5s_nees_sum += nees;
                } else if tick == 2_000 {
                    epoch_10s_nees_sum += nees;
                } else if tick == TICKS {
                    epoch_15s_nees_sum += nees;
                    final_pos_err_sum += vec_norm(&vec_sub(&kin.d_ring_d, &ekf.d_ring_d_hat()));
                    final_att_err_deg_sum += vec_norm(&quat_log(&quat_mul(
                        &quat_conj(&ekf.q_body_to_d_hat),
                        &kin.q_body_to_d,
                    ))) * (180.0 / core::f64::consts::PI);
                }
            }

            if tick < TICKS {
                let zero_w = Wrench {
                    force: [0.0; 3],
                    torque: [0.0; 3],
                };
                state = rk4_step_relative_6dof(&state, m_kg, &inertia, &zero_w, &sc.env_model, DT);
            }
        }
        assert!(ekf.lidar_updates > 50);
        assert!(ekf.optical_updates > 100);
        assert!(ekf.star_tracker_updates > 50);
    }

    let nees_5s = epoch_5s_nees_sum / (N_MC as f64);
    let nees_10s = epoch_10s_nees_sum / (N_MC as f64);
    let nees_15s = epoch_15s_nees_sum / (N_MC as f64);
    let mean_pos_err = final_pos_err_sum / (N_MC as f64);
    let mean_att_err = final_att_err_deg_sum / (N_MC as f64);

    println!(
        "VV_P5_ESEKF_NEES: N={N_MC} nees@5s={nees_5s:.3} nees@10s={nees_10s:.3} nees@15s={nees_15s:.3} (exact 95% chi2(240)/20 band [{CHI2_LO:.5}, {CHI2_HI:.5}]) mean_pos_err={mean_pos_err:.5}m mean_att_err={mean_att_err:.5}deg"
    );

    assert!(
        (CHI2_LO..=CHI2_HI).contains(&nees_5s),
        "5 s ensemble NEES {nees_5s:.3} outside exact 95% chi^2(240)/20 band [{CHI2_LO}, {CHI2_HI}]"
    );
    assert!(
        (CHI2_LO..=CHI2_HI).contains(&nees_10s),
        "10 s ensemble NEES {nees_10s:.3} outside exact 95% chi^2(240)/20 band [{CHI2_LO}, {CHI2_HI}]"
    );
    assert!(
        (CHI2_LO..=CHI2_HI).contains(&nees_15s),
        "15 s ensemble NEES {nees_15s:.3} outside exact 95% chi^2(240)/20 band [{CHI2_LO}, {CHI2_HI}]"
    );
    assert!(
        mean_pos_err < 0.006,
        "converged 3D pos err must be < 6 mm, got {mean_pos_err:.5} m"
    );
    assert!(
        mean_att_err < 0.03,
        "converged 3D att err must be < 0.03 deg, got {mean_att_err:.5} deg"
    );
}

#[test]
fn vv_p5_esekf_eclipse_and_lidar_dropout_recovery_and_spike_gating() {
    // Place ISS at 415 km inside Earth's Umbra at range 55 m (> 30 m floodlight -> Optical PDT
    // is EclipseBlinded!) and inject a 20 s NESC STS-133 LIDAR dropout window [5.0 s, 25.0 s].
    // Verify:
    //  1. Before dropout (t < 5 s): LIDAR converges covariance tightly despite optical umbra blinding.
    //  2. During 20 s complete relative-sensor blackout [5 s, 25 s]: covariance grows smoothly,
    //     stays strictly Cholesky SPD on every checked tick, and bounds true position error within 3-sigma.
    //  3. After LIDAR returns (t > 25 s): covariance & position error re-converge rapidly!
    let mut sc = generate_as_flown_scenario(42, 55.0);
    let r_orb = R_EARTH_WGS84_M + 415_000.0;
    let v_orb = libm::sqrt(MU_EARTH_M3_S2 / r_orb);
    sc.env_model.sun_dir_eci = [1.0, 0.0, 0.0];
    let mut state = initial_state_from_scenario(&sc);
    // Deep umbra position (-r_orb, 0, 0), velocity (0, v_orb, 0):
    state.target_position = [-r_orb, 0.0, 0.0];
    state.target_velocity = [0.0, v_orb, 0.0];

    let com = sc.mass_state.com_body_m();
    let inertia = sc.mass_state.inertia_about_com_kg_m2();
    let m_kg = sc.mass_state.total_mass_kg();
    let a_t0 = total_gravity_accel(&state.target_position, &sc.env_model.gravity);
    let kin0 = compute_dock2_kinematics(&state, 0.0, &sc.iss_tea, &com, &a_t0);
    let iss0 = evaluate_iss_tea_attitude_with_accel(
        &state.target_position,
        &state.target_velocity,
        &a_t0,
        0.0,
        &sc.iss_tea,
    );

    let mut s_cfg = SensorSuiteConfig::flight_realistic(99);
    s_cfg.faults.lidar_dropout_window_s = Some((5.0, 25.0));
    let mut sensors = RelNavSensorSuite::new(s_cfg);

    let mut e_cfg = EsEkfConfig::FLIGHT_DEFAULT;
    e_cfg.ring_offset_body_m = vec_sub(&ESTIMATE_CHASER_RING_BODY_M, &com);
    let mut ekf = EsEkf12::from_ring_state(
        e_cfg,
        vec_add(&kin0.d_ring_d, &[0.30, -0.20, 0.15]),
        kin0.u_ring_d,
        kin0.q_body_to_d,
        kin0.omega_rel_body,
        [0.0; 3],
        0.50,
        0.02,
        0.5 * DEG,
        1e-6,
    );

    let mut prev_omega_d = iss0.omega_d_in_d;
    let mut sigma_pre_dropout = 0.0;
    let mut sigma_end_dropout = 0.0;
    let mut err_end_dropout = 0.0;
    let mut sigma_recovered = 0.0;
    let mut err_recovered = 0.0;
    let mut optical_umbra_blind_count = 0_u64;
    let mut lidar_dropout_count = 0_u64;

    for tick in 0..7_000_u64 {
        let t_s = (tick as f64) * DT;
        let a_t = total_gravity_accel(&state.target_position, &sc.env_model.gravity);
        let kin = compute_dock2_kinematics(&state, t_s, &sc.iss_tea, &com, &a_t);
        let iss = evaluate_iss_tea_attitude_with_accel(
            &state.target_position,
            &state.target_velocity,
            &a_t,
            t_s,
            &sc.iss_tea,
        );
        let omega_d_dot = if tick > 0 {
            vec_scale(&vec_sub(&iss.omega_d_in_d, &prev_omega_d), 1.0 / DT)
        } else {
            [0.0; 3]
        };
        prev_omega_d = iss.omega_d_in_d;

        let pkt = sensors.sample(&state, &kin, &[0.0; 3], &sc.env_model.sun_dir_eci, tick);
        assert_eq!(pkt.eclipse.regime, EclipseRegime::Umbra);
        if pkt.optical_pdt.status == SensorStatus::EclipseBlinded {
            optical_umbra_blind_count += 1;
        }
        if pkt.lidar.status == SensorStatus::DroppedOut {
            lidar_dropout_count += 1;
        }
        let ctx = TargetOrbitalContext {
            target_pos_eci_m: state.target_position,
            q_d_to_eci: iss.q_d_to_eci,
            omega_d_in_d: iss.omega_d_in_d,
            omega_d_dot_in_d: omega_d_dot,
            target_nongrav_accel_d_m_s2: [0.0; 3],
        };
        ekf.step_packet(&pkt, &ctx, DT);

        // Same-epoch SPD & 3-sigma consistency checks:
        let nav = ekf.nav_estimate();
        assert!(nav.pos_sigma_rss_m.is_finite() && nav.att_sigma_rss_rad.is_finite());
        if tick % 100 == 0 {
            let (p_true, v_true) = true_com_in_d(&state, &iss.q_d_to_eci, &iss.omega_d_in_d);
            let nees = ekf
                .compute_nees_com(&p_true, &v_true, &kin.q_body_to_d, &sensors.gyro_bias_rad_s)
                .expect("covariance must stay strictly Cholesky SPD during blackout");
            assert!(nees.is_finite());
            // Assert 3-sigma per-axis consistency across the entire 20 s blackout window:
            if (1_000..=5_000).contains(&tick) {
                for axis in 0..3 {
                    let axis_err = (p_true[axis] - ekf.p_com_d_hat[axis]).abs();
                    let axis_3sig = 3.0 * libm::sqrt(ekf.cov[axis][axis]);
                    assert!(
                        axis_err <= axis_3sig,
                        "tick {tick} axis {axis} error {axis_err:.4}m exceeded 3-sigma {axis_3sig:.4}m during blackout"
                    );
                }
            }
        }

        if tick == 980 {
            sigma_pre_dropout = nav.pos_sigma_rss_m;
        } else if tick == 4_980 {
            sigma_end_dropout = nav.pos_sigma_rss_m;
            err_end_dropout = vec_norm(&vec_sub(&kin.d_ring_d, &nav.d_ring_d_hat));
            assert!(nav.ticks_since_rel_update > 3_500);
            // Every position axis error must stay inside 3-sigma during 20 s blackout:
            let (p_true, _) = true_com_in_d(&state, &iss.q_d_to_eci, &iss.omega_d_in_d);
            for axis in 0..3 {
                let axis_err = (p_true[axis] - ekf.p_com_d_hat[axis]).abs();
                let axis_3sig = 3.0 * libm::sqrt(ekf.cov[axis][axis]);
                assert!(
                    axis_err <= axis_3sig,
                    "axis {axis} error {axis_err:.4}m exceeded 3-sigma {axis_3sig:.4}m at end of 20 s blackout"
                );
            }
        } else if tick == 6_999 {
            sigma_recovered = nav.pos_sigma_rss_m;
            err_recovered = vec_norm(&vec_sub(&kin.d_ring_d, &nav.d_ring_d_hat));
        }

        let zero_w = Wrench {
            force: [0.0; 3],
            torque: [0.0; 3],
        };
        state = rk4_step_relative_6dof(&state, m_kg, &inertia, &zero_w, &sc.env_model, DT);
    }

    println!(
        "VV_P5_ESEKF_BLACKOUT: pre_sig={sigma_pre_dropout:.4}m end_20s_sig={sigma_end_dropout:.4}m end_20s_err={err_end_dropout:.4}m recov_sig={sigma_recovered:.4}m recov_err={err_recovered:.4}m opt_blind={optical_umbra_blind_count} lidar_drop={lidar_dropout_count}"
    );
    assert!(optical_umbra_blind_count > 300);
    assert!(lidar_dropout_count >= 95);
    assert!(
        sigma_end_dropout > 2.0 * sigma_pre_dropout,
        "covariance must grow cleanly during 20 s blackout"
    );
    assert!(
        sigma_recovered < 0.5 * sigma_end_dropout,
        "covariance must re-converge after LIDAR returns"
    );
    assert!(
        err_recovered < 0.25,
        "position error must re-converge after recovery"
    );

    // 4. Mahalanobis gating & non-finite guard checks using exact modeled dragoneye_range_sigma_m:
    let mut ekf_gate = EsEkf12::from_ring_state(
        EsEkfConfig::FLIGHT_DEFAULT,
        [-2.0, 0.0, 0.0],
        [0.08, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0; 3],
        [0.0; 3],
        0.01,
        0.005,
        0.001,
        1e-6,
    );
    let sigma_r_2m = spacebench_dock2::sensors::dragoneye_range_sigma_m(2.0); // 0.045 m
    let spike_meas = LidarMeasurement {
        status: SensorStatus::Nominal,
        range_m: 2.34, // +0.34 m NESC saturation spike at 2.0 m close range (NIS ~ 54.4 > 30)!
        azimuth_rad: 0.0,
        elevation_rad: 0.0,
        sigma_range_m: sigma_r_2m,
        sigma_az_rad: 0.002,
        sigma_el_rad: 0.002,
        saturation_spike_active: true,
    };
    let accepted = ekf_gate.update_lidar(&spike_meas);
    assert!(!accepted, "+0.34 m close-range saturation spike must be gated out");
    assert_eq!(ekf_gate.gated_rejections, 1);
    assert!((ekf_gate.d_ring_d_hat()[0] - (-2.0)).abs() < 1e-12);

    // Non-finite angle must be cleanly rejected without hanging or NaN state:
    let nan_meas = LidarMeasurement {
        azimuth_rad: f64::INFINITY,
        ..spike_meas
    };
    assert!(!ekf_gate.update_lidar(&nan_meas));
    assert!(ekf_gate.p_com_d_hat[0].is_finite());
}

#[test]
fn vv_p5_esekf_full_field_hash_coverage() {
    let mut base = EsEkf12::from_ring_state(
        EsEkfConfig::FLIGHT_DEFAULT,
        [-10.0, 0.1, -0.2],
        [0.08, -0.01, 0.005],
        [1.0, 0.0, 0.0, 0.0],
        [0.0; 3],
        [1e-6, -2e-6, 3e-6],
        0.1,
        0.01,
        0.01,
        1e-6,
    );
    base.last_tick = Some(42);
    base.last_imu = Some(ImuMeasurement {
        omega_body_meas: [0.001, -0.002, 0.003],
        specific_force_body_meas: [0.01, 0.0, -0.01],
        gyro_bias_rad_s: [1e-7, 2e-7, 3e-7],
    });
    let h0 = hash_esekf_state(FNV_OFFSET, &base);

    let mut cases = Vec::new();
    // Config fields:
    let mut c = base; c.config.ring_offset_body_m[0] += 1e-5; cases.push(c);
    let mut c = base; c.config.target_ring_in_d_m[1] += 1e-5; cases.push(c);
    let mut c = base; c.config.star_tracker_boresight_body[2] -= 1e-5; cases.push(c);
    let mut c = base; c.config.lidar_quantization_enabled = !c.config.lidar_quantization_enabled; cases.push(c);
    let mut c = base; c.config.sigma_accel_proc_m_s32 += 1e-6; cases.push(c);
    let mut c = base; c.config.sigma_gyro_arw_rad_sqrt_s += 1e-9; cases.push(c);
    let mut c = base; c.config.sigma_gyro_bias_rw_rad_s32 += 1e-12; cases.push(c);
    let mut c = base; c.config.lidar_gate_chi2 += 1.0; cases.push(c);
    let mut c = base; c.config.pose_gate_chi2 += 1.0; cases.push(c);
    // Nominal state & cached IMU/epoch:
    let mut c = base; c.p_com_d_hat[2] += 1e-6; cases.push(c);
    let mut c = base; c.v_com_d_hat[1] += 1e-6; cases.push(c);
    let mut c = base; c.q_body_to_d_hat = quat_exp(&[1e-5, 0.0, 0.0]); cases.push(c);
    let mut c = base; c.b_g_hat[0] += 1e-8; cases.push(c);
    let mut c = base; c.omega_rel_body_hat[2] += 1e-6; cases.push(c);
    let mut c = base; c.last_tick = Some(43); cases.push(c);
    let mut c = base; c.last_tick = None; cases.push(c);
    let mut c = base; c.last_imu.as_mut().unwrap().omega_body_meas[0] += 1e-6; cases.push(c);
    let mut c = base; c.last_imu = None; cases.push(c);
    // Covariance & counters:
    let mut c = base; c.cov[0][ESEKF_DIM - 1] += 1e-10; cases.push(c);
    let mut c = base; c.cov[ESEKF_DIM - 1][0] += 1e-10; cases.push(c);
    let mut c = base; c.cov[ESEKF_DIM - 1][ESEKF_DIM - 1] += 1e-12; cases.push(c);
    let mut c = base; c.ticks_since_rel_update += 1; cases.push(c);
    let mut c = base; c.lidar_updates += 1; cases.push(c);
    let mut c = base; c.optical_updates += 1; cases.push(c);
    let mut c = base; c.star_tracker_updates += 1; cases.push(c);
    let mut c = base; c.gated_rejections += 1; cases.push(c);

    for (idx, m) in cases.iter().enumerate() {
        assert_ne!(
            hash_esekf_state(FNV_OFFSET, m),
            h0,
            "mutation {idx} did not change ES-EKF hash"
        );
    }
}

#[test]
fn vv_p5_esekf_zero_delay_thrust_step_and_gap_accounting() {
    // Verify IMU interval semantics:
    //  - Tick 0 fuses without propagating.
    //  - Tick 1 carries the thrust acceleration applied over interval (0, 1] and updates
    //    v_com_d_hat IMMEDIATELY at tick 1 (zero 1-tick delay!).
    //  - A packet gap from tick 1 to tick 21 advances ticks_since_rel_update by exact 20.
    let mut ekf = EsEkf12::from_com_state(
        EsEkfConfig::FLIGHT_DEFAULT,
        [-20.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0; 3],
        0.1,
        0.01,
        0.001,
        1e-6,
    );
    let ctx = TargetOrbitalContext {
        target_pos_eci_m: [1.0e12, 0.0, 0.0], // negligible tidal gravity for clean analytical check
        q_d_to_eci: [1.0, 0.0, 0.0, 0.0],
        omega_d_in_d: [0.0; 3],
        omega_d_dot_in_d: [0.0; 3],
        target_nongrav_accel_d_m_s2: [0.0; 3],
    };
    let make_pkt = |tick: u64, ax: f64| spacebench_dock2::sensors::SensorPacket {
        tick,
        eclipse: spacebench_env::srp_eclipse::EclipseSample {
            regime: EclipseRegime::Sunlit,
            illumination: 1.0,
        },
        lidar: LidarMeasurement {
            status: SensorStatus::NotUpdated,
            range_m: 0.0,
            azimuth_rad: 0.0,
            elevation_rad: 0.0,
            sigma_range_m: 0.1,
            sigma_az_rad: 0.002,
            sigma_el_rad: 0.002,
            saturation_spike_active: false,
        },
        dock_sun_angle_rad: 1.5,
        optical_pdt: spacebench_dock2::sensors::OpticalPdtMeasurement {
            status: SensorStatus::NotUpdated,
            d_ring_d_meas: [0.0; 3],
            q_body_to_d_meas: [1.0, 0.0, 0.0, 0.0],
            sigma_pos_m: 0.01,
            sigma_att_rad: 0.001,
            floodlight_active: false,
        },
        star_tracker: spacebench_dock2::sensors::StarTrackerMeasurement {
            status: SensorStatus::NotUpdated,
            q_body_to_eci_meas: [1.0, 0.0, 0.0, 0.0],
            earth_angle_rad: 2.0,
            earth_apparent_radius_rad: 1.2,
            sun_angle_rad: 2.0,
        },
        imu: ImuMeasurement {
            omega_body_meas: [0.0; 3],
            specific_force_body_meas: [ax, 0.0, 0.0],
            gyro_bias_rad_s: [0.0; 3],
        },
    };

    // Tick 0: zero acceleration, fuses at t_0 without propagating:
    ekf.step_packet(&make_pkt(0, 0.0), &ctx, DT);
    assert_eq!(ekf.v_com_d_hat[0], 0.0);
    assert_eq!(ekf.ticks_since_rel_update, 0);

    // Tick 1: thrust acceleration a_x = +0.20 m/s^2 over interval (0, 1] -> dv = +0.001 m/s immediately at tick 1!
    ekf.step_packet(&make_pkt(1, 0.20), &ctx, DT);
    assert!(
        (ekf.v_com_d_hat[0] - 0.20 * DT).abs() < 1.0e-12,
        "thrust step must apply immediately at tick 1 without 1-tick delay, got {}",
        ekf.v_com_d_hat[0]
    );
    assert_eq!(ekf.ticks_since_rel_update, 1);

    // Packet gap from tick 1 -> tick 21 (20 ticks): freshness counter must jump by 20!
    ekf.step_packet(&make_pkt(21, 0.0), &ctx, DT);
    assert_eq!(ekf.ticks_since_rel_update, 21);
    assert!(ekf.is_cov_spd());
}
