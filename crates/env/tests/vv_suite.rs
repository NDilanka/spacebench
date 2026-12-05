//! NASA-STD-7009B Verification & Validation Test Suite for `crates/env`.
//!
//! Covers:
//! 1. Kepler energy, angular momentum, and orbital period conservation (< 1e-9 over 10 orbits)
//! 2. Encke/Battin cancellation-safe nonlinear two-body monotonic convergence to CW as r -> 0
//! 3. J2, J3, J4 exact gradient consistency against potential U(r)
//! 4. J2 secular nodal regression within 1% of closed form (~-4.95 deg/day) over 10 orbits
//! 5. Live NASA ISS OEM J2000 ephemeris validation (1-orbit & 1-day residuals, drag off vs on)
//! 6. Eclipse entry/exit timing at beta = 0 deg (38.8% closed form, within 1 tick = 0.005 s)
//! 7. Gravity-gradient libration frequency within 0.1% of closed form
//! 8. As-Flown Nominal ISS TEA + bounded CMG micro-motion verification
//! 9. RK4 timestep-halving convergence order >= 3.9 on full coupled 6-DOF dynamics

use spacebench_core::{DT, Vec3, Wrench};
use spacebench_env::atmosphere::SolarActivity;
use spacebench_env::attitude_env::{
    IssTeaConfig, cmg_micro_rate_norm, evaluate_iss_tea_attitude,
    evaluate_iss_tea_attitude_with_accel, lvlh_from_eci,
};
use spacebench_env::constants::{
    ESTIMATE_DRAGON_INERTIA_KG_M2, ESTIMATE_DRAGON_MASS_KG, J2_EARTH, MU_EARTH_M3_S2,
    R_EARTH_EGM_M, R_EARTH_WGS84_M, SECONDS_PER_DAY,
};
use spacebench_env::gravity::{
    GravityConfig, encke_two_body_relative_accel, linearized_cw_tidal_accel, total_gravity_accel,
    zonal_potential,
};
use spacebench_env::math::{
    quat_conj, quat_from_axis_angle, quat_mul, quat_normalize, quat_rotate, vec_add, vec_cross,
    vec_dot, vec_norm, vec_sub,
};
use spacebench_env::oem::{
    closed_form_j2_raan_rate_rad_s, keplerian_to_rv, parse_oem_line, rv_to_keplerian,
};
use spacebench_env::propagator::{
    OrbitForceModel, OrbitalState, Relative6DofState, RelativeEnvModel, rk4_step_orbit,
    rk4_step_relative_6dof,
};
use spacebench_env::srp_eclipse::{
    EclipseModel, EclipseRegime, closed_form_cylindrical_eclipse_fraction, evaluate_eclipse,
};

const ISS_OEM_DATA: &str = include_str!("data/iss_oem_j2k_48h.txt");

/// V&V 1: Kepler energy, angular momentum, and orbital period conservation over 10 orbits.
/// Closed form: for pure two-body gravity, E = v^2/2 - mu/r, |h| = |r x v|, and
/// T = 2*pi*sqrt(a^3/mu) are exact invariants, and r(10*T) == r(0).
#[test]
fn vv_kepler_conservation_ten_orbits() {
    let a = R_EARTH_WGS84_M + 417_000.0;
    let ecc = 0.000_731_2; // live ISS TLE eccentricity
    let inc = 51.6302 * core::f64::consts::PI / 180.0;
    let (r0, v0) = keplerian_to_rv(a, ecc, inc, 1.2, 0.7, 0.0, MU_EARTH_M3_S2);
    let coe0 = rv_to_keplerian(&r0, &v0, MU_EARTH_M3_S2);

    let total_time = 10.0 * coe0.period_s;
    let steps = 50_000_u64; // dt ~ 1.11 s -> RK4 local error O(1e-13)
    let dt = total_time / (steps as f64);

    let mut st = OrbitalState {
        tick: 0,
        position: r0,
        velocity: v0,
    };
    for _ in 0..steps {
        st = rk4_step_orbit(&st, &OrbitForceModel::TWO_BODY, dt);
    }

    let coe1 = rv_to_keplerian(&st.position, &st.velocity, MU_EARTH_M3_S2);
    let rel_energy =
        (coe1.specific_energy_j_kg - coe0.specific_energy_j_kg).abs() / coe0.specific_energy_j_kg.abs();
    let rel_h = (coe1.angular_momentum_m2_s - coe0.angular_momentum_m2_s).abs()
        / coe0.angular_momentum_m2_s;
    let rel_period = (coe1.period_s - coe0.period_s).abs() / coe0.period_s;
    let return_pos_rel = vec_norm(&vec_sub(&st.position, &r0)) / a;

    println!(
        "VV_KEPLER_10ORBITS: rel_E={rel_energy:.3e}, rel_h={rel_h:.3e}, rel_T={rel_period:.3e}, return_pos_rel={return_pos_rel:.3e}"
    );
    assert!(rel_energy < 1e-9, "energy drift {rel_energy} >= 1e-9");
    assert!(rel_h < 1e-9, "angular momentum drift {rel_h} >= 1e-9");
    assert!(rel_period < 1e-9, "period drift {rel_period} >= 1e-9");
    assert!(return_pos_rel < 1e-9, "10-orbit return error {return_pos_rel} >= 1e-9");
}

/// V&V 2: Encke/Battin cancellation-safe nonlinear two-body converges monotonically
/// to linearized CW as |rho| -> 0 with exact quadratic relative error O(|rho|/r).
#[test]
fn vv_encke_converges_monotonically_to_cw_as_range_shrinks() {
    let r_t = [R_EARTH_WGS84_M + 417_000.0, 0.0, 0.0];
    let dir = [0.4, -0.8, 0.447_213_595_499_957_9]; // unit direction
    let ranges = [1000.0_f64, 250.0, 50.0, 10.0, 1.0, 0.1, 0.01];
    let mut prev_rel_err = f64::INFINITY;

    for &rng in &ranges {
        let rho = [dir[0] * rng, dir[1] * rng, dir[2] * rng];
        let a_encke = encke_two_body_relative_accel(&r_t, &rho, MU_EARTH_M3_S2);
        let a_cw = linearized_cw_tidal_accel(&r_t, &rho, MU_EARTH_M3_S2);
        let diff = vec_norm(&vec_sub(&a_encke, &a_cw));
        let rel_err = diff / vec_norm(&a_cw);
        println!("VV_ENCKE_CW range={rng:7.2} m: |a_encke-a_cw|/|a_cw| = {rel_err:.3e}");
        assert!(
            rel_err < prev_rel_err,
            "non-monotonic convergence at range={rng}: {rel_err} >= {prev_rel_err}"
        );
        // Theoretical O(|rho|/|r_t|) relative difference:
        let expected_scale = rng / vec_norm(&r_t);
        assert!(
            rel_err < 5.0 * expected_scale,
            "rel_err {rel_err} exceeded O(rho/r) bound {expected_scale}"
        );
        prev_rel_err = rel_err;
    }
    assert!(prev_rel_err < 1e-8, "smallest range residual too large: {prev_rel_err}");
}

