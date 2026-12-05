//! SpaceBench v2 Phase 3 — Relative Navigation Sensor Suite V&V Tests.

use spacebench_core::{DT, FNV_OFFSET};
use spacebench_dock2::scenario2::{
    Dock2Kinematics, compute_dock2_kinematics, generate_as_flown_scenario,
    initial_state_from_scenario,
};
use spacebench_dock2::sensors::{
    DRAGONEYE_CADENCE_TICKS, DRAGONEYE_IFOV_RAD, DRAGONEYE_SATURATION_SPIKE_M,
    DRAGONEYE_SIGMA_AZ_RAD, DRAGONEYE_SIGMA_EL_RAD, IMU_ACCEL_VRW_M_S32,
    IMU_GYRO_ARW_RAD_SQRT_S, OPTICAL_PDT_CADENCE_TICKS, RelNavSensorSuite,
    STAR_TRACKER_CADENCE_TICKS, STAR_TRACKER_EARTH_LIMB_MARGIN_RAD, STAR_TRACKER_SIGMA_CROSS_RAD,
    STAR_TRACKER_SIGMA_ROLL_RAD, SensorFaultConfig, SensorStatus, SensorSuiteConfig,
    dragoneye_range_sigma_m, earth_apparent_radius_rad, hash_sensor_packet, optical_pdt_sigmas,
    run_sensors_eclipse_fixture, scripted_sensors_run,
};
use spacebench_env::constants::R_EARTH_WGS84_M;
use spacebench_env::gravity::total_gravity_accel;
use spacebench_env::math::{quat_conj, quat_mul, quat_normalize};
use spacebench_env::propagator::Relative6DofState;
use spacebench_env::srp_eclipse::{EclipseModel, EclipseRegime};

const DEG: f64 = core::f64::consts::PI / 180.0;

fn make_kin(range_m: f64, dy: f64, dz: f64) -> Dock2Kinematics {
    Dock2Kinematics {
        d_ring_d: [-range_m, dy, dz],
        u_ring_d: [0.08, 0.0, 0.0],
        q_body_to_d: [1.0, 0.0, 0.0, 0.0],
        omega_rel_body: [0.0; 3],
        omega_rel_d: [0.0; 3],
        chaser_com_d: [-range_m - 4.0, dy, dz],
        cg_lateral_speed_m_s: 0.0,
        inside_corridor: true,
    }
}

fn make_sunlit_state() -> Relative6DofState {
    // Target & chaser on +x_ECI sunlit side, attitude aligned with ECI (+x_B = +x_ECI)
    let r = R_EARTH_WGS84_M + 415_000.0;
    Relative6DofState {
        tick: 0,
        target_position: [r, 0.0, 0.0],
        target_velocity: [0.0, 7_660.0, 0.0],
        rel_position: [-50.0, 0.0, 0.0],
        rel_velocity: [0.0; 3],
        attitude: [1.0, 0.0, 0.0, 0.0],
        angular_velocity: [0.001, -0.002, 0.0005],
    }
}

