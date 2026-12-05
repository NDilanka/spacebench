//! NASA-STD-7009B Verification & Validation Suite for `crates/dock2` (`CONTRACT_VERSION = 2`).
//!
//! Covers:
//! 1. Photo-calibrated 16-Draco layout full 6-DOF controllability & fault-tolerant dispatching
//! 2. First-order solenoid valve lag, MIB (`14.0 N s` @ `0.035 s`), and tail-off impulse exactness
//! 3. Propellant mass / CoM / inertia depletion vs Tsiolkovsky rocket equation (`< 1e-9`)
//! 4. Cosine-power far-field plume impingement inverse-square law and directional physics
//! 5. As-Flown Nominal ISS closed-loop Monte Carlo dispersion analysis (30 dispersed flights)

use spacebench_core::{DT, Wrench};
use spacebench_dock2::depletion::MassPropertyState;
use spacebench_dock2::draco::{
    NUM_DRACO, Wrench6, dispatch_wrench_6dof, dragon2_draco_layout, wrench_from_throttles,
};
use spacebench_dock2::plume::evaluate_plume_impingement;
use spacebench_dock2::scenario2::{
    APPROACH_ELLIPSOID_SEMI_AXES_M, APPROACH_SPHERE_RADIUS_M, KEEP_OUT_SPHERE_RADIUS_M,
    SOURCED_CORRIDOR_HALF_ANGLE_RAD, generate_as_flown_scenario, run_as_flown_approach,
};
use spacebench_dock2::valve::{ValveBankState, ValveParams};
use spacebench_dock2::{CONTRACT_VERSION, REPLAY_VERSION};
use spacebench_env::constants::{ESTIMATE_DRACO_MIB_N_S, ESTIMATE_DRACO_MIN_ON_TIME_S};
use spacebench_env::math::vec_norm;