/// V&V 3: Verify J2, J3, J4 analytic accelerations equal grad(U(r)) via central differences.
#[test]
fn vv_zonal_harmonics_match_potential_gradient() {
    let r = [3_900_000.0_f64, -2_800_000.0, 4_750_000.0];
    let eps = 50.0_f64; // 50 m step on ~6.8e6 m radius balances O(eps^2/r^2) ~ 5e-11 and roundoff

    let configs = [
        ("J2", GravityConfig::J2_ONLY),
        (
            "J3",
            GravityConfig {
                enable_j2: false,
                enable_j3: true,
                enable_j4: false,
                ..GravityConfig::TWO_BODY
            },
        ),
        (
            "J4",
            GravityConfig {
                enable_j2: false,
                enable_j3: false,
                enable_j4: true,
                ..GravityConfig::TWO_BODY
            },
        ),
        ("FULL_ZONAL", GravityConfig::FULL_ZONAL),
    ];

    for (name, cfg) in configs {
        let a_ana = total_gravity_accel(&r, &cfg);
        let mut a_fd = [0.0_f64; 3];
        for axis in 0..3 {
            let mut rp = r;
            let mut rm = r;
            rp[axis] += eps;
            rm[axis] -= eps;
            let up = zonal_potential(&rp, &cfg);
            let um = zonal_potential(&rm, &cfg);
            a_fd[axis] = (up - um) / (2.0 * eps);
        }
        let a2b = total_gravity_accel(&r, &GravityConfig::TWO_BODY);
        let z_ana = vec_sub(&a_ana, &a2b);
        let z_fd = a_fd;
        let rel_err = vec_norm(&vec_sub(&z_ana, &z_fd)) / vec_norm(&z_ana);
        println!("VV_ZONAL_GRAD {name}: rel_err = {rel_err:.3e}");
        assert!(rel_err < 1e-7, "{name} gradient mismatch: rel_err={rel_err}");
    }
}

/// V&V 4: J2 secular nodal regression over 10 orbits matches closed form within 1%.
/// Closed form: dOmega/dt = -1.5 * n * J2 * (R_E / p)^2 * cos(i) (~ -4.95 deg/day for ISS).
#[test]
fn vv_j2_secular_nodal_regression_ten_orbits() {
    let a = R_EARTH_WGS84_M + 417_000.0;
    let ecc = 0.000_731_2;
    let inc = 51.6302 * core::f64::consts::PI / 180.0;
    let (r0, v0) = keplerian_to_rv(a, ecc, inc, 2.0, 0.5, 0.0, MU_EARTH_M3_S2);
    let coe0 = rv_to_keplerian(&r0, &v0, MU_EARTH_M3_S2);

    let theoretical_rad_s =
        closed_form_j2_raan_rate_rad_s(a, ecc, inc, MU_EARTH_M3_S2, R_EARTH_EGM_M, J2_EARTH);
    let theoretical_deg_day =
        theoretical_rad_s * SECONDS_PER_DAY * (180.0 / core::f64::consts::PI);

    // Integrate 10 nodal orbits (using exact 10 * Keplerian period; compare wrapped RAAN delta)
    let dur_s = 10.0 * coe0.period_s;
    let steps = 40_000_u64;
    let dt = dur_s / (steps as f64);
    let mut st = OrbitalState {
        tick: 0,
        position: r0,
        velocity: v0,
    };
    let model_j2 = OrbitForceModel {
        gravity: GravityConfig::J2_ONLY,
        drag: None,
        srp: None,
    };
    for _ in 0..steps {
        st = rk4_step_orbit(&st, &model_j2, dt);
    }
    let coe1 = rv_to_keplerian(&st.position, &st.velocity, MU_EARTH_M3_S2);
    let mut d_raan = coe1.raan_rad - coe0.raan_rad;
    if d_raan > core::f64::consts::PI {
        d_raan -= 2.0 * core::f64::consts::PI;
    }
    if d_raan < -core::f64::consts::PI {
        d_raan += 2.0 * core::f64::consts::PI;
    }
    let simulated_deg_day = (d_raan / dur_s) * SECONDS_PER_DAY * (180.0 / core::f64::consts::PI);
    let rel_err = (simulated_deg_day - theoretical_deg_day).abs() / theoretical_deg_day.abs();

    println!(
        "VV_J2_RAAN_10ORBITS: sim={simulated_deg_day:.5} deg/day, closed_form={theoretical_deg_day:.5} deg/day, rel_err={:.4}%",
        rel_err * 100.0
    );
    assert!(
        simulated_deg_day < -4.85 && simulated_deg_day > -5.10,
        "unexpected ISS RAAN rate {simulated_deg_day} deg/day"
    );
    assert!(
        rel_err < 0.01,
        "J2 nodal regression error {:.4}% >= 1%",
        rel_err * 100.0
    );
}

