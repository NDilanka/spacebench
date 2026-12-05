//! SpaceBench v2 Phase 5b — End-to-End Closed-Loop GNC + Free Drift + Soft-Capture -> Hard-Mate V&V Suite.
//!
//! Exercises the complete SpaceBench v2 flight stack (`env` + `draco` + `valve` + `depletion`
//! + `plume` + `sensors` + `esekf` + `soft_capture`) with strict truth isolation:
//! 1. **Full `250 m` Approach-to-Hard-Mate Hero Flight:** Full 250 m transit through orbital
//!    perturbations, sensor fusion, Free Drift handoff (verified all 16 valves == 0.0), hexapod
//!    attenuation, retraction, and `97,150 N` 12-hook bulkhead seal.
//! 2. **Nominal Dispersed Monte Carlo (`20` flights):** Full end-to-end approach -> Free Drift ->
//!    hexapod Soft-Capture -> Hard-Mate under Madonna Table 11 + initial pose/rate + solar dispersions.
//! 3. **Single-Jet Failed-Off Monte Carlo (`10` flights):** Injects hard failed-off Draco jets
//!    mid-approach (`t = 15 s`, spanning different forward/aft jets) and verifies fault-tolerant
//!    reallocation + ES-EKF still achieves IDSS-compliant Soft-Capture & Hard-Mate.
//! 4. **Sensor-Fault Monte Carlo (`10` flights):** Injects transient LIDAR blackouts, optical
//!    failures, and saturation spikes mid-approach and verifies ES-EKF recovery achieves safe Hard-Mate.
//! 5. **Orbital Eclipse Transit Closed-Loop Hard-Mate:** Crosses Earth umbra mid-approach (blinding
//!    Optical PDT beyond floodlight range) and verifies LIDAR + IMU + ST carry safely to Hard-Mate.
//! 6. **Simultaneous Close-Range Sensor Blackout Safe Abort:** Injects simultaneous LIDAR + Optical
//!    blackout inside close range and verifies abort latches BEFORE Free Drift, actively retreating
//!    away from ISS with zero contact.
//! 7. **Powered Contact Rejection Guard:** Verifies that if contact occurs while valves are still open
//!    (e.g. disabled Free Drift), passive soft-capture hard-mate is strictly rejected.

use spacebench_dock2::closed_loop::{
    ClosedLoopConfig, ClosedLoopMissionPhase, run_closed_loop_mission,
};
use spacebench_dock2::soft_capture::{
    CapturePhase, IDSS_NUM_HARD_HOOKS, IDSS_SEAL_CLOSURE_LOAD_N,
};
use spacebench_env::math::vec_normalize;

#[test]
fn vv_p5_full_250m_approach_to_hard_mate_hero_flight() {
    let mut cfg = ClosedLoopConfig::nominal(2026, 250.0);
    // Give comfortable budget for 250 m braking trajectory (~175,000 ticks = 875 s):
    cfg.max_approach_ticks = 220_000;
    let out = run_closed_loop_mission(&cfg);

    println!(
        "VV_P5_HERO_250M: phase={:?} cap={:?} app_s={:.1} cap_s={:.1} v_c={:.4}m/s lat={:.4}m py={:.3}deg est_err={:.4}m max_vf={:.1e} peak_comp={:.1}N prop={:.2}kg hooks={} seal={:.0}N",
        out.mission_phase,
        out.final_capture_phase,
        (out.approach_ticks as f64) * 0.005,
        (out.capture_ticks as f64) * 0.005,
        out.contact_closing_m_s,
        out.contact_lat_offset_m,
        out.contact_py_deg,
        out.contact_pos_est_err_m,
        out.max_valve_fraction_at_contact,
        out.peak_hexapod_loads.compression_n,
        out.propellant_burned_kg,
        out.hard_hooks_engaged,
        out.seal_closure_load_n,
    );

    assert!(out.contacted, "250 m hero flight must reach IDA-2 contact");
    assert!(out.free_drift_entered, "must enter Free Drift prior to ring contact");
    assert!(
        out.all_valves_closed_at_contact && out.max_valve_fraction_at_contact == 0.0,
        "every Draco valve must be exact 0.0 at contact, got {}",
        out.max_valve_fraction_at_contact
    );
    assert!(!out.abort_triggered);
    assert!(out.corridor_ok, "must remain inside strict ±10 deg IRSIS approach cone");
    assert!(out.idss_precontact_passed, "contact must satisfy all IDSS Rev F Table 3.3.1.1-2 limits");
    assert!(out.hard_captured, "must complete compliant soft-capture & 12-hook hard mate");
    assert_eq!(out.mission_phase, ClosedLoopMissionPhase::HardMated);
    assert_eq!(out.final_capture_phase, CapturePhase::HardCaptured);
    assert!(out.hexapod_idss_loads_ok);
    assert_eq!(out.hard_hooks_engaged, IDSS_NUM_HARD_HOOKS);
    assert_eq!(out.seal_closure_load_n, IDSS_SEAL_CLOSURE_LOAD_N);
    assert!(out.lidar_updates > 1000);
    assert!(out.optical_updates > 1000);
    assert!(out.star_tracker_updates > 1000);
}