#[test]
fn vv_p3_dragoneye_noise_statistics_and_cadence() {
    let mut cfg = SensorSuiteConfig::flight_realistic(101);
    cfg.enable_lidar_quantization = false;
    let mut suite = RelNavSensorSuite::new(cfg);

    let state = make_sunlit_state();
    let sun_dir = [0.0, 1.0, 0.0];

    // Verify exact 5 Hz cadence (valid on multiples of 40, NotUpdated otherwise)
    let kin25 = make_kin(25.0, 0.0, 0.0);
    for tick in 0..80_u64 {
        let pkt = suite.sample(&state, &kin25, &[0.0; 3], &sun_dir, tick);
        if tick.is_multiple_of(DRAGONEYE_CADENCE_TICKS) {
            assert_eq!(pkt.lidar.status, SensorStatus::Nominal);
        } else {
            assert_eq!(pkt.lidar.status, SensorStatus::NotUpdated);
        }
    }

    // Statistical validation across 3 range tiers (25 m, 200 m, 750 m), N = 4,000 samples each
    let n = 4_000_usize;
    for &range_true in &[25.0_f64, 200.0, 750.0] {
        let kin = make_kin(range_true, 0.0, 0.0);
        let sigma_r_exp = dragoneye_range_sigma_m(range_true);
        let mut sum_r = 0.0;
        let mut sum_r2 = 0.0;
        let mut sum_az = 0.0;
        let mut sum_az2 = 0.0;
        let mut sum_el = 0.0;
        let mut sum_el2 = 0.0;

        for k in 0..n {
            let tick = (k as u64) * DRAGONEYE_CADENCE_TICKS;
            let pkt = suite.sample(&state, &kin, &[0.0; 3], &sun_dir, tick);
            assert_eq!(pkt.lidar.status, SensorStatus::Nominal);
            let er = pkt.lidar.range_m - range_true;
            let eaz = pkt.lidar.azimuth_rad;
            let eel = pkt.lidar.elevation_rad;
            sum_r += er;
            sum_r2 += er * er;
            sum_az += eaz;
            sum_az2 += eaz * eaz;
            sum_el += eel;
            sum_el2 += eel * eel;
        }
        let nf = n as f64;
        let mean_r = sum_r / nf;
        let std_r = libm::sqrt(sum_r2 / nf - mean_r * mean_r);
        let mean_az = sum_az / nf;
        let std_az = libm::sqrt(sum_az2 / nf - mean_az * mean_az);
        let mean_el = sum_el / nf;
        let std_el = libm::sqrt(sum_el2 / nf - mean_el * mean_el);

        assert!(mean_r.abs() < 4.0 * sigma_r_exp / libm::sqrt(nf));
        assert!(((std_r - sigma_r_exp) / sigma_r_exp).abs() < 0.05);
        assert!(((std_az - DRAGONEYE_SIGMA_AZ_RAD) / DRAGONEYE_SIGMA_AZ_RAD).abs() < 0.05);
        assert!(((std_el - DRAGONEYE_SIGMA_EL_RAD) / DRAGONEYE_SIGMA_EL_RAD).abs() < 0.05);
    }

    // Verify bounded whole-pixel quantization (0.38 deg/px) + IRSIS 3-sigma RSS bounds:
    let cfg_q = SensorSuiteConfig::flight_realistic(102);
    let mut suite_q = RelNavSensorSuite::new(cfg_q);
    let pkt_q = suite_q.sample(&state, &kin25, &[0.0; 3], &sun_dir, 0);
    let az_px = pkt_q.lidar.azimuth_rad / DRAGONEYE_IFOV_RAD;
    assert!((az_px - libm::round(az_px)).abs() < 1e-12);
    assert!(az_px.abs() <= 64.0);

    let (sig_pos_10m, _) = optical_pdt_sigmas(10.0);
    let (_, sig_att_80m) = optical_pdt_sigmas(80.0);
    assert!(3.0 * libm::sqrt(3.0) * sig_pos_10m <= 0.02, "3-sigma RSS pose must be <= 2 cm at 10 m");
    assert!(
        3.0 * libm::sqrt(3.0) * sig_att_80m <= 0.50 * DEG,
        "3-sigma RSS attitude must be <= 0.5 deg at 80 m"
    );

    let kin_far = make_kin(1_050.0, 0.0, 0.0);
    assert_eq!(
        suite_q.sample(&state, &kin_far, &[0.0; 3], &sun_dir, 40).lidar.status,
        SensorStatus::OutOfBounds
    );
    let kin_oob = make_kin(20.0, 12.0, 0.0);
    assert_eq!(
        suite_q.sample(&state, &kin_oob, &[0.0; 3], &sun_dir, 80).lidar.status,
        SensorStatus::OutOfBounds
    );
}