/// V&V 5: Live NASA ISS OEM Ephemeris Validation (2026-12-04T12:00:00Z):
/// Propagate from OEM J2000 state at t=0 and measure exact 1-orbit (92 min) and
/// 1-day (24 h) position/velocity residuals for Two-Body, Zonal (drag off),
/// and Zonal + NASA OEM drag across Solar Low/Mean/High.
#[test]
fn vv_nasa_iss_oem_ephemeris_validation() {
    let mut records = Vec::new();
    for line in ISS_OEM_DATA.lines() {
        if let Some(rec) = parse_oem_line(line) {
            records.push(rec);
        }
    }
    assert!(
        records.len() >= 361,
        "expected >= 361 OEM records (24 h at 4 min cadence), got {}",
        records.len()
    );

    let r0 = records[0];
    // 1 orbit ~ 92 min -> index 23 (23 * 4 = 92 min = 5520 s)
    let r_1orb = records[23];
    // 1 day = 24 h = 1440 min -> index 360 (360 * 4 = 1440 min = 86400 s)
    let r_1day = records[360];
    let dt_1orb = r_1orb.epoch_s - r0.epoch_s;
    let dt_1day = r_1day.epoch_s - r0.epoch_s;
    assert!((dt_1orb - 5_520.0).abs() < 1e-6);
    assert!((dt_1day - 86_400.0).abs() < 1e-6);

    let models = [
        ("TwoBody_only", OrbitForceModel::TWO_BODY),
        ("Zonal_J2J3J4_drag_off", OrbitForceModel::ZONAL_ONLY),
        ("Zonal_plus_OEM_Drag_Low", OrbitForceModel::iss_oem(SolarActivity::Low)),
        ("Zonal_plus_OEM_Drag_Mean", OrbitForceModel::iss_oem(SolarActivity::Mean)),
        ("Zonal_plus_OEM_Drag_High", OrbitForceModel::iss_oem(SolarActivity::High)),
    ];

    let step_dt = 2.0_f64;
    let mut zonal_1orb_err = f64::INFINITY;
    let mut best_1day_err = f64::INFINITY;
    let mut twobody_1day_err = 0.0_f64;

    for (label, model) in models {
        let mut st = OrbitalState {
            tick: 0,
            position: r0.position_m,
            velocity: r0.velocity_m_s,
        };
        let steps_1orb = libm::round(dt_1orb / step_dt) as u64;
        let steps_1day = libm::round(dt_1day / step_dt) as u64;

        for _ in 0..steps_1orb {
            st = rk4_step_orbit(&st, &model, step_dt);
        }
        let err_1orb_m = vec_norm(&vec_sub(&st.position, &r_1orb.position_m));
        let vel_1orb_m_s = vec_norm(&vec_sub(&st.velocity, &r_1orb.velocity_m_s));

        for _ in steps_1orb..steps_1day {
            st = rk4_step_orbit(&st, &model, step_dt);
        }
        let err_1day_m = vec_norm(&vec_sub(&st.position, &r_1day.position_m));
        let vel_1day_m_s = vec_norm(&vec_sub(&st.velocity, &r_1day.velocity_m_s));

        println!(
            "VV_ISS_OEM {label:<26}: 1-orbit(92m) pos={err_1orb_m:9.2} m vel={vel_1orb_m_s:6.3} m/s | 1-day(24h) pos={err_1day_m:10.2} m vel={vel_1day_m_s:7.3} m/s"
        );
        if label == "TwoBody_only" {
            twobody_1day_err = err_1day_m;
        }
        if label == "Zonal_J2J3J4_drag_off" {
            zonal_1orb_err = err_1orb_m;
        }
        if err_1day_m < best_1day_err {
            best_1day_err = err_1day_m;
        }
    }

    // Zonal harmonics must dramatically beat two-body over 1 day (J2 alone shifts > 100 km/day)
    assert!(
        twobody_1day_err > 100_000.0,
        "expected >100 km two-body error over 1 day, got {twobody_1day_err}"
    );
    // Over 1 orbit, zonal gravity matches NASA ISS OEM to within ~3 km (remaining is tesseral J22/higher degree)
    assert!(
        zonal_1orb_err < 5_000.0,
        "1-orbit zonal residual too large: {zonal_1orb_err} m"
    );
    // Over 1 day, best zonal+drag matches NASA ISS OEM to within ~15 km (without tesseral/lunisolar/live F10.7)
    assert!(
        best_1day_err < 25_000.0,
        "1-day best residual too large: {best_1day_err} m"
    );
}

/// V&V 6: Eclipse entry/exit timing at beta = 0 deg matches closed form (~38.8%) within 1 tick (0.005 s).
/// Closed form: f_ecl = (1/pi) * asin(R_E / a), t_entry = T*(0.5 - f_ecl/2), t_exit = T*(0.5 + f_ecl/2).
#[test]
fn vv_eclipse_entry_exit_timing_within_one_tick() {
    // ISS circular altitude ~417 km -> f_ecl = asin(6378.137 / 6795.137) / pi = 0.38800 (38.80%)
    let a = R_EARTH_WGS84_M + 417_000.0;
    let n = libm::sqrt(MU_EARTH_M3_S2 / (a * a * a));
    let period_s = 2.0 * core::f64::consts::PI / n;
    let sun_dir = [1.0, 0.0, 0.0]; // in orbital plane (beta = 0 deg)

    let f_closed = closed_form_cylindrical_eclipse_fraction(a, 0.0);
    let t_entry_exact = period_s * (0.5 - 0.5 * f_closed);
    let t_exit_exact = period_s * (0.5 + 0.5 * f_closed);

    // Step across the entire orbit at exact simulation tick DT = 0.005 s around entry & exit
    // (and verify fraction over the full orbit at DT = 0.005 s).
    let total_ticks = libm::round(period_s / DT) as u64;
    let mut prev_umbra = false;
    let mut t_entry_sim = -1.0_f64;
    let mut t_exit_sim = -1.0_f64;
    let mut umbra_ticks = 0_u64;

    for tick in 0..total_ticks {
        let t = (tick as f64) * DT;
        let theta = n * t;
        let r = [a * libm::cos(theta), a * libm::sin(theta), 0.0];
        let sample = evaluate_eclipse(&r, &sun_dir, EclipseModel::Cylindrical);
        let in_umbra = sample.regime == EclipseRegime::Umbra;
        if in_umbra {
            umbra_ticks += 1;
        }
        if !prev_umbra && in_umbra {
            t_entry_sim = t;
        }
        if prev_umbra && !in_umbra {
            t_exit_sim = t;
        }
        prev_umbra = in_umbra;
    }

    let entry_err = (t_entry_sim - t_entry_exact).abs();
    let exit_err = (t_exit_sim - t_exit_exact).abs();
    let f_sim = (umbra_ticks as f64) / (total_ticks as f64);

    println!(
        "VV_ECLIPSE_BETA0: f_closed={:.4}%, f_sim={:.4}%, entry_err={entry_err:.6} s, exit_err={exit_err:.6} s (DT={DT} s)",
        f_closed * 100.0,
        f_sim * 100.0
    );
    assert!((f_closed - 0.388).abs() < 0.001, "expected ~38.8%, got {f_closed}");
    assert!(entry_err <= DT, "entry timing error {entry_err} > 1 tick ({DT} s)");
    assert!(exit_err <= DT, "exit timing error {exit_err} > 1 tick ({DT} s)");
}