#[test]
fn vv_p5_nominal_closed_loop_monte_carlo_20_flights() {
    const N: usize = 20;
    let mut hard_mated = 0_usize;
    let mut idss_ok = 0_usize;
    let mut corridor_ok = 0_usize;
    let mut free_drift_ok = 0_usize;
    let mut valves_zero_ok = 0_usize;
    let mut max_comp_n = 0.0_f64;
    let mut max_shear_n = 0.0_f64;
    let mut max_est_err_m = 0.0_f64;
    let mut sum_prop_kg = 0.0_f64;

    for i in 0..N {
        let seed = 100 + (i as u64) * 19;
        let cfg = ClosedLoopConfig::nominal(seed, 18.0);
        let out = run_closed_loop_mission(&cfg);
        assert!(
            out.hard_captured,
            "nominal seed {seed} failed hard capture: phase={:?} cap={:?} v_c={:.4} lat={:.4} py={:.3} max_vf={:.2e} loads_ok={}",
            out.mission_phase,
            out.final_capture_phase,
            out.contact_closing_m_s,
            out.contact_lat_offset_m,
            out.contact_py_deg,
            out.max_valve_fraction_at_contact,
            out.hexapod_idss_loads_ok
        );
        assert!(out.idss_precontact_passed, "nominal seed {seed} failed IDSS pre-contact");
        assert!(out.corridor_ok, "nominal seed {seed} breached ±10 deg corridor");
        assert!(out.free_drift_entered, "nominal seed {seed} did not enter Free Drift");
        assert!(
            out.all_valves_closed_at_contact && out.max_valve_fraction_at_contact == 0.0,
            "nominal seed {seed} contacted with non-zero valve fraction {}",
            out.max_valve_fraction_at_contact
        );
        assert!(!out.abort_triggered);
        assert!(out.hexapod_idss_loads_ok, "nominal seed {seed} exceeded hexapod IDSS loads");
        assert_eq!(out.hard_hooks_engaged, IDSS_NUM_HARD_HOOKS);
        assert_eq!(out.seal_closure_load_n, IDSS_SEAL_CLOSURE_LOAD_N);

        hard_mated += 1;
        idss_ok += 1;
        corridor_ok += 1;
        free_drift_ok += 1;
        valves_zero_ok += 1;
        if out.peak_hexapod_loads.compression_n > max_comp_n {
            max_comp_n = out.peak_hexapod_loads.compression_n;
        }
        if out.peak_hexapod_loads.shear_n > max_shear_n {
            max_shear_n = out.peak_hexapod_loads.shear_n;
        }
        if out.contact_pos_est_err_m > max_est_err_m {
            max_est_err_m = out.contact_pos_est_err_m;
        }
        sum_prop_kg += out.propellant_burned_kg;
    }

    println!(
        "VV_P5_MC_NOMINAL_20: hard_mated={hard_mated}/{N} idss_ok={idss_ok}/{N} corridor={corridor_ok}/{N} free_drift={free_drift_ok}/{N} valves_zero={valves_zero_ok}/{N} max_comp={max_comp_n:.1}N max_shear={max_shear_n:.1}N max_contact_est_err={max_est_err_m:.4}m mean_prop={:.2}kg",
        sum_prop_kg / (N as f64)
    );
    assert_eq!(hard_mated, N);
}