#[test]
fn vv_p3_eclipse_and_sun_glint_blinding_exact_boundaries() {
    let cfg = SensorSuiteConfig::flight_realistic(202);
    let mut suite = RelNavSensorSuite::new(cfg);

    let r_orb = R_EARTH_WGS84_M + 415_000.0;
    let sun_dir = [1.0, 0.0, 0.0];
    let kin_80m = make_kin(80.0, 0.0, 0.0);
    let kin_15m = make_kin(15.0, 0.0, 0.0);

    let mut saw_sunlit = false;
    let mut saw_penumbra = false;
    let mut saw_umbra_blinded = false;
    let mut saw_umbra_floodlight = false;

    for step in 0..61_u64 {
        let y = R_EARTH_WGS84_M + 30_000.0 - (step as f64) * 1_000.0;
        let x = -libm::sqrt(r_orb * r_orb - y * y);
        let state = Relative6DofState {
            tick: step * DRAGONEYE_CADENCE_TICKS,
            target_position: [x, y, 0.0],
            target_velocity: [0.0, -7_660.0, 0.0],
            rel_position: [0.0; 3],
            rel_velocity: [0.0; 3],
            attitude: [libm::sqrt(0.5), 0.0, 0.0, libm::sqrt(0.5)],
            angular_velocity: [0.0; 3],
        };
        let tick = step * DRAGONEYE_CADENCE_TICKS;
        let pkt_far = suite.sample(&state, &kin_80m, &[0.0; 3], &sun_dir, tick);
        let pkt_near = suite.sample(&state, &kin_15m, &[0.0; 3], &sun_dir, tick);

        assert_eq!(pkt_far.lidar.status, SensorStatus::Nominal);

        match pkt_far.eclipse.regime {
            EclipseRegime::Sunlit => {
                saw_sunlit = true;
                assert_eq!(pkt_far.optical_pdt.status, SensorStatus::Nominal);
                assert!(!pkt_far.optical_pdt.floodlight_active);
            }
            EclipseRegime::Penumbra => {
                saw_penumbra = true;
                assert_eq!(pkt_far.optical_pdt.status, SensorStatus::Degraded);
                assert!(!pkt_far.optical_pdt.floodlight_active);
            }
            EclipseRegime::Umbra => {
                saw_umbra_blinded = true;
                assert_eq!(pkt_far.optical_pdt.status, SensorStatus::EclipseBlinded);
                saw_umbra_floodlight = true;
                assert_eq!(pkt_near.optical_pdt.status, SensorStatus::Degraded);
                assert!(pkt_near.optical_pdt.floodlight_active);
            }
        }
    }
    assert!(saw_sunlit && saw_penumbra && saw_umbra_blinded && saw_umbra_floodlight);

    // Exact Sun-in-FOV blinding boundary sweep in Sunlit vs Umbra:
    let sunlit_state = make_sunlit_state();
    let umbra_state = Relative6DofState {
        target_position: [-(R_EARTH_WGS84_M + 415_000.0), 0.0, 0.0],
        ..sunlit_state
    };
    let kin = make_kin(40.0, 0.0, 0.0);

    let cases = [
        (25.01, SensorStatus::Nominal, SensorStatus::Nominal),
        (20.01, SensorStatus::Nominal, SensorStatus::Degraded),
        (19.99, SensorStatus::SunBlinded, SensorStatus::Degraded),
        (10.01, SensorStatus::SunBlinded, SensorStatus::Degraded),
        (9.99, SensorStatus::SunBlinded, SensorStatus::SunBlinded),
    ];
    for (idx, &(deg, exp_opt, exp_lid)) in cases.iter().enumerate() {
        let ang = deg * DEG;
        let sun = [libm::cos(ang), libm::sin(ang), 0.0];
        let tick = (idx as u64) * DRAGONEYE_CADENCE_TICKS;
        let pkt = suite.sample(&sunlit_state, &kin, &[0.0; 3], &sun, tick);
        assert_eq!(pkt.optical_pdt.status, exp_opt);
        assert_eq!(pkt.lidar.status, exp_lid);
    }

    let pkt_umbra_0deg = suite.sample(&umbra_state, &kin_15m, &[0.0; 3], &[1.0, 0.0, 0.0], 0);
    assert_eq!(pkt_umbra_0deg.eclipse.regime, EclipseRegime::Umbra);
    assert_eq!(pkt_umbra_0deg.lidar.status, SensorStatus::Nominal);
    assert_eq!(pkt_umbra_0deg.optical_pdt.status, SensorStatus::Degraded);
    assert!(pkt_umbra_0deg.optical_pdt.floodlight_active);

    // Verify scripted_sensors_run parity fixture ACTUALLY traverses Sunlit -> Penumbra -> Umbra
    // and emits Nominal, Degraded, and EclipseBlinded optical samples + Umbra LIDAR nominal:
    let sum_far = run_sensors_eclipse_fixture(1, 3_000);
    assert!(sum_far.umbra_ticks > 500, "fixture must sample Umbra, got {}", sum_far.umbra_ticks);
    assert!(sum_far.penumbra_ticks > 500, "fixture must sample Penumbra, got {}", sum_far.penumbra_ticks);
    assert!(sum_far.sunlit_ticks > 400, "fixture must sample Sunlit, got {}", sum_far.sunlit_ticks);
    assert!(sum_far.optical_nominal_count > 0);
    assert!(sum_far.optical_degraded_count > 0);
    assert!(sum_far.optical_eclipse_blinded_count > 0);
    assert!(sum_far.lidar_nominal_in_umbra_count > 0);
    assert!(sum_far.star_tracker_nominal_count > 0);

    // Seed 999 (20 m inside 30 m floodlight range) stays Degraded in umbra (0 EclipseBlinded):
    let sum_near = run_sensors_eclipse_fixture(999, 3_000);
    assert!(sum_near.umbra_ticks > 500);
    assert_eq!(sum_near.optical_eclipse_blinded_count, 0);
    assert!(sum_near.optical_degraded_count > 0);
}