/// V&V 1: Verify contract versions and full 6-DOF pure-axis controllability of the
/// photo-calibrated 16-Draco Dragon 2 layout, both nominal and with a failed-off thruster.
#[test]
fn vv_16_draco_full_6dof_controllability_and_fault_tolerance() {
    assert_eq!(CONTRACT_VERSION, 2);
    assert_eq!(REPLAY_VERSION, 2);
    let thrusters = dragon2_draco_layout();
    let com = [0.0; 3];

    let test_wrenches: [(&str, Wrench6); 12] = [
        ("+Fx", [400.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        ("-Fx", [-400.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        ("+Fy", [0.0, 200.0, 0.0, 0.0, 0.0, 0.0]),
        ("-Fy", [0.0, -200.0, 0.0, 0.0, 0.0, 0.0]),
        ("+Fz", [0.0, 0.0, 200.0, 0.0, 0.0, 0.0]),
        ("-Fz", [0.0, 0.0, -200.0, 0.0, 0.0, 0.0]),
        ("+Tx(roll)", [0.0, 0.0, 0.0, 500.0, 0.0, 0.0]),
        ("-Tx(roll)", [0.0, 0.0, 0.0, -500.0, 0.0, 0.0]),
        ("+Ty(pitch)", [0.0, 0.0, 0.0, 0.0, 500.0, 0.0]),
        ("-Ty(pitch)", [0.0, 0.0, 0.0, 0.0, -500.0, 0.0]),
        ("+Tz(yaw)", [0.0, 0.0, 0.0, 0.0, 0.0, 500.0]),
        ("-Tz(yaw)", [0.0, 0.0, 0.0, 0.0, 0.0, -500.0]),
    ];

    for (label, desired) in test_wrenches {
        let res = dispatch_wrench_6dof(&thrusters, &com, &desired, 0, 100, 7);
        println!(
            "VV_DRACO_6DOF {label:<10}: rel_residual = {:.3e}, active_jets = {}",
            res.relative_residual,
            res.duty_cycles.iter().filter(|&&u| u > 1e-4).count()
        );
        assert!(
            res.relative_residual < 1e-4,
            "axis {label} residual too large: {}",
            res.relative_residual
        );
    }

    // Verify single-jet failure tolerance (jet 4 aft-axial failed off) still solves +Fx + pitch!
    let w_fault: Wrench6 = [300.0, 0.0, 0.0, 0.0, 200.0, 0.0];
    let res_fault = dispatch_wrench_6dof(&thrusters, &com, &w_fault, 1_u32 << 4, 100, 7);
    assert_eq!(res_fault.duty_cycles[4], 0.0);
    assert_eq!(res_fault.on_ticks[4], 0);
    assert!(
        res_fault.relative_residual < 1e-3,
        "fault-tolerant dispatch failed: residual={}",
        res_fault.relative_residual
    );
}

/// V&V 2: First-order solenoid valve lag, Minimum Impulse Bit (`14.0 N s` at `0.035 s`),
/// and tail-off impulse match closed form to binary64 rounding.
/// Closed form: `I_total = F_nom * T_on + F_nom * (tau_fall - tau_rise) * (1 - exp(-T_on / tau_rise))`.
#[test]
fn vv_valve_lag_and_mib_exact_to_binary64() {
    // Part A: Calibrated symmetric valve (tau_rise == tau_fall = 0.005 s) -> exact 14.0 N s MIB!
    let sym = ValveParams::DRACO_CALIBRATED_SYMMETRIC;
    let exact_sym = sym.closed_form_pulse_impulse(ESTIMATE_DRACO_MIN_ON_TIME_S);
    assert_eq!(
        exact_sym.to_bits(),
        ESTIMATE_DRACO_MIB_N_S.to_bits(),
        "symmetric closed-form MIB must be bit-identical to 14.0 N s"
    );

    let mut bank = ValveBankState::new();
    let mut sum_imp = 0.0_f64;
    let mut on_imp = 0.0_f64;
    // 7 ticks ON (0.035 s), then 60 ticks OFF (0.300 s = 60 time constants -> tail < 1e-26)
    for tick in 0..67_u32 {
        let mask = if tick < 7 { 1_u32 } else { 0_u32 };
        let (_th, imp) = bank.step_tick(mask, &sym, DT);
        sum_imp += imp;
        if tick < 7 {
            on_imp += imp;
        }
    }
    let tail_imp = sum_imp - on_imp;
    let err_sym = (sum_imp - 14.0).abs();
    println!(
        "VV_VALVE_MIB_SYM: on={on_imp:.12} N s, tail={tail_imp:.12} N s, total={sum_imp:.15} N s, err={err_sym:.3e} N s"
    );
    assert!(on_imp < 14.0 && tail_imp > 1.0, "expected real rise lag and tail-off impulse");
    assert!(
        err_sym <= 16.0 * f64::EPSILON * 14.0,
        "symmetric MIB integral error {err_sym:e} exceeded binary64 rounding bound"
    );

    // Part B: Asymmetric dribble-volume tail-off (tau_rise = 0.004 s, tau_fall = 0.006 s)
    let asym = ValveParams::DRACO_ASYMMETRIC_TAILOFF;
    let exact_asym = asym.closed_form_pulse_impulse(ESTIMATE_DRACO_MIN_ON_TIME_S);
    let mut bank2 = ValveBankState::new();
    let mut sum_asym = 0.0_f64;
    for tick in 0..80_u32 {
        let mask = if tick < 7 { 1_u32 } else { 0_u32 };
        let (_th, imp) = bank2.step_tick(mask, &asym, DT);
        sum_asym += imp;
    }
    let err_asym = (sum_asym - exact_asym).abs();
    println!(
        "VV_VALVE_MIB_ASYM: total={sum_asym:.15} N s, exact={exact_asym:.15} N s, err={err_asym:.3e} N s"
    );
    assert!(
        err_asym <= 32.0 * f64::EPSILON * exact_asym,
        "asymmetric MIB integral error {err_asym:e} exceeded binary64 rounding bound"
    );
}

/// V&V 3: Propellant mass / CoM / inertia depletion matches the Tsiolkovsky rocket
/// equation `dV = eta * Isp * g0 * ln(m0 / m1)` to `< 1e-9` relative error.
#[test]
fn vv_propellant_depletion_matches_tsiolkovsky_rocket_equation() {
    let thrusters = dragon2_draco_layout();
    let mut mass = MassPropertyState::dragon_nominal();
    let m0 = mass.total_mass_kg();
    let com0 = mass.com_body_m();
    let i0 = mass.inertia_about_com_kg_m2();

    // Initial wet CoM must be [0,0,0] and wet inertia must equal ESTIMATE_DRAGON_INERTIA_KG_M2:
    assert!(vec_norm(&com0) < 1e-12);
    assert!((i0[0][0] - 28_000.0).abs() < 1e-9);
    assert!((i0[1][1] - 55_000.0).abs() < 1e-9);

    // Fire the 4 symmetric aft-axial thrusters (indices 4, 7, 10, 13) for 20,000 ticks (100 s)
    // in gravity-free straight-line motion. Cant efficiency eta = cos(20 deg).
    let mut throttles = [0.0_f64; NUM_DRACO];
    for &idx in &[4_usize, 7, 10, 13] {
        throttles[idx] = 1.0;
    }
    let w: Wrench = wrench_from_throttles(&thrusters, &[0.0; 3], &throttles);
    assert!(w.force[1].abs() < 1e-12 && w.force[2].abs() < 1e-12);
    assert!(vec_norm(&w.torque) < 1e-12);

    let scalar_thrust = 4.0 * 400.0;
    let eta = w.force[0] / scalar_thrust; // cos(20 deg)

    let mut vx = 0.0_f64;
    for _ in 0..20_000_u32 {
        let tick_imp = scalar_thrust * DT;
        let (_dm, m_eff, scale) = mass.consume_impulse(tick_imp);
        assert_eq!(scale, 1.0);
        vx += (w.force[0] / m_eff) * DT;
    }

    let m1 = mass.total_mass_kg();
    let dm_total = m0 - m1;
    let dv_tsiolkovsky = eta * MassPropertyState::tsiolkovsky_dv(m0, m1, mass.isp_s);
    let rel_err = (vx - dv_tsiolkovsky).abs() / dv_tsiolkovsky;

    let com1 = mass.com_body_m();
    let i1 = mass.inertia_about_com_kg_m2();
    println!(
        "VV_TSIOLKOVSKY: burned={dm_total:.4} kg, vx={vx:.12} m/s, exact={dv_tsiolkovsky:.12} m/s, rel_err={rel_err:.3e}, com_x_shift={:.6} m",
        com1[0]
    );
    assert!(dm_total > 50.0, "expected >50 kg burn over 100 s, got {dm_total}");
    assert!(rel_err < 1e-9, "Tsiolkovsky relative error {rel_err} >= 1e-9");
    // Burning aft propellant shifts CoM forward (+x) and reduces inertia:
    assert!(com1[0] > 0.0, "burning aft propellant should shift CoM +x");
    assert!(i1[0][0] < i0[0][0] && i1[1][1] < i0[1][1]);
}

/// V&V 4: Far-field cosine-power plume impingement scales as 1/R^2 on forward
/// braking jets and produces zero forward load on aft-exhausting closing jets.
#[test]
fn vv_plume_impingement_physics_and_scaling() {
    let thrusters = dragon2_draco_layout();
    let q_id = [1.0, 0.0, 0.0, 0.0];

    // Forward braking quad (0..4) exhausts +x toward ISS:
    let mut th_brake = [0.0_f64; NUM_DRACO];
    for item in th_brake.iter_mut().take(4) {
        *item = 1.0;
    }
    let p_10m = evaluate_plume_impingement(&thrusters, &[0.0; 3], &th_brake, &[-14.0, 0.0, 0.0], &q_id);
    let p_20m = evaluate_plume_impingement(&thrusters, &[0.0; 3], &th_brake, &[-24.0, 0.0, 0.0], &q_id);
    println!(
        "VV_PLUME: @10m IDA+Harmony={:.3} N, Solar={:.4} N, peak={:.3} Pa | @20m IDA+Harmony={:.3} N",
        p_10m.ida_harmony_force_n,
        p_10m.solar_array_force_n,
        p_10m.peak_pressure_pa,
        p_20m.ida_harmony_force_n
    );
    assert!(p_10m.ida_harmony_force_n > 0.5, "expected measurable IDA plume load at 10 m");
    assert!(p_10m.solar_array_force_n > 0.0, "expected measurable solar array plume load");
    assert!(
        p_10m.ida_harmony_force_n > 2.5 * p_20m.ida_harmony_force_n,
        "expected inverse-square attenuation from 10 m to 20 m"
    );

    // Aft-axial closing jets (4, 7, 10, 13) exhaust -x away from ISS -> zero impingement!
    let mut th_close = [0.0_f64; NUM_DRACO];
    for &idx in &[4_usize, 7, 10, 13] {
        th_close[idx] = 1.0;
    }
    let p_close = evaluate_plume_impingement(&thrusters, &[0.0; 3], &th_close, &[-14.0, 0.0, 0.0], &q_id);
    assert_eq!(p_close.ida_harmony_force_n, 0.0);
    assert_eq!(p_close.solar_array_force_n, 0.0);
}

/// V&V 5: As-Flown Nominal ISS Monte Carlo Dispersion Sweep (30 dispersed flights
/// from 10 m hold point with full crates/env perturbations, 16-Draco dispatching,
/// valve lag/MIB, propellant depletion, plume tracking, and IRSIS 2019 ±10 deg corridor).
#[test]
fn vv_as_flown_iss_monte_carlo_dispersion_sweep() {
    // Verify sourced safety volumes match primary sources
    assert_eq!(APPROACH_ELLIPSOID_SEMI_AXES_M, [2_000.0, 1_000.0, 1_000.0]);
    assert_eq!(APPROACH_SPHERE_RADIUS_M, 1_000.0);
    assert_eq!(KEEP_OUT_SPHERE_RADIUS_M, 200.0);
    assert!((SOURCED_CORRIDOR_HALF_ANGLE_RAD * 180.0 / core::f64::consts::PI - 10.0).abs() < 1e-12);

    const N_SEEDS: u64 = 30;
    let mut contacted = 0_u64;
    let mut idss_passed = 0_u64;
    let mut corridor_ok = 0_u64;
    let mut max_lat_off = 0.0_f64;
    let mut max_py_deg = 0.0_f64;
    let mut sum_closing = 0.0_f64;
    let mut sum_prop = 0.0_f64;
    let mut max_ida_plume = 0.0_f64;
    let mut max_solar_plume = 0.0_f64;

    for seed in 1..=N_SEEDS {
        let sc = generate_as_flown_scenario(seed, 10.0);
        // Up to 240 s = 48,000 ticks for 10 m final approach (~100 s nominal)
        let out = run_as_flown_approach(&sc, 48_000);
        if out.contacted {
            contacted += 1;
            sum_closing += out.closing_speed_m_s;
            if out.lateral_offset_m > max_lat_off {
                max_lat_off = out.lateral_offset_m;
            }
            if out.pitch_yaw_deg > max_py_deg {
                max_py_deg = out.pitch_yaw_deg;
            }
        }
        if out.idss_passed {
            idss_passed += 1;
        }
        if out.corridor_ok {
            corridor_ok += 1;
        }
        sum_prop += out.propellant_burned_kg;
        if out.peak_ida_plume_force_n > max_ida_plume {
            max_ida_plume = out.peak_ida_plume_force_n;
        }
        if out.peak_solar_plume_force_n > max_solar_plume {
            max_solar_plume = out.peak_solar_plume_force_n;
        }
    }

    let mean_closing = if contacted > 0 {
        sum_closing / (contacted as f64)
    } else {
        0.0
    };
    let mean_prop = sum_prop / (N_SEEDS as f64);
    println!(
        "VV_MONTE_CARLO_30: contacted={contacted}/{N_SEEDS}, idss_passed={idss_passed}/{N_SEEDS}, corridor_ok={corridor_ok}/{N_SEEDS}, mean_v_close={mean_closing:.4} m/s, max_lat_off={max_lat_off:.4} m, max_py={max_py_deg:.3} deg, mean_prop={mean_prop:.3} kg, peak_IDA_plume={max_ida_plume:.3} N, peak_solar_plume={max_solar_plume:.4} N"
    );
    assert_eq!(contacted, N_SEEDS, "all 30 dispersed approaches must reach contact");
    assert_eq!(corridor_ok, N_SEEDS, "all 30 dispersed approaches must stay inside ±10 deg corridor");
    assert!(
        idss_passed >= 28,
        "expected >= 28/30 IDSS Rev F passes under nominal dispersions, got {idss_passed}/{N_SEEDS}"
    );
}

/// V&V 6 (Audit HIGH-2 & HIGH-3): Verify IDSS Rev F Table 3.3.1.1-2 Note 1 CG lateral
/// velocity rejection and strict port-centered ±10 deg IRSIS 2019 corridor enforcement.
#[test]
fn vv_idss_cg_lateral_note1_and_strict_10deg_corridor() {
    use spacebench_dock2::scenario2::{
        Dock2Kinematics, compute_dock2_kinematics, evaluate_idss_precontact_referee,
        initial_state_from_scenario,
    };

    // Case A: Ring lateral speed 0.039 m/s + 0.20 deg/s yaw rate with 4 m lever arm
    // gives CG lateral speed = 0.039 + 4.0 * (0.20 * pi/180) = 0.05296 m/s > 0.04 m/s -> MUST FAIL!
    let kin_fail_cg = Dock2Kinematics {
        d_ring_d: [0.0, 0.01, 0.0],
        u_ring_d: [0.08, 0.039, 0.0],
        q_body_to_d: [1.0, 0.0, 0.0, 0.0],
        omega_rel_body: [0.0, 0.0, 0.20 * core::f64::consts::PI / 180.0],
        omega_rel_d: [0.0, 0.0, 0.20 * core::f64::consts::PI / 180.0],
        chaser_com_d: [-4.0, 0.01, 0.0],
        cg_lateral_speed_m_s: 0.052_96,
        inside_corridor: true,
    };
    assert!(
        !evaluate_idss_precontact_referee(&kin_fail_cg),
        "IDSS referee MUST reject CG lateral speed > 0.04 m/s even when ring lateral speed <= 0.04 m/s"
    );

    // Case B: Strict ±10 deg cone at range = 10 m allows 10 * tan(10 deg) = 1.763 m,
    // so 2.0 m lateral offset (11.31 deg) MUST be rejected!
    let mut sc = generate_as_flown_scenario(1, 10.0);
    sc.initial_lateral_offset_m = [2.0, 0.0];
    let st = initial_state_from_scenario(&sc);
    let kin_out = compute_dock2_kinematics(&st, 0.0, &sc.iss_tea, &sc.mass_state.com_body_m(), &[0.0; 3]);
    assert!(
        !kin_out.inside_corridor,
        "2.0 m lateral offset at 10 m range (11.31 deg) must violate ±10 deg cone"
    );
    sc.initial_lateral_offset_m = [1.5, 0.0];
    let st_in = initial_state_from_scenario(&sc);
    let kin_in = compute_dock2_kinematics(&st_in, 0.0, &sc.iss_tea, &sc.mass_state.com_body_m(), &[0.0; 3]);
    assert!(
        kin_in.inside_corridor,
        "1.5 m lateral offset at 10 m range (8.53 deg) must be inside ±10 deg cone"
    );
}

/// V&V 7 (Audit HIGH-4): Empty propellant tanks produce exact zero impulse/plume,
/// mid-tick exhaustion scales cleanly, and dispersed thrust conserves mass identically.
#[test]
fn vv_propellant_exhaustion_and_dispersed_thrust_conservation() {
    // Part A: Empty tanks in full closed-loop runner -> zero impulse, zero burned mass, zero plume!
    let mut sc_empty = generate_as_flown_scenario(1, 10.0);
    sc_empty.mass_state.prop_mass_kg = 0.0;
    let out_empty = run_as_flown_approach(&sc_empty, 1000);
    assert_eq!(out_empty.propellant_burned_kg, 0.0);
    assert_eq!(out_empty.total_impulse_n_s, 0.0);
    assert_eq!(out_empty.peak_ida_plume_force_n, 0.0);
    assert_eq!(out_empty.peak_solar_plume_force_n, 0.0);
    assert_eq!(out_empty.peak_plume_pressure_pa, 0.0);

    // Part B: Mid-tick exhaustion returns exact fractional scale and drains prop_mass_kg to 0.0
    let mut m = MassPropertyState::dragon_nominal();
    m.prop_mass_kg = 0.001; // 1 g remaining -> max impulse ~ 0.001 * 300 * 9.80665 = 2.941995 N s
    let req_imp = 10.0;
    let (dm, _m_eff, scale) = m.consume_impulse(req_imp);
    assert!((dm - 0.001).abs() < 1e-15);
    assert_eq!(m.prop_mass_kg, 0.0);
    let expected_scale = (0.001 * m.exhaust_velocity_m_s()) / req_imp;
    assert!((scale - expected_scale).abs() < 1e-12);

    // Part C: Dispersed thrust in full closed-loop run satisfies total_impulse == v_e * prop_burned
    let sc_disp = generate_as_flown_scenario(7, 10.0);
    let out_disp = run_as_flown_approach(&sc_disp, 48_000);
    let expected_imp = out_disp.propellant_burned_kg * sc_disp.mass_state.exhaust_velocity_m_s();
    let rel_err = (out_disp.total_impulse_n_s - expected_imp).abs() / expected_imp;
    println!(
        "VV_DISP_THRUST_CONSERVATION: prop={:.6} kg, imp={:.6} N s, v_e*m={:.6} N s, rel_err={rel_err:.3e}",
        out_disp.propellant_burned_kg, out_disp.total_impulse_n_s, expected_imp
    );
    assert!(rel_err < 1e-12, "dispersed thrust mass-impulse mismatch: {rel_err}");
}