#[test]
fn vv_p5_single_jet_failed_off_monte_carlo_10_flights() {
    // Inject hard failed-off Draco jets mid-approach (t = 15 s) across 10 distinct jets & seeds:
    const N: usize = 10;
    let jets: [usize; N] = [0, 1, 2, 3, 4, 6, 8, 10, 12, 14];
    let mut hard_mated = 0_usize;
    let mut max_comp_n = 0.0_f64;
    let mut max_lat_m = 0.0_f64;

    for (i, &jet) in jets.iter().enumerate() {
        let seed = 500 + (i as u64) * 23;
        let mut cfg = ClosedLoopConfig::nominal(seed, 18.0);
        cfg.midflight_failed_jet = Some(jet);
        cfg.midflight_fail_time_s = 15.0;
        cfg.fault_detect_delay_s = 0.25;

        let out = run_closed_loop_mission(&cfg);
        assert!(
            out.hard_captured,
            "failed-jet seed {seed} (jet {jet}) failed hard capture: phase={:?} cap={:?} v_c={:.4} lat={:.4} max_vf={:.2e}",
            out.mission_phase,
            out.final_capture_phase,
            out.contact_closing_m_s,
            out.contact_lat_offset_m,
            out.max_valve_fraction_at_contact
        );
        assert!(out.idss_precontact_passed);
        assert!(out.corridor_ok);
        assert!(out.free_drift_entered);
        assert!(out.all_valves_closed_at_contact);
        assert!(!out.abort_triggered);
        assert!(out.hexapod_idss_loads_ok);
        assert_eq!(out.seal_closure_load_n, IDSS_SEAL_CLOSURE_LOAD_N);

        hard_mated += 1;
        if out.peak_hexapod_loads.compression_n > max_comp_n {
            max_comp_n = out.peak_hexapod_loads.compression_n;
        }
        if out.contact_lat_offset_m > max_lat_m {
            max_lat_m = out.contact_lat_offset_m;
        }
    }

    println!(
        "VV_P5_MC_FAILED_JET_10: hard_mated={hard_mated}/{N} max_comp={max_comp_n:.1}N max_lat={max_lat_m:.4}m"
    );
    assert_eq!(hard_mated, N);
}

#[test]
fn vv_p5_sensor_fault_monte_carlo_10_flights() {
    // 10 dispersed flights injecting real-world sensor faults mid-approach:
    //  - 4 flights: 20 s DragonEye LIDAR blackout window mid-approach (Optical PDT + IMU + ST carry)
    //  - 3 flights: Hard Optical PDT failure (LIDAR + IMU + ST carry all the way to contact!)
    //  - 3 flights: Forced +0.34 m LIDAR saturation spike + 15% random optical dropout (Mahalanobis gating protects ES-EKF!)
    const N: usize = 10;
    let mut hard_mated = 0_usize;
    let mut max_est_err_m = 0.0_f64;
    let mut max_comp_n = 0.0_f64;

    for i in 0..N {
        let seed = 900 + (i as u64) * 31;
        let mut cfg = ClosedLoopConfig::nominal(seed, 18.0);
        match i {
            0..=3 => {
                cfg.sensor_config.faults.lidar_dropout_window_s = Some((15.0, 35.0));
            }
            4..=6 => {
                cfg.sensor_config.faults.optical_failed = true;
            }
            _ => {
                cfg.sensor_config.faults.force_lidar_saturation_spike = true;
                cfg.sensor_config.faults.optical_random_dropout_prob = 0.15;
            }
        }

        let out = run_closed_loop_mission(&cfg);
        assert!(
            out.hard_captured,
            "sensor-fault case {i} (seed {seed}) failed hard capture: phase={:?} cap={:?} v_c={:.4} lat={:.4} est_err={:.4}",
            out.mission_phase,
            out.final_capture_phase,
            out.contact_closing_m_s,
            out.contact_lat_offset_m,
            out.contact_pos_est_err_m
        );
        assert!(out.idss_precontact_passed);
        assert!(out.corridor_ok);
        assert!(out.free_drift_entered);
        assert!(out.all_valves_closed_at_contact);
        assert!(!out.abort_triggered);
        assert!(out.hexapod_idss_loads_ok);
        assert_eq!(out.seal_closure_load_n, IDSS_SEAL_CLOSURE_LOAD_N);

        hard_mated += 1;
        if out.contact_pos_est_err_m > max_est_err_m {
            max_est_err_m = out.contact_pos_est_err_m;
        }
        if out.peak_hexapod_loads.compression_n > max_comp_n {
            max_comp_n = out.peak_hexapod_loads.compression_n;
        }
    }

    println!(
        "VV_P5_MC_SENSOR_FAULT_10: hard_mated={hard_mated}/{N} max_contact_est_err={max_est_err_m:.4}m max_comp={max_comp_n:.1}N"
    );
    assert_eq!(hard_mated, N);
}