#[test]
fn vv_p3_star_tracker_keepouts_and_imu_statistics() {
    // 1. Verify default zenith +z_B star tracker is Nominal on an actual As-Flown ISS approach!
    let sc = generate_as_flown_scenario(1, 40.0);
    let st_iss = initial_state_from_scenario(&sc);
    let a_t0 = total_gravity_accel(&st_iss.target_position, &sc.env_model.gravity);
    let kin_iss = compute_dock2_kinematics(&st_iss, 0.0, &sc.iss_tea, &sc.mass_state.com_body_m(), &a_t0);
    let mut suite_iss = RelNavSensorSuite::new(SensorSuiteConfig::flight_realistic(1));
    let pkt_iss = suite_iss.sample(&st_iss, &kin_iss, &[0.0; 3], &sc.env_model.sun_dir_eci, 0);
    assert_eq!(
        pkt_iss.star_tracker.status,
        SensorStatus::Nominal,
        "default +z_B zenith star tracker must be Nominal on nominal ISS approach (earth_ang={:.2} deg, rho={:.2} deg)",
        pkt_iss.star_tracker.earth_angle_rad / DEG,
        pkt_iss.star_tracker.earth_apparent_radius_rad / DEG
    );
    assert!(pkt_iss.star_tracker.earth_angle_rad > 160.0 * DEG);

    // 2. Verify exact apparent Earth-limb keep-out boundary: rho_Earth(415 km) ~ 69.87 deg + 25 deg margin
    let state = make_sunlit_state(); // r = [+R, 0, 0] -> Earth nadir = [-1, 0, 0]
    let r_chaser = [
        state.target_position[0] + state.rel_position[0],
        state.target_position[1] + state.rel_position[1],
        state.target_position[2] + state.rel_position[2],
    ];
    let rho = earth_apparent_radius_rad(&r_chaser);
    let keepout = rho + STAR_TRACKER_EARTH_LIMB_MARGIN_RAD;
    assert!((rho / DEG - 69.87).abs() < 0.15);

    let kin = make_kin(30.0, 0.0, 0.0);
    let sun_ok = [0.0, 1.0, 0.0];

    // Sightline at 45 deg from nadir (straight through Earth!) -> EarthBlinded
    let mut cfg = SensorSuiteConfig::flight_realistic(303);
    cfg.eclipse_model = EclipseModel::Conical;
    cfg.star_tracker_boresight_body = [-libm::cos(45.0 * DEG), 0.0, libm::sin(45.0 * DEG)];
    let mut suite_45 = RelNavSensorSuite::new(cfg);
    assert_eq!(
        suite_45.sample(&state, &kin, &[0.0; 3], &sun_ok, 0).star_tracker.status,
        SensorStatus::EarthBlinded
    );

    // Sightline 0.5 deg inside (rho + margin) -> EarthBlinded; 0.5 deg outside -> Nominal
    let ang_in = keepout - 0.5 * DEG;
    cfg.star_tracker_boresight_body = [-libm::cos(ang_in), 0.0, libm::sin(ang_in)];
    let mut suite_in = RelNavSensorSuite::new(cfg);
    assert_eq!(
        suite_in.sample(&state, &kin, &[0.0; 3], &sun_ok, 0).star_tracker.status,
        SensorStatus::EarthBlinded
    );

    let ang_out = keepout + 0.5 * DEG;
    cfg.star_tracker_boresight_body = [-libm::cos(ang_out), 0.0, libm::sin(ang_out)];
    let mut suite_out = RelNavSensorSuite::new(cfg);
    assert_eq!(
        suite_out.sample(&state, &kin, &[0.0; 3], &sun_ok, 0).star_tracker.status,
        SensorStatus::Nominal
    );

    // Sun keep-out (< 35 deg) with boresight pointing zenith (+x_B = +r_hat) -> SunBlinded
    cfg.star_tracker_boresight_body = [1.0, 0.0, 0.0];
    let mut suite_sun = RelNavSensorSuite::new(cfg);
    let sun_close = [libm::cos(20.0 * DEG), libm::sin(20.0 * DEG), 0.0];
    assert_eq!(
        suite_sun.sample(&state, &kin, &[0.0; 3], &sun_close, 0).star_tracker.status,
        SensorStatus::SunBlinded
    );

    // Nominal anisotropic star tracker noise (cross 10 arcsec vs roll 60 arcsec about +x_B zenith):
    let mut suite_nom = RelNavSensorSuite::new(cfg);
    let n_st = 2_000_usize;
    let mut sx2 = 0.0;
    let mut sy2 = 0.0;
    let mut sz2 = 0.0;
    for k in 0..n_st {
        let tick = (k as u64) * STAR_TRACKER_CADENCE_TICKS;
        let pkt = suite_nom.sample(&state, &kin, &[0.0; 3], &sun_ok, tick);
        assert_eq!(pkt.star_tracker.status, SensorStatus::Nominal);
        let dq = quat_normalize(&quat_mul(
            &quat_conj(&state.attitude),
            &pkt.star_tracker.q_body_to_eci_meas,
        ));
        let sgn = if dq[0] < 0.0 { -1.0 } else { 1.0 };
        let ex = 2.0 * sgn * dq[1];
        let ey = 2.0 * sgn * dq[2];
        let ez = 2.0 * sgn * dq[3];
        sx2 += ex * ex;
        sy2 += ey * ey;
        sz2 += ez * ez;
    }
    let nf = n_st as f64;
    let std_x = libm::sqrt(sx2 / nf); // boresight = +x_B -> roll noise (60 arcsec)
    let std_y = libm::sqrt(sy2 / nf); // cross-boresight (10 arcsec)
    let std_z = libm::sqrt(sz2 / nf); // cross-boresight (10 arcsec)
    assert!(((std_x - STAR_TRACKER_SIGMA_ROLL_RAD) / STAR_TRACKER_SIGMA_ROLL_RAD).abs() < 0.07);
    assert!(((std_y - STAR_TRACKER_SIGMA_CROSS_RAD) / STAR_TRACKER_SIGMA_CROSS_RAD).abs() < 0.07);
    assert!(((std_z - STAR_TRACKER_SIGMA_CROSS_RAD) / STAR_TRACKER_SIGMA_CROSS_RAD).abs() < 0.07);

    // 200 Hz IMU ARW & VRW empirical std check + idempotent same-tick bias guard:
    let mut cfg_imu = SensorSuiteConfig::flight_realistic(404);
    cfg_imu.faults.imu_gyro_bias_injection_rad_s = [0.002, -0.001, 0.003];
    let mut suite_imu = RelNavSensorSuite::new(cfg_imu);
    let p_a = suite_imu.sample(&state, &kin, &[0.0; 3], &sun_ok, 0);
    let p_b = suite_imu.sample(&state, &kin, &[0.0; 3], &sun_ok, 0);
    assert_eq!(p_a.imu.gyro_bias_rad_s, p_b.imu.gyro_bias_rad_s, "same-tick read must not double-step IMU bias");

    let true_sf = [0.15, -0.05, 0.02];
    let n_imu = 4_000_usize;
    let mut w_err2 = 0.0;
    let mut a_err2 = 0.0;
    for tick in 1..=(n_imu as u64) {
        let pkt = suite_imu.sample(&state, &kin, &true_sf, &sun_ok, tick);
        let ew = pkt.imu.omega_body_meas[0]
            - state.angular_velocity[0]
            - pkt.imu.gyro_bias_rad_s[0]
            - cfg_imu.faults.imu_gyro_bias_injection_rad_s[0];
        let ea = pkt.imu.specific_force_body_meas[0] - true_sf[0] - suite_imu.accel_bias_m_s2[0];
        w_err2 += ew * ew;
        a_err2 += ea * ea;
    }
    let std_w_exp = IMU_GYRO_ARW_RAD_SQRT_S / libm::sqrt(DT);
    let std_a_exp = IMU_ACCEL_VRW_M_S32 / libm::sqrt(DT);
    let std_w_got = libm::sqrt(w_err2 / (n_imu as f64));
    let std_a_got = libm::sqrt(a_err2 / (n_imu as f64));
    assert!(((std_w_got - std_w_exp) / std_w_exp).abs() < 0.05);
    assert!(((std_a_got - std_a_exp) / std_a_exp).abs() < 0.05);
}