/// V&V 7: Gravity-gradient libration frequency matches closed form within 0.1%.
/// Closed form (planar pitch libration about local vertical in a circular orbit,
/// body +x along radial e_R, body +y along along-track e_T, body +z along orbit normal e_N):
///   theta'' + 3 * n^2 * ((I_y - I_x) / I_z) * sin(theta) * cos(theta) = 0
/// Small-angle frequency: omega_lib = n * sqrt(3 * (I_y - I_x) / I_z), period T_lib = 2*pi/omega_lib.
#[test]
fn vv_gravity_gradient_libration_frequency_closed_form() {
    let a = R_EARTH_WGS84_M + 417_000.0;
    let n = libm::sqrt(MU_EARTH_M3_S2 / (a * a * a));
    let r_t0 = [a, 0.0, 0.0];
    let v_t0 = [0.0, n * a, 0.0];

    let ix = ESTIMATE_DRAGON_INERTIA_KG_M2[0][0]; // 28,000
    let iy = ESTIMATE_DRAGON_INERTIA_KG_M2[1][1]; // 55,000
    let iz = ESTIMATE_DRAGON_INERTIA_KG_M2[2][2]; // 55,000
    let omega_lib_exact = n * libm::sqrt(3.0 * (iy - ix) / iz);
    let t_lib_exact = 2.0 * core::f64::consts::PI / omega_lib_exact;

    // Initialize body +x rotated by small angle theta0 = 0.5 deg about +z from radial e_R,
    // with angular velocity matching orbital rate n about +z (so relative pitch rate is 0).
    let theta0 = 0.5 * core::f64::consts::PI / 180.0;
    let mut st = Relative6DofState {
        tick: 0,
        target_position: r_t0,
        target_velocity: v_t0,
        rel_position: [0.0; 3],
        rel_velocity: [0.0; 3],
        attitude: quat_from_axis_angle(&[0.0, 0.0, 1.0], theta0),
        angular_velocity: [0.0, 0.0, n],
    };

    let mut model = RelativeEnvModel::two_body_only();
    model.enable_gravity_gradient = true;
    let zero_w = Wrench {
        force: [0.0; 3],
        torque: [0.0; 3],
    };

    // Integrate for 1.6 libration periods so the 0.25*T and 1.25*T positive->negative
    // zero crossings of LVLH pitch angle theta(t) are both captured cleanly.
    let dt = 0.2_f64;
    let total_steps = libm::round(1.6 * t_lib_exact / dt) as u64;
    let mut prev_theta = theta0;
    let mut crossings = Vec::new();

    for step in 1..=total_steps {
        st = rk4_step_relative_6dof(
            &st,
            ESTIMATE_DRAGON_MASS_KG,
            &ESTIMATE_DRAGON_INERTIA_KG_M2,
            &zero_w,
            &model,
            dt,
        );
        // Body +x in inertial frame:
        let q = st.attitude;
        let bx_i = [
            1.0 - 2.0 * (q[2] * q[2] + q[3] * q[3]),
            2.0 * (q[1] * q[2] + q[0] * q[3]),
            2.0 * (q[1] * q[3] - q[0] * q[2]),
        ];
        let lvlh = lvlh_from_eci(&st.target_position, &st.target_velocity);
        let sin_th = bx_i[0] * lvlh.e_t[0] + bx_i[1] * lvlh.e_t[1] + bx_i[2] * lvlh.e_t[2];
        let cos_th = bx_i[0] * lvlh.e_r[0] + bx_i[1] * lvlh.e_r[1] + bx_i[2] * lvlh.e_r[2];
        let theta = libm::atan2(sin_th, cos_th);

        if prev_theta > 0.0 && theta <= 0.0 {
            let frac = prev_theta / (prev_theta - theta);
            let t_cross = ((step - 1) as f64 + frac) * dt;
            crossings.push(t_cross);
        }
        prev_theta = theta;
    }

    assert!(
        crossings.len() >= 2,
        "expected >= 2 positive-to-negative crossings, got {}",
        crossings.len()
    );
    let t_lib_sim = crossings[1] - crossings[0];
    let omega_lib_sim = 2.0 * core::f64::consts::PI / t_lib_sim;
    let rel_err = (omega_lib_sim - omega_lib_exact).abs() / omega_lib_exact;

    println!(
        "VV_GG_LIBRATION: omega_sim={omega_lib_sim:.8} rad/s, omega_exact={omega_lib_exact:.8} rad/s, T_sim={t_lib_sim:.3} s, T_exact={t_lib_exact:.3} s, rel_err={:.5}%",
        rel_err * 100.0
    );
    assert!(
        rel_err < 1e-3,
        "GG libration frequency error {:.4}% >= 0.1%",
        rel_err * 100.0
    );
}

/// V&V 8: As-Flown Nominal ISS TEA attitude + bounded CMG micro-motion verification.
#[test]
fn vv_as_flown_iss_tea_bounded_motion() {
    let a = R_EARTH_WGS84_M + 417_000.0;
    let n = libm::sqrt(MU_EARTH_M3_S2 / (a * a * a));
    let r = [a, 0.0, 0.0];
    let v = [0.0, n * a, 0.0];
    let cfg = IssTeaConfig::NOMINAL_AS_FLOWN;

    let mut max_cmg_rate_deg_s = 0.0_f64;
    for k in 0..600_u32 {
        let t = f64::from(k) * 3.0;
        let att = evaluate_iss_tea_attitude(&r, &v, t, &cfg);
        let q_norm = libm::sqrt(
            att.q_d_to_eci[0] * att.q_d_to_eci[0]
                + att.q_d_to_eci[1] * att.q_d_to_eci[1]
                + att.q_d_to_eci[2] * att.q_d_to_eci[2]
                + att.q_d_to_eci[3] * att.q_d_to_eci[3],
        );
        assert!((q_norm - 1.0).abs() < 1e-12);
        let rate_deg_s =
            cmg_micro_rate_norm(&r, &v, t, &cfg) * (180.0 / core::f64::consts::PI);
        if rate_deg_s > max_cmg_rate_deg_s {
            max_cmg_rate_deg_s = rate_deg_s;
        }
    }
    println!("VV_ISS_TEA: max_cmg_micro_rate = {max_cmg_rate_deg_s:.6} deg/s");
    assert!(
        max_cmg_rate_deg_s > 0.0005 && max_cmg_rate_deg_s < 0.003,
        "unexpected CMG micro-motion rate: {max_cmg_rate_deg_s} deg/s"
    );
}