#[test]
fn vv_p5_orbital_eclipse_transit_closed_loop_hard_mate() {
    // Orient Sun near the Earth's shadow terminator along the ISS OEM velocity plane so the
    // closed-loop approach STARTS in full Sunlight and TRANSITIONS through Penumbra into Umbra
    // mid-approach (proving both sunlit_ticks > 500 and eclipse_ticks > 500 during active flight),
    // while completing verified Free Drift (all valves 0.0) -> 12-hook Hard-Mate!
    use spacebench_dock2::scenario2::{ISS_OEM_REF_POS_M, ISS_OEM_REF_VEL_M_S};
    let e_r = vec_normalize(&ISS_OEM_REF_POS_M);
    let e_t = vec_normalize(&ISS_OEM_REF_VEL_M_S);
    // Umbra half-angle at 415 km is ~69.8 deg; placing Sun at 71.2 deg from -e_r toward -e_t
    // starts Sunlit and crosses Penumbra -> Umbra ~25 s into the approach!
    let ang = 71.2 * (core::f64::consts::PI / 180.0);
    let sun_dir = vec_normalize(&[
        -libm::cos(ang) * e_r[0] - libm::sin(ang) * e_t[0],
        -libm::cos(ang) * e_r[1] - libm::sin(ang) * e_t[1],
        -libm::cos(ang) * e_r[2] - libm::sin(ang) * e_t[2],
    ]);

    let mut cfg = ClosedLoopConfig::nominal(777, 45.0);
    cfg.scenario.env_model.sun_dir_eci = sun_dir;
    cfg.max_approach_ticks = 120_000;

    let out = run_closed_loop_mission(&cfg);
    println!(
        "VV_P5_ECLIPSE_TRANSIT: sunlit_ticks={} eclipse_ticks={} lidar={} opt={} st={} v_c={:.4}m/s lat={:.4}m est_err={:.4}m hard_cap={}",
        out.sunlit_ticks,
        out.eclipse_ticks,
        out.lidar_updates,
        out.optical_updates,
        out.star_tracker_updates,
        out.contact_closing_m_s,
        out.contact_lat_offset_m,
        out.contact_pos_est_err_m,
        out.hard_captured,
    );
    assert!(out.sunlit_ticks > 2_000, "flight must start Sunlit before crossing terminator");
    assert!(out.eclipse_ticks > 10_000, "flight must transition into Earth Penumbra/Umbra");
    assert!(out.hard_captured, "eclipse-transit approach must complete Hard-Mate");
    assert_eq!(out.mission_phase, ClosedLoopMissionPhase::HardMated);
    assert!(out.idss_precontact_passed);
    assert!(out.corridor_ok);
    assert!(out.free_drift_entered);
    assert!(out.all_valves_closed_at_contact);
    assert!(!out.abort_triggered);
    assert_eq!(out.seal_closure_load_n, IDSS_SEAL_CLOSURE_LOAD_N);
}