#[test]
fn vv_p3_fault_injection_hash_coverage_and_repeatability() {
    let mut cfg = SensorSuiteConfig::flight_realistic(505);
    cfg.enable_lidar_quantization = false;
    cfg.faults = SensorFaultConfig {
        lidar_failed: false,
        lidar_dropout_window_s: Some((1.0, 3.0)),
        lidar_random_dropout_prob: 0.0,
        force_lidar_saturation_spike: true,
        optical_failed: true,
        optical_random_dropout_prob: 0.0,
        star_tracker_failed: true,
        imu_gyro_bias_injection_rad_s: [0.0; 3],
    };
    let mut suite = RelNavSensorSuite::new(cfg);
    let state = make_sunlit_state();
    let kin = make_kin(30.0, 0.0, 0.0);
    let sun = [0.0, 1.0, 0.0];

    let p0 = suite.sample(&state, &kin, &[0.0; 3], &sun, 0);
    assert_eq!(p0.lidar.status, SensorStatus::Nominal);
    assert!(p0.lidar.saturation_spike_active);
    assert_eq!(p0.optical_pdt.status, SensorStatus::Failed);
    assert_eq!(p0.star_tracker.status, SensorStatus::Failed);
    assert_eq!(suite.sample(&state, &kin, &[0.0; 3], &sun, 200).lidar.status, SensorStatus::DroppedOut);
    assert_eq!(suite.sample(&state, &kin, &[0.0; 3], &sun, 600).lidar.status, SensorStatus::Nominal);

    // Exact endpoint test: p = 1.0 ALWAYS drops out (including audit seed 0xdf9bffa4fb108f90 tick 0)
    let mut cfg_p1 = SensorSuiteConfig::flight_realistic(0xdf9b_ffa4_fb10_8f90);
    cfg_p1.faults.lidar_random_dropout_prob = 1.0;
    let mut suite_p1 = RelNavSensorSuite::new(cfg_p1);
    for k in 0..100_u64 {
        assert_eq!(
            suite_p1.sample(&state, &kin, &[0.0; 3], &sun, k * DRAGONEYE_CADENCE_TICKS).lidar.status,
            SensorStatus::DroppedOut
        );
    }

    // Verify mean of saturation-spiked LIDAR matches +0.34 m bias:
    let mut cfg_sp = SensorSuiteConfig::flight_realistic(606);
    cfg_sp.enable_lidar_quantization = false;
    cfg_sp.faults.force_lidar_saturation_spike = true;
    let mut suite_sp = RelNavSensorSuite::new(cfg_sp);
    let mut sum_err = 0.0;
    for k in 0..2_000_u64 {
        let p = suite_sp.sample(&state, &kin, &[0.0; 3], &sun, k * DRAGONEYE_CADENCE_TICKS);
        sum_err += p.lidar.range_m - 30.0;
    }
    assert!((sum_err / 2_000.0 - DRAGONEYE_SATURATION_SPIKE_M).abs() < 0.02);

    // Verify random dropout rate p = 0.15 over 2,000 samples:
    let mut cfg_rd = SensorSuiteConfig::flight_realistic(707);
    cfg_rd.faults.lidar_random_dropout_prob = 0.15;
    let mut suite_rd = RelNavSensorSuite::new(cfg_rd);
    let mut drops = 0_usize;
    for k in 0..2_000_u64 {
        if suite_rd.sample(&state, &kin, &[0.0; 3], &sun, k * DRAGONEYE_CADENCE_TICKS).lidar.status
            == SensorStatus::DroppedOut
        {
            drops += 1;
        }
    }
    assert!(((drops as f64) / 2_000.0 - 0.15).abs() < 0.03);

    // Whole-state hash coverage check: mutating each formerly omitted field MUST alter hash_sensor_packet
    let mut suite_h = RelNavSensorSuite::new(SensorSuiteConfig::flight_realistic(1));
    let base_pkt = suite_h.sample(&state, &kin, &[0.0; 3], &sun, 0);
    let base_h = hash_sensor_packet(FNV_OFFSET, &base_pkt);

    let mut m1 = base_pkt;
    m1.lidar.sigma_az_rad += 1e-6;
    assert_ne!(hash_sensor_packet(FNV_OFFSET, &m1), base_h);

    let mut m2 = base_pkt;
    m2.lidar.sigma_el_rad += 1e-6;
    assert_ne!(hash_sensor_packet(FNV_OFFSET, &m2), base_h);

    let mut m3 = base_pkt;
    m3.optical_pdt.sigma_att_rad += 1e-6;
    assert_ne!(hash_sensor_packet(FNV_OFFSET, &m3), base_h);

    let mut m4 = base_pkt;
    m4.star_tracker.earth_apparent_radius_rad += 1e-6;
    assert_ne!(hash_sensor_packet(FNV_OFFSET, &m4), base_h);

    // Optical cadence & deterministic repeatability:
    let mut suite_opt = RelNavSensorSuite::new(SensorSuiteConfig::flight_realistic(1));
    assert_ne!(suite_opt.sample(&state, &kin, &[0.0; 3], &sun, 0).optical_pdt.status, SensorStatus::NotUpdated);
    assert_ne!(
        suite_opt.sample(&state, &kin, &[0.0; 3], &sun, OPTICAL_PDT_CADENCE_TICKS).optical_pdt.status,
        SensorStatus::NotUpdated
    );
    assert_eq!(suite_opt.sample(&state, &kin, &[0.0; 3], &sun, 10).optical_pdt.status, SensorStatus::NotUpdated);

    let h1 = scripted_sensors_run(42, 400);
    assert_eq!(h1, scripted_sensors_run(42, 400));
    assert_ne!(h1, scripted_sensors_run(43, 400));
}