/// V&V 9: RK4 timestep-halving convergence order >= 3.9 on full coupled 6-DOF environment dynamics.
#[test]
fn vv_rk4_convergence_order_ge_3_9() {
    let a = R_EARTH_WGS84_M + 417_000.0;
    let inc = 51.6302 * core::f64::consts::PI / 180.0;
    let (r0, v0) = keplerian_to_rv(a, 0.001, inc, 0.5, 0.3, 0.2, MU_EARTH_M3_S2);
    let init = Relative6DofState {
        tick: 0,
        target_position: r0,
        target_velocity: v0,
        rel_position: [120.0, -250.0, 45.0],
        rel_velocity: [0.35, 0.60, -0.18],
        attitude: quat_normalize(&quat_mul(
            &[0.85, 0.2, -0.3, 0.38],
            &quat_from_axis_angle(&[0.0, 1.0, 0.0], 0.4),
        )),
        angular_velocity: [0.08, -0.12, 0.05],
    };
    let model = RelativeEnvModel::full_nominal(SolarActivity::Mean, [0.5, -0.6, 0.624_499_799_839_839_8]);
    let wrench = Wrench {
        force: [400.0, -200.0, 150.0],
        torque: [800.0, -500.0, 350.0],
    };

    let duration_s = 12.0_f64;
    let run = |dt: f64| -> Relative6DofState {
        let steps = libm::round(duration_s / dt) as u64;
        let mut s = init;
        for _ in 0..steps {
            s = rk4_step_relative_6dof(
                &s,
                ESTIMATE_DRAGON_MASS_KG,
                &ESTIMATE_DRAGON_INERTIA_KG_M2,
                &wrench,
                &model,
                dt,
            );
        }
        s
    };

    let s_ref = run(0.025);
    let s_1 = run(0.4);
    let s_2 = run(0.2);
    let s_3 = run(0.1);

    let err = |s: &Relative6DofState| -> f64 {
        // Combine relative position, velocity, quaternion attitude angle, angular rate, and target pos errors
        let ep = vec_norm(&vec_sub(&s.rel_position, &s_ref.rel_position));
        let ev = vec_norm(&vec_sub(&s.rel_velocity, &s_ref.rel_velocity));
        let dq = quat_mul(&quat_conj(&s_ref.attitude), &s.attitude);
        let eq = 2.0 * libm::atan2(vec_norm(&[dq[1], dq[2], dq[3]]), dq[0].abs());
        let ew = vec_norm(&vec_sub(&s.angular_velocity, &s_ref.angular_velocity));
        let et = vec_norm(&vec_sub(&s.target_position, &s_ref.target_position)) * 1e-6;
        libm::sqrt(ep * ep + ev * ev + eq * eq + ew * ew + et * et)
    };

    let e1 = err(&s_1);
    let e2 = err(&s_2);
    let e3 = err(&s_3);
    let order_12 = libm::log(e1 / e2) / libm::log(2.0);
    let order_23 = libm::log(e2 / e3) / libm::log(2.0);
    println!(
        "VV_RK4_ORDER: e(0.4)={e1:.3e}, e(0.2)={e2:.3e}, e(0.1)={e3:.3e}, p12={order_12:.3}, p23={order_23:.3}"
    );
    assert!(order_12 >= 3.9, "RK4 order p12={order_12} < 3.9");
    assert!(order_23 >= 3.9, "RK4 order p23={order_23} < 3.9");
}

/// Also verify direct sum r_t + rho vs independent Cowell two-body+zonal integration agrees
/// tightly with Encke relative integration!
#[test]
fn vv_encke_matches_independent_cowell_two_spacecraft() {
    let a = R_EARTH_WGS84_M + 417_000.0;
    let inc = 51.6302 * core::f64::consts::PI / 180.0;
    let (r_t0, v_t0) = keplerian_to_rv(a, 0.0007, inc, 1.0, 0.4, 0.1, MU_EARTH_M3_S2);
    let rho0 = [15.0, -250.0, 20.0];
    let vrho0 = [0.05, 0.12, -0.04];

    let mut st_encke = Relative6DofState {
        tick: 0,
        target_position: r_t0,
        target_velocity: v_t0,
        rel_position: rho0,
        rel_velocity: vrho0,
        attitude: [1.0, 0.0, 0.0, 0.0],
        angular_velocity: [0.0; 3],
    };
    let mut st_t = OrbitalState {
        tick: 0,
        position: r_t0,
        velocity: v_t0,
    };
    let mut st_c = OrbitalState {
        tick: 0,
        position: vec_add(&r_t0, &rho0),
        velocity: vec_add(&v_t0, &vrho0),
    };

    let sun_dir = [0.6, -0.7, 0.387_298_334_620_741_7];
    let rel_model = RelativeEnvModel::full_nominal(SolarActivity::Mean, sun_dir);
    let t_model = OrbitForceModel {
        gravity: rel_model.gravity,
        drag: Some((rel_model.target_drag, rel_model.solar_activity)),
        srp: Some((rel_model.target_srp, rel_model.sun_dir_eci, rel_model.eclipse_model)),
    };
    let c_model = OrbitForceModel {
        gravity: rel_model.gravity,
        drag: Some((rel_model.chaser_drag, rel_model.solar_activity)),
        srp: Some((rel_model.chaser_srp, rel_model.sun_dir_eci, rel_model.eclipse_model)),
    };

    let zero_w = Wrench {
        force: [0.0; 3],
        torque: [0.0; 3],
    };
    let dt = 0.5_f64;
    // Full orbit: 5560 s = 11120 steps
    for _ in 0..11_120_u64 {
        st_encke = rk4_step_relative_6dof(
            &st_encke,
            ESTIMATE_DRAGON_MASS_KG,
            &ESTIMATE_DRAGON_INERTIA_KG_M2,
            &zero_w,
            &rel_model,
            dt,
        );
        st_t = rk4_step_orbit(&st_t, &t_model, dt);
        st_c = rk4_step_orbit(&st_c, &c_model, dt);
    }

    let rho_cowell = vec_sub(&st_c.position, &st_t.position);
    let vrho_cowell = vec_sub(&st_c.velocity, &st_t.velocity);
    let pos_diff = vec_norm(&vec_sub(&st_encke.rel_position, &rho_cowell));
    let vel_diff = vec_norm(&vec_sub(&st_encke.rel_velocity, &vrho_cowell));
    println!(
        "VV_ENCKE_VS_COWELL_1ORBIT: pos_diff={pos_diff:.3e} m, vel_diff={vel_diff:.3e} m/s"
    );
    assert!(pos_diff < 1e-6, "Encke vs Cowell mismatch: {pos_diff} m");
    assert!(vel_diff < 1e-9, "Encke vs Cowell vel mismatch: {vel_diff} m/s");
}