#[test]
fn vv_p5_simultaneous_sensor_blackout_safe_abort() {
    // Start at 8 m and fail BOTH DragonEye LIDAR (window [30 s, 120 s]) AND Optical PDT so
    // complete relative-navigation blackout occurs inside the close-range abort zone (< 4.5 m).
    // Verify the abort guard outranks Free Drift, actively brakes & retreats away from ISS,
    // and terminates cleanly with ZERO contact!
    let mut cfg = ClosedLoopConfig::nominal(303, 8.0);
    cfg.sensor_config.faults.lidar_dropout_window_s = Some((30.0, 120.0));
    cfg.sensor_config.faults.optical_failed = true;
    cfg.max_approach_ticks = 80_000;

    let out = run_closed_loop_mission(&cfg);
    println!(
        "VV_P5_SAFE_ABORT: phase={:?} abort={} contacted={} free_drift={} final_sep={:.2}m app_s={:.1}s",
        out.mission_phase,
        out.abort_triggered,
        out.contacted,
        out.free_drift_entered,
        out.final_axial_separation_m,
        (out.approach_ticks as f64) * 0.005,
    );
    assert!(out.abort_triggered, "simultaneous close-range blackout must trigger Safe Abort");
    assert_eq!(out.mission_phase, ClosedLoopMissionPhase::AbortedOrRetreated);
    assert!(!out.contacted, "Safe Abort must prevent contact with ISS");
    assert!(!out.free_drift_entered, "Safe Abort must outrank Free Drift entry");
    assert!(!out.hard_captured);
    assert!(
        out.final_axial_separation_m > 8.0,
        "chaser must actively retreat to safe standoff (> 8 m), got {:.2} m",
        out.final_axial_separation_m
    );
}

#[test]
fn vv_p5_powered_contact_out_of_envelope_and_explicit_prior_guards() {
    // 1. Residual open-valve rejection EVEN WHEN Free Drift was entered:
    //    Start 0.012 m from IDA-2 with free_drift_range_m = 0.008 m and lateral error so Draco
    //    valves fire on tick 0, enter Free Drift ~10 ticks later, and reach contact ~30 ticks
    //    later before the 37-tick valve rundown finishes -> free_drift_entered == true,
    //    max_valve_fraction_at_contact > 0.0, passive hard-capture MUST be rejected!
    let mut cfg_open = ClosedLoopConfig::nominal(42, 0.012);
    cfg_open.scenario.initial_lateral_offset_m = [0.05, 0.0];
    cfg_open.scenario.initial_rel_vel_d = [0.08, 0.01, 0.0];
    cfg_open.scenario.initial_rpy_rad = [0.0; 3];
    cfg_open.scenario.initial_omega_rel_body = [0.0; 3];
    cfg_open.free_drift_range_m = 0.008;
    cfg_open.onboard_initial_prior = Some(spacebench_dock2::closed_loop::OnboardInitialPrior {
        d_ring_d_init: [-0.012, 0.05, 0.0],
        u_ring_d_init: [0.08, 0.01, 0.0],
        q_body_to_d_init: [1.0, 0.0, 0.0, 0.0],
        omega_rel_init: [0.0; 3],
        b_g_init: [0.0; 3],
    });
    cfg_open.onboard_known_failed_mask = Some(0);
    cfg_open.max_approach_ticks = 2_000;

    let out_open = run_closed_loop_mission(&cfg_open);
    assert!(out_open.contacted, "must reach contact plane");
    assert!(out_open.free_drift_entered, "Free Drift was entered just before contact");
    assert!(
        out_open.max_valve_fraction_at_contact > 0.0 && !out_open.all_valves_closed_at_contact,
        "valves must still have non-zero tail-off fraction at contact, got {}",
        out_open.max_valve_fraction_at_contact
    );
    assert!(
        !out_open.hard_captured && out_open.mission_phase == ClosedLoopMissionPhase::AbortedOrRetreated,
        "residual non-zero valve fraction at contact must reject passive soft-capture"
    );

    // 2. Out-of-envelope arrival at Free Drift gate (0.13 m/s > 0.10 m/s IDSS max):
    //    Even with healthy navigation inside free_drift_range_m (0.35 m), the flight computer
    //    MUST refuse Free Drift and latch AbortRetreat!
    let mut cfg_fast = ClosedLoopConfig::nominal(42, 0.30);
    cfg_fast.scenario.initial_lateral_offset_m = [0.0, 0.0];
    cfg_fast.scenario.initial_rel_vel_d = [0.13, 0.0, 0.0];
    cfg_fast.scenario.initial_rpy_rad = [0.0; 3];
    cfg_fast.scenario.initial_omega_rel_body = [0.0; 3];
    cfg_fast.onboard_initial_prior = Some(spacebench_dock2::closed_loop::OnboardInitialPrior {
        d_ring_d_init: [-0.30, 0.0, 0.0],
        u_ring_d_init: [0.13, 0.0, 0.0],
        q_body_to_d_init: [1.0, 0.0, 0.0, 0.0],
        omega_rel_init: [0.0; 3],
        b_g_init: [0.0; 3],
    });
    cfg_fast.onboard_known_failed_mask = Some(0);
    cfg_fast.max_approach_ticks = 40_000;

    let out_fast = run_closed_loop_mission(&cfg_fast);
    assert!(out_fast.abort_triggered, "out-of-envelope 0.13 m/s arrival must trigger AbortRetreat");
    assert!(!out_fast.free_drift_entered, "out-of-envelope arrival must NOT enter Free Drift");
    assert!(!out_fast.contacted, "braking abort from 0.30 m @ 0.13 m/s must stop before contact");
    assert_eq!(out_fast.mission_phase, ClosedLoopMissionPhase::AbortedOrRetreated);

    // 3. Tilted ring (3 deg yaw) leading-petal first contact ~31 mm BEFORE center-plane crossing:
    //    Start at 0.032 m axial center range with 3 deg yaw so a leading petal protrudes ~+31.4 mm
    //    forward of ring center (hitting passive plane within ~10 ticks, well before ring center
    //    would reach 0.0!). Verify single resolved contact event fires immediately, stops approach,
    //    catches non-zero valve fraction when firing before Free Drift, and passes actual ring pose!
    let yaw_3deg = -3.0 * (core::f64::consts::PI / 180.0);
    let mut cfg_tilt = ClosedLoopConfig::nominal(42, 0.033);
    cfg_tilt.scenario.initial_lateral_offset_m = [0.0, 0.0];
    cfg_tilt.scenario.initial_rel_vel_d = [0.08, 0.0, 0.0];
    cfg_tilt.scenario.initial_rpy_rad = [0.0, 0.0, yaw_3deg];
    cfg_tilt.scenario.initial_omega_rel_body = [0.0; 3];
    // Disable Free Drift so thrusters fire on tick 0; cap ticks at 20 (only 0.10 s = 8 mm travel,
    // so ring center stays strictly at -0.026 m < 0, while leading petal crosses x >= 0!).
    cfg_tilt.free_drift_range_m = -1.0;
    cfg_tilt.onboard_initial_prior = Some(spacebench_dock2::closed_loop::OnboardInitialPrior {
        d_ring_d_init: [-0.033, 0.0, 0.0],
        u_ring_d_init: [0.08, 0.0, 0.0],
        q_body_to_d_init: spacebench_env::math::quat_from_axis_angle(&[0.0, 0.0, 1.0], yaw_3deg),
        omega_rel_init: [0.0; 3],
        b_g_init: [0.0; 3],
    });
    cfg_tilt.onboard_known_failed_mask = Some(0);
    cfg_tilt.max_approach_ticks = 20;

    let out_tilt = run_closed_loop_mission(&cfg_tilt);
    assert!(
        out_tilt.contacted,
        "3 deg yaw leading petal must resolve physical contact before ring center crosses x = 0"
    );
    assert!(
        out_tilt.approach_ticks < 20,
        "approach loop must break immediately at leading-petal contact, got {} ticks",
        out_tilt.approach_ticks
    );
    assert!(
        out_tilt.final_axial_separation_m > 0.02,
        "ring center must still be > 20 mm behind passive plane at leading-petal impact, got {:.4} m",
        out_tilt.final_axial_separation_m
    );
    assert!(
        out_tilt.max_valve_fraction_at_contact > 0.0 && !out_tilt.all_valves_closed_at_contact,
        "valve fraction must be sampled at leading-petal impact"
    );
    assert!(!out_tilt.hard_captured);
}