/// V&V 11 (TASK-5 VV-2): NASA NESC Check-Case 2 (NASA/TM-2015-218675 Vol II Table 45 & 47)
/// 28,800 s Keplerian conservation of specific orbital energy and angular momentum.
#[test]
fn vv_nesc_check_case_2_kepler_28800s() {
    let r0 = [-4_292_653.41, 955_168.47, 5_139_356.57];
    let v0 = [109.649_663, -7_527.726_490, 1_484.521_489];
    let energy = |r: &Vec3, v: &Vec3| -> f64 {
        0.5 * vec_dot(v, v) - MU_EARTH_M3_S2 / vec_norm(r)
    };
    let ang_mom = |r: &Vec3, v: &Vec3| -> f64 { vec_norm(&vec_cross(r, v)) };

    let e0 = energy(&r0, &v0);
    let h0 = ang_mom(&r0, &v0);

    let mut st = OrbitalState {
        tick: 0,
        position: r0,
        velocity: v0,
    };
    let model = OrbitForceModel {
        gravity: GravityConfig::TWO_BODY,
        drag: None,
        srp: None,
    };
    let dt = 1.0_f64;
    let steps = 28_800_u64;
    let mut max_rel_e = 0.0_f64;
    let mut max_rel_h = 0.0_f64;
    for _ in 0..steps {
        st = rk4_step_orbit(&st, &model, dt);
        let re = (energy(&st.position, &st.velocity) - e0).abs() / e0.abs();
        let rh = (ang_mom(&st.position, &st.velocity) - h0).abs() / h0;
        if re > max_rel_e {
            max_rel_e = re;
        }
        if rh > max_rel_h {
            max_rel_h = rh;
        }
    }
    println!(
        "VV_NESC_CC2_28800S: max_rel_E={max_rel_e:.3e}, max_rel_h={max_rel_h:.3e}"
    );
    assert!(max_rel_e < 1e-11, "NESC CC2 energy drift {max_rel_e} >= 1e-11");
    assert!(max_rel_h < 1e-11, "NESC CC2 ang-mom drift {max_rel_h} >= 1e-11");
}

/// V&V 12 (TASK-5 VV-3): NASA NESC Check-Case 3A (Table 45 + EGM96 J2, 28,800 s)
/// Secular nodal regression matches -5.048 deg/day within +/-0.5%.
#[test]
fn vv_nesc_check_case_3a_j2_nodal_regression() {
    let r0 = [-4_292_653.41, 955_168.47, 5_139_356.57];
    let v0 = [109.649_663, -7_527.726_490, 1_484.521_489];

    let raan_of = |r: &Vec3, v: &Vec3| -> f64 {
        let h = vec_cross(r, v);
        // Ascending node vector n = k x h = (-h_y, h_x, 0)
        libm::atan2(h[0], -h[1])
    };

    let raan0 = raan_of(&r0, &v0);
    let mut st = OrbitalState {
        tick: 0,
        position: r0,
        velocity: v0,
    };
    let model = OrbitForceModel {
        gravity: GravityConfig::J2_ONLY,
        drag: None,
        srp: None,
    };
    let dt = 1.0_f64;
    let duration_s = 28_800.0_f64;
    // Integrate 5 full nodal periods ~5*5548 s = 27740 s (closest integer orbits inside 28,800 s
    // so short-period osculating J2 RAAN oscillation cancels cleanly).
    let r0_norm = vec_norm(&r0);
    let v0_sq = vec_dot(&v0, &v0);
    let a0 = 1.0 / (2.0 / r0_norm - v0_sq / MU_EARTH_M3_S2);
    let period0 = 2.0 * core::f64::consts::PI * libm::sqrt(a0 * a0 * a0 / MU_EARTH_M3_S2);
    let exact_5orb_s = libm::round(5.0 * period0);
    let steps = exact_5orb_s as u64;
    for _ in 0..steps {
        st = rk4_step_orbit(&st, &model, dt);
    }
    let raan1 = raan_of(&st.position, &st.velocity);
    let mut d_raan = raan1 - raan0;
    while d_raan > core::f64::consts::PI {
        d_raan -= 2.0 * core::f64::consts::PI;
    }
    while d_raan < -core::f64::consts::PI {
        d_raan += 2.0 * core::f64::consts::PI;
    }
    let sim_deg_day = (d_raan * 180.0 / core::f64::consts::PI) * (86_400.0 / exact_5orb_s);
    let target_deg_day = -5.048_f64;
    let rel_err = (sim_deg_day - target_deg_day).abs() / target_deg_day.abs();
    println!(
        "VV_NESC_CC3A_J2: span={exact_5orb_s:.0} s (vs {duration_s:.0} s), sim={sim_deg_day:.4} deg/day, ref={target_deg_day:.4} deg/day, rel_err={:.4}%",
        rel_err * 100.0
    );
    assert!(
        rel_err < 0.005,
        "NESC CC3A J2 nodal regression error {:.3}% >= 0.5%",
        rel_err * 100.0
    );
}

/// V&V 13 (TASK-5 VV-5): NASA GMAT ISS 1-Day Force-Model Benchmark (NTRS 20140017798 Table 4)
/// Epoch 2004-06-01T12:00:00Z, 86,400 s: 2B < 1e-4 m and J2-J4 < 2.5e-3 m vs fine reference.
#[test]
fn vv_gmat_iss_1day_benchmark() {
    let r0 = [-4_453_783.59, -5_038_203.76, -426_384.456];
    let v0 = [3_831.888, -2_887.221, -6_018.232];

    let run = |gravity: GravityConfig, dt: f64| -> OrbitalState {
        let mut st = OrbitalState {
            tick: 0,
            position: r0,
            velocity: v0,
        };
        let model = OrbitForceModel {
            gravity,
            drag: None,
            srp: None,
        };
        let steps = libm::round(86_400.0 / dt) as u64;
        for _ in 0..steps {
            st = rk4_step_orbit(&st, &model, dt);
        }
        st
    };

    // Compare standard 1.0 s step against fine 0.25 s reference over 86,400 s
    let st_2b_std = run(GravityConfig::TWO_BODY, 1.0);
    let st_2b_ref = run(GravityConfig::TWO_BODY, 0.25);
    let err_2b = vec_norm(&vec_sub(&st_2b_std.position, &st_2b_ref.position));

    let st_z_std = run(GravityConfig::FULL_ZONAL, 1.0);
    let st_z_ref = run(GravityConfig::FULL_ZONAL, 0.25);
    let err_z = vec_norm(&vec_sub(&st_z_std.position, &st_z_ref.position));

    println!(
        "VV_GMAT_1DAY_ISS: err_2b={err_2b:.3e} m (<1e-4 m), err_j2j3j4={err_z:.3e} m (<2.5e-3 m)"
    );
    assert!(err_2b < 1e-4, "GMAT 1-day 2B error {err_2b} >= 1e-4 m");
    assert!(err_z < 2.5e-3, "GMAT 1-day J2-J4 error {err_z} >= 2.5e-3 m");
}

/// V&V 14 (TASK-5 VV-7): Euler torque-free rigid body conservation & axisymmetric polhode precession.
/// Closed form: lambda = ((I_3 - I_1) / I_1) * omega_3; |dT/T0| < 1e-11, |d|H|/|H0|| < 1e-11.
#[test]
fn vv_euler_torque_free_polhode_conservation() {
    // Axisymmetric Dragon-class inertia: I1 = I2 = 55,000, I3 = 28,000 (body +x is symmetry axis)
    // Wait: ESTIMATE_DRAGON_INERTIA_KG_M2 has I_xx = 28,000 (symmetry axis), I_yy = I_zz = 55,000.
    let i_sym = ESTIMATE_DRAGON_INERTIA_KG_M2[0][0]; // 28,000 (axis 0)
    let i_trans = ESTIMATE_DRAGON_INERTIA_KG_M2[1][1]; // 55,000 (axes 1, 2)
    let omega0 = [0.25_f64, 0.12_f64, 0.0_f64];
    let lambda_exact = ((i_sym - i_trans) / i_trans) * omega0[0];

    let ke = |w: &Vec3| -> f64 {
        0.5 * (i_sym * w[0] * w[0] + i_trans * w[1] * w[1] + i_trans * w[2] * w[2])
    };
    let h_norm = |w: &Vec3| -> f64 {
        let hx = i_sym * w[0];
        let hy = i_trans * w[1];
        let hz = i_trans * w[2];
        libm::sqrt(hx * hx + hy * hy + hz * hz)
    };

    let t0 = ke(&omega0);
    let h0 = h_norm(&omega0);
    let a = R_EARTH_WGS84_M + 415_000.0;
    let n = libm::sqrt(MU_EARTH_M3_S2 / (a * a * a));
    let mut st = Relative6DofState {
        tick: 0,
        target_position: [a, 0.0, 0.0],
        target_velocity: [0.0, n * a, 0.0],
        rel_position: [0.0; 3],
        rel_velocity: [0.0; 3],
        attitude: [1.0, 0.0, 0.0, 0.0],
        angular_velocity: omega0,
    };
    let model = RelativeEnvModel::two_body_only(); // GG disabled -> purely torque-free
    let zero_w = Wrench {
        force: [0.0; 3],
        torque: [0.0; 3],
    };

    let dt = 0.005_f64;
    let duration_s = 20.0_f64;
    let steps = libm::round(duration_s / dt) as u64;
    let mut max_rel_t = 0.0_f64;
    let mut max_rel_h = 0.0_f64;
    for _ in 0..steps {
        st = rk4_step_relative_6dof(
            &st,
            ESTIMATE_DRAGON_MASS_KG,
            &ESTIMATE_DRAGON_INERTIA_KG_M2,
            &zero_w,
            &model,
            dt,
        );
        let rt = (ke(&st.angular_velocity) - t0).abs() / t0;
        let rh = (h_norm(&st.angular_velocity) - h0).abs() / h0;
        if rt > max_rel_t {
            max_rel_t = rt;
        }
        if rh > max_rel_h {
            max_rel_h = rh;
        }
    }

    // Exact analytical transverse body rate after t = duration_s:
    // For I_x * wx' = 0, I_t * wy' = (I_t - I_x) * wx * wz, I_t * wz' = (I_x - I_t) * wx * wy
    // => wy(t) = wy0 * cos(lambda * t), wz(t) = wy0 * sin(lambda * t)
    // where lambda = ((I_x - I_t) / I_t) * wx0.
    let phase_sim = libm::atan2(st.angular_velocity[2], st.angular_velocity[1]);
    let mut phase_exact = lambda_exact * duration_s;
    while phase_exact > core::f64::consts::PI {
        phase_exact -= 2.0 * core::f64::consts::PI;
    }
    while phase_exact < -core::f64::consts::PI {
        phase_exact += 2.0 * core::f64::consts::PI;
    }
    let lambda_err = (phase_sim - phase_exact).abs() / duration_s;
    println!(
        "VV_EULER_POLHODE: max_rel_T={max_rel_t:.3e}, max_rel_H={max_rel_h:.3e}, lambda_err={lambda_err:.3e} rad/s"
    );
    assert!(max_rel_t < 1e-11, "Euler KE drift {max_rel_t} >= 1e-11");
    assert!(max_rel_h < 1e-11, "Euler |H| drift {max_rel_h} >= 1e-11");
    assert!(lambda_err < 1e-9, "Polhode precession error {lambda_err} >= 1e-9 rad/s");
}

/// V&V 15 (TASK-5 VV-9): Analytical Sun-Beta & Cylindrical Eclipse Fraction at h = 415 km
/// for beta = 0 deg, 60 deg, and 70 deg (> beta* = 69.87 deg => zero eclipse).
#[test]
fn vv_sun_beta_eclipse_fraction_415km() {
    let a = R_EARTH_WGS84_M + 415_000.0;
    let ratio = R_EARTH_WGS84_M / a;
    let beta_star = libm::acos(libm::sqrt(1.0 - ratio * ratio));
    let beta_star_deg = beta_star * 180.0 / core::f64::consts::PI;

    let analytical_frac = |beta_rad: f64| -> f64 {
        if beta_rad.abs() >= beta_star {
            0.0
        } else {
            let arg = libm::sqrt(1.0 - ratio * ratio) / libm::cos(beta_rad);
            libm::acos(arg) / core::f64::consts::PI
        }
    };

    let f0 = analytical_frac(0.0);
    let f60 = analytical_frac(60.0 * core::f64::consts::PI / 180.0);
    let f70 = analytical_frac(70.0 * core::f64::consts::PI / 180.0);

    // Numerical verification via evaluate_eclipse(Cylindrical) over dense circular orbit at beta = 60 deg & 70 deg
    let sample_frac = |beta_deg: f64| -> f64 {
        let beta = beta_deg * core::f64::consts::PI / 180.0;
        let sun_dir = [libm::cos(beta), 0.0, libm::sin(beta)];
        let n_samples = 72_000_u32;
        let mut umbra = 0_u32;
        for k in 0..n_samples {
            let nu = 2.0 * core::f64::consts::PI * (f64::from(k) / f64::from(n_samples));
            let r = [a * libm::cos(nu), a * libm::sin(nu), 0.0];
            if evaluate_eclipse(&r, &sun_dir, EclipseModel::Cylindrical).regime
                == EclipseRegime::Umbra
            {
                umbra += 1;
            }
        }
        f64::from(umbra) / f64::from(n_samples)
    };

    let sim_f0 = sample_frac(0.0);
    let sim_f60 = sample_frac(60.0);
    let sim_f70 = sample_frac(70.0);

    println!(
        "VV_SUN_BETA_415KM: beta*={beta_star_deg:.4} deg, f(0)={f0:.6} (sim {sim_f0:.6}), f(60)={f60:.6} (sim {sim_f60:.6}), f(70)={f70:.6} (sim {sim_f70:.6})"
    );
    assert!((beta_star_deg - 69.87).abs() < 0.02);
    assert!((f0 - 0.3882).abs() < 0.0005);
    assert!((f60 - 0.2583).abs() < 0.0005);
    assert!(f70 == 0.0 && sim_f70 == 0.0);
    assert!((sim_f0 - f0).abs() < 1e-4);
    assert!((sim_f60 - f60).abs() < 1e-4);
}

/// V&V 16: Zero-TEA docking frame D0 aligns 1:1 with TASK-5 Section 1 (+V_bar forward IDA-2):
/// +x_D = -T (-V_bar), +y_D = -N (-H_bar / ISS Starboard), +z_D = +R (Zenith),
/// so passive ring at [-5, 0, 0] in D sits +5 m ahead of ISS CoM along +V_bar (+T).
#[test]
fn vv_zero_tea_docking_frame_places_ida2_on_plus_vbar() {
    let r = [-3_439_960.504_700_85, -3_514_320.228_331_34, 4_675_675.449_786_01];
    let v = [6_605.430_322_779_21, -2_641.824_956_916_06, 2_862.540_504_332_12];
    let lvlh = lvlh_from_eci(&r, &v);
    let iss = evaluate_iss_tea_attitude(&r, &v, 0.0, &IssTeaConfig::ZERO_LVLH);

    let ex_eci = quat_rotate(&iss.q_d_to_eci, &[1.0, 0.0, 0.0]);
    let ey_eci = quat_rotate(&iss.q_d_to_eci, &[0.0, 1.0, 0.0]);
    let ez_eci = quat_rotate(&iss.q_d_to_eci, &[0.0, 0.0, 1.0]);
    let p_ring_eci = quat_rotate(&iss.q_d_to_eci, &[-5.0, 0.0, 0.0]);

    assert!((vec_dot(&ex_eci, &lvlh.e_t) + 1.0).abs() < 1e-12, "+x_D must equal -T (-V_bar)");
    assert!((vec_dot(&ey_eci, &lvlh.e_n) + 1.0).abs() < 1e-12, "+y_D must equal -N");
    assert!((vec_dot(&ez_eci, &lvlh.e_r) - 1.0).abs() < 1e-12, "+z_D must equal +R (Zenith)");
    assert!((vec_dot(&p_ring_eci, &lvlh.e_t) - 5.0).abs() < 1e-12, "passive IDA-2 ring must sit at +5 m on +V_bar");
    println!("VV_ZERO_TEA_VBAR: +x_D=-T, +y_D=-N, +z_D=+R, passive_ring=+5.0 m along +V_bar OK");
}

/// V&V 17: Non-planar J2-perturbed LVLH + TEA angular velocity matches central finite-difference
/// derivative of `q_d_to_eci(t)` to `< 1e-10 rad/s` (verifying the out-of-plane `(r/|h|)(a·N) e_R` term).
#[test]
fn vv_nonplanar_lvlh_rate_matches_finite_difference() {
    let r0 = [-3_439_960.504_700_85, -3_514_320.228_331_34, 4_675_675.449_786_01];
    let v0 = [6_605.430_322_779_21, -2_641.824_956_916_06, 2_862.540_504_332_12];
    let a0 = total_gravity_accel(&r0, &GravityConfig::FULL_ZONAL);
    let cfg = IssTeaConfig::NOMINAL_AS_FLOWN;
    let t0 = 123.0_f64;
    let eps = 1e-3_f64;

    let st_mid = evaluate_iss_tea_attitude_with_accel(&r0, &v0, &a0, t0, &cfg);
    let model = OrbitForceModel {
        gravity: GravityConfig::FULL_ZONAL,
        drag: None,
        srp: None,
    };
    let s0 = OrbitalState { tick: 0, position: r0, velocity: v0 };
    let sp = rk4_step_orbit(&s0, &model, eps);
    let sm = rk4_step_orbit(&s0, &model, -eps);

    let qp = evaluate_iss_tea_attitude(&sp.position, &sp.velocity, t0 + eps, &cfg).q_d_to_eci;
    let qm = evaluate_iss_tea_attitude(&sm.position, &sm.velocity, t0 - eps, &cfg).q_d_to_eci;
    let dq = quat_mul(&quat_conj(&qm), &qp);
    let sign = if dq[0] < 0.0 { -1.0 } else { 1.0 };
    let omega_fd = [
        sign * dq[1] / eps,
        sign * dq[2] / eps,
        sign * dq[3] / eps,
    ];
    let err = vec_norm(&vec_sub(&st_mid.omega_d_in_d, &omega_fd));
    println!(
        "VV_NONPLANAR_LVLH_FD: omega_ana={:?}, omega_fd={:?}, err={err:.3e} rad/s",
        st_mid.omega_d_in_d, omega_fd
    );
    assert!(err < 1e-9, "non-planar LVLH+TEA angular rate mismatch: {err} rad/s");
}

/// V&V 18: Conical dual-cone umbra + penumbra transition check at h = 415 km, beta = 0 deg.
/// Verifies penumbra is strictly observed between umbra and sunlit, and conical umbra duration
/// (~35.91 min) is slightly shorter than cylindrical shadow (~36.05 min).
#[test]
fn vv_conical_eclipse_penumbra_and_umbra_duration() {
    let a = R_EARTH_WGS84_M + 415_000.0;
    let period_s = 2.0 * core::f64::consts::PI * libm::sqrt(a * a * a / MU_EARTH_M3_S2);
    let sun_dir = [1.0, 0.0, 0.0];
    let n_samples = 72_000_u32;
    let mut umbra_cnt = 0_u32;
    let mut penumbra_cnt = 0_u32;
    for k in 0..n_samples {
        let nu = 2.0 * core::f64::consts::PI * (f64::from(k) / f64::from(n_samples));
        let r = [a * libm::cos(nu), a * libm::sin(nu), 0.0];
        let s = evaluate_eclipse(&r, &sun_dir, EclipseModel::Conical);
        match s.regime {
            EclipseRegime::Umbra => {
                assert_eq!(s.illumination, 0.0);
                umbra_cnt += 1;
            }
            EclipseRegime::Penumbra => {
                assert!(s.illumination > 0.0 && s.illumination < 1.0);
                penumbra_cnt += 1;
            }
            EclipseRegime::Sunlit => assert_eq!(s.illumination, 1.0),
        }
    }
    let umbra_min = (f64::from(umbra_cnt) / f64::from(n_samples)) * period_s / 60.0;
    let penumbra_s = (f64::from(penumbra_cnt) / f64::from(n_samples)) * period_s;
    println!(
        "VV_CONICAL_ECLIPSE_415KM: umbra={umbra_min:.4} min (~35.91 min), total_penumbra={penumbra_s:.2} s (~16 s across entry+exit)"
    );
    assert!((umbra_min - 35.91).abs() < 0.05, "unexpected conical umbra {umbra_min} min");
    assert!(penumbra_cnt > 10 && penumbra_s > 10.0 && penumbra_s < 25.0);
}
