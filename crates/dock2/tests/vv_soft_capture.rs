//! SpaceBench v2 Phase 4 — 6-Strut Stewart Hexapod Compliant Soft-Capture V&V Tests.

use spacebench_core::{DT, FNV_OFFSET};
use spacebench_dock2::soft_capture::{
    CapturePhase, ContactInit, HexapodParams, IDSS_MAX_BENDING_NM, IDSS_MAX_SHEAR_N,
    IDSS_MAX_STATIC_COMPRESSION_N, IDSS_MAX_TENSION_N, IDSS_MAX_TORSION_NM, IDSS_NUM_HARD_HOOKS,
    IDSS_SEAL_CLOSURE_LOAD_N, InterfaceLoads, SoftCaptureState, hash_soft_capture_state,
    scripted_soft_capture_run,
};
use spacebench_env::math::{quat_conj, quat_mul, quat_normalize, vec_norm, vec_sub};

const DEG: f64 = core::f64::consts::PI / 180.0;

#[test]
fn vv_p4_energy_conservation_stop_crossing_and_monotonic_eddy_dissipation() {
    let init = ContactInit {
        ring_pos_d: [0.0, 0.03, -0.02],
        ring_vel_d: [0.08, 0.015, -0.01],
        rpy_rad: [1.0 * DEG, -1.5 * DEG, 1.2 * DEG],
        omega_body_rad_s: [0.08 * DEG, -0.10 * DEG, 0.06 * DEG],
    };

    // 1. Undamped (c_eddy = 0.0): total mechanical energy T + V conserved to < 1e-10
    let mut p_undamped = HexapodParams::DEMO1_NOMINAL;
    p_undamped.c_eddy_nms_rad = 0.0;
    let mut st0 = SoftCaptureState::from_contact_init(&init, &p_undamped);
    assert_eq!(st0.phase, CapturePhase::Attenuating);
    let e0 = st0.total_mechanical_energy_j(&p_undamped);
    let mut max_rel_err = 0.0_f64;
    for _ in 0..1_000 {
        st0.step(&p_undamped, DT);
        assert_eq!(st0.phase, CapturePhase::Attenuating);
        let e = st0.total_mechanical_energy_j(&p_undamped);
        let rel = (e - e0).abs() / e0;
        if rel > max_rel_err {
            max_rel_err = rel;
        }
    }
    assert!(max_rel_err < 1e-10, "undamped energy drift = {max_rel_err:.3e}");
    assert_eq!(st0.energy_dissipated_j, 0.0);

    // 2. High-stroke / crank tangent-continuation & hard-stop crossing energy conservation
    //    (exact pv-sol-high HIGH-3 audit point where raw |s| > 0.96 -> ZERO energy gain!)
    let sat_init = ContactInit {
        ring_pos_d: [0.0, 0.089_016_596, 0.100_160_1],
        ring_vel_d: [0.08, 0.0, 0.0],
        rpy_rad: [2.432_036 * DEG, 2.901_521 * DEG, -2.694_241 * DEG],
        omega_body_rad_s: [0.0; 3],
    };
    let mut p_sat = HexapodParams::DEMO1_NOMINAL;
    p_sat.c_eddy_nms_rad = 0.0;
    p_sat.capture_timeout_s = 100.0;
    // Allow staying latched during extreme undamped stop-crossing conservation check:
    let mut st_sat = SoftCaptureState::from_contact_init(&sat_init, &p_sat);
    st_sat.phase = CapturePhase::Attenuating;
    let e_sat0 = st_sat.total_mechanical_energy_j(&p_sat);
    let mut max_sat_rel = 0.0_f64;
    let mut crossed_stop = false;
    for _ in 0..200 {
        st_sat.phase = CapturePhase::Attenuating;
        st_sat.idss_loads_ok = true;
        st_sat.unpressed_s = 0.0;
        st_sat.step(&p_sat, 0.001);
        // Keep phase latched after step so pure conservative hexapod Hamiltonian is evaluated
        // even when extreme test-point loads exceed IDSS abort limits:
        st_sat.phase = CapturePhase::Attenuating;
        for &a in &st_sat.arm_angles_rad {
            if a.abs() > p_sat.theta_stop_rad {
                crossed_stop = true;
            }
        }
        let e_now = st_sat.total_mechanical_energy_j(&p_sat);
        let rel = (e_now - e_sat0).abs() / e_sat0;
        if rel > max_sat_rel {
            max_sat_rel = rel;
        }
    }
    assert!(crossed_stop, "high-stroke audit point must actually cross theta_stop_rad");
    // Crossing a C1-smooth stop/tangent junction with RK4 at dt=1 ms has O(dt^2) ~1e-6 local error
    // (vs > 100% energy creation before the C1 fix):
    assert!(
        max_sat_rel < 5e-6,
        "saturated C1 stop-crossing undamped energy must be conserved, rel_err = {max_sat_rel:.3e}"
    );

    // 3. Eddy-current damped (c_eddy = 65.5 N m s / rad): strictly monotonic T + V & exact balance
    let p_damped = HexapodParams::DEMO1_NOMINAL;
    let mut st = SoftCaptureState::from_contact_init(&init, &p_damped);
    let e_init = st.total_mechanical_energy_j(&p_damped);
    let mut prev_e = e_init;
    let mut max_bal_err = 0.0_f64;
    for _ in 0..1_000 {
        st.step(&p_damped, DT);
        if st.phase != CapturePhase::Attenuating {
            break;
        }
        let e_mech = st.total_mechanical_energy_j(&p_damped);
        assert!(e_mech <= prev_e + 1e-12);
        let bal_err = ((e_mech + st.energy_dissipated_j) - e_init).abs() / e_init;
        if bal_err > max_bal_err {
            max_bal_err = bal_err;
        }
        prev_e = e_mech;
    }
    assert!(prev_e < 0.50 * e_init);
    assert!(max_bal_err < 1e-9);

    // 4. Pure axial 8 cm/s case: axial mode (tau ~ 3.4 s) dissipates >98% in 8 s
    let axial_init = ContactInit {
        ring_pos_d: [0.0; 3],
        ring_vel_d: [0.08, 0.0, 0.0],
        rpy_rad: [0.0; 3],
        omega_body_rad_s: [0.0; 3],
    };
    let mut st_ax = SoftCaptureState::from_contact_init(&axial_init, &p_damped);
    let e_ax0 = st_ax.total_mechanical_energy_j(&p_damped);
    for _ in 0..1_600 {
        st_ax.step(&p_damped, DT);
    }
    let e_ax_end = st_ax.total_mechanical_energy_j(&p_damped);
    assert!(e_ax_end < 0.02 * e_ax0, "axial_8s_rem = {:.4}", e_ax_end / e_ax0);

    println!(
        "VV_P4_ENERGY: undamped={max_rel_err:.3e} sat_stop={max_sat_rel:.3e} damped_bal={max_bal_err:.3e} axial_8s_rem={:.4}",
        e_ax_end / e_ax0
    );
}

#[test]
fn vv_p4_rk4_convergence_order_ge_3_9() {
    // Strong non-commuting multi-axis coupled attitude + translation rates
    let init = ContactInit {
        ring_pos_d: [0.0, 0.03, -0.025],
        ring_vel_d: [0.08, 0.02, -0.015],
        rpy_rad: [2.0 * DEG, -1.8 * DEG, 1.5 * DEG],
        omega_body_rad_s: [0.18 * DEG, 0.14 * DEG, -0.15 * DEG],
    };
    let mut params = HexapodParams::DEMO1_NOMINAL;
    params.persistence_s = 1_000.0;

    let run = |dt: f64| -> SoftCaptureState {
        let steps = libm::round(2.0 / dt) as u64;
        let mut st = SoftCaptureState::from_contact_init(&init, &params);
        for _ in 0..steps {
            st.step(&params, dt);
        }
        st
    };

    let s_ref = run(0.0025);
    let s1 = run(0.04);
    let s2 = run(0.02);
    let s3 = run(0.01);

    let err = |a: &SoftCaptureState, b: &SoftCaptureState| -> f64 {
        let dp = vec_norm(&vec_sub(&a.pos_com_d, &b.pos_com_d));
        let dv = vec_norm(&vec_sub(&a.vel_com_d, &b.vel_com_d));
        let dw = vec_norm(&vec_sub(&a.omega_body, &b.omega_body));
        let dq = quat_normalize(&quat_mul(&quat_conj(&b.q_body_to_d), &a.q_body_to_d));
        let dtheta = 2.0 * libm::atan2(vec_norm(&[dq[1], dq[2], dq[3]]), dq[0].abs());
        libm::sqrt(dp * dp + dv * dv + dw * dw + dtheta * dtheta)
    };

    let e1 = err(&s1, &s_ref);
    let e2 = err(&s2, &s_ref);
    let e3 = err(&s3, &s_ref);
    let p12 = libm::log2(e1 / e2);
    let p23 = libm::log2(e2 / e3);
    println!("VV_P4_RK4_ORDER: e1={e1:.3e} e2={e2:.3e} e3={e3:.3e} p12={p12:.3} p23={p23:.3}");
    assert!(p12 >= 3.9, "expected p12 >= 3.9, got {p12:.3}");
    assert!(p23 >= 3.9, "expected p23 >= 3.9, got {p23:.3}");
}

#[test]
fn vv_p4_demo1_matthews_fig8_calibration_and_hard_mate_pose() {
    // Dimensionless response-shape calibration regression against matthews_fig8_shape_target.csv
    // (Matthews et al. 2020 redacts numerical axis values; this checks opposing L/R polarity,
    // underdamped overshoot M_p in [30%, 45%], settling by g_t = 3.0, 1-3 limit-switch pulses,
    // waveform correlation r >= 0.85, IDSS load compliance, AND physical bulkhead retraction to hard mate).
    let csv = include_str!("../docs/matthews_fig8_shape_target.csv");
    let mut target_pts: Vec<(f64, f64)> = Vec::new();
    for line in csv.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("grid_t_div") {
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').collect();
        let g_t: f64 = cols[0].parse().expect("valid grid_t_div");
        let th_nom: f64 = cols[1].parse().expect("valid theta_norm_right_nom");
        target_pts.push((g_t, th_nom));
    }
    assert_eq!(target_pts.len(), 17);

    let init = ContactInit {
        ring_pos_d: [0.0, 0.0, 0.0],
        ring_vel_d: [0.08, 0.0, 0.0],
        rpy_rad: [0.0, 0.0, 0.0],
        omega_body_rad_s: [0.0, 0.0, 0.0],
    };
    let params = HexapodParams::DEMO1_NOMINAL;
    let mut st = SoftCaptureState::from_contact_init(&init, &params);
    let init_com_x = st.pos_com_d[0];
    assert_eq!(st.phase, CapturePhase::Attenuating);
    assert!(st.free_drift_active);

    let mut right_hist: Vec<(f64, f64)> = Vec::new();
    let mut max_mirror_asym = 0.0_f64;
    let mut saw_soft_captured = false;
    let mut saw_retracting = false;
    let mut hard_captured_t = 0.0_f64;

    for _ in 0..5_000 {
        right_hist.push((st.time_s, st.arm_angles_rad[1]));
        for u in 0..3 {
            let asym = (st.arm_angles_rad[2 * u] + st.arm_angles_rad[2 * u + 1]).abs();
            if asym > max_mirror_asym {
                max_mirror_asym = asym;
            }
        }
        st.step(&params, DT);
        if st.phase == CapturePhase::SoftCaptured {
            saw_soft_captured = true;
        } else if st.phase == CapturePhase::Retracting {
            saw_retracting = true;
        } else if st.phase == CapturePhase::HardCaptured && hard_captured_t == 0.0 {
            hard_captured_t = st.time_s;
        }
    }

    assert!(saw_soft_captured && saw_retracting);
    assert_eq!(st.phase, CapturePhase::HardCaptured);
    assert_eq!(st.hard_hooks_engaged, IDSS_NUM_HARD_HOOKS);
    assert_eq!(st.seal_closure_load_n, IDSS_SEAL_CLOSURE_LOAD_N);
    assert!(st.idss_loads_ok);

    // HIGH-1 check: retraction physically advanced the chaser forward by +0.35 m onto the hard mating flange!
    let bh = st.bulkhead_center_d(&params);
    assert!(
        (st.pos_com_d[0] - (init_com_x + params.scr_extension_m)).abs() < 1e-6,
        "chaser CoM must retract forward by +0.35 m to hard mate"
    );
    assert!(bh[0].abs() < 1e-6 && libm::hypot(bh[1], bh[2]) < 1e-6);

    assert!(max_mirror_asym < 1e-12);

    let mut peak_val = 0.0_f64;
    let mut peak_t = 0.0_f64;
    let mut min_val = 0.0_f64;
    let mut min_t = 0.0_f64;
    for &(t, th) in &right_hist {
        if th > peak_val {
            peak_val = th;
            peak_t = t;
        }
        if th < min_val {
            min_val = th;
            min_t = t;
        }
    }
    let overshoot_ratio = (-min_val) / peak_val;
    assert!((0.30..=0.45).contains(&overshoot_ratio));
    let ln_mp = libm::log(overshoot_ratio);
    let zeta_inferred = -ln_mp / libm::sqrt(core::f64::consts::PI * core::f64::consts::PI + ln_mp * ln_mp);
    assert!((0.25..=0.35).contains(&zeta_inferred));

    let t_div = peak_t / 0.35;
    let sample_norm = |g_t: f64| -> f64 {
        let idx = libm::round((g_t * t_div) / DT) as usize;
        right_hist[if idx >= right_hist.len() { right_hist.len() - 1 } else { idx }].1 / peak_val
    };

    let mut max_after_3 = 0.0_f64;
    for k in 0..=300 {
        let v = sample_norm(3.0 + (k as f64) * 0.01).abs();
        if v > max_after_3 {
            max_after_3 = v;
        }
    }
    assert!(max_after_3 < 0.05);

    let mut mean_x = 0.0;
    let mut mean_y = 0.0;
    let mut sim_vals = Vec::with_capacity(target_pts.len());
    for &(g_t, th_ref) in &target_pts {
        let v = sample_norm(g_t);
        sim_vals.push(v);
        mean_x += th_ref;
        mean_y += v;
    }
    let nf = target_pts.len() as f64;
    mean_x /= nf;
    mean_y /= nf;
    let (mut cov, mut vx, mut vy) = (0.0, 0.0, 0.0);
    for (i, &(_, th_ref)) in target_pts.iter().enumerate() {
        let dx = th_ref - mean_x;
        let dy = sim_vals[i] - mean_y;
        cov += dx * dy;
        vx += dx * dx;
        vy += dy * dy;
    }
    let pearson_r = cov / libm::sqrt(vx * vy);
    assert!(pearson_r >= 0.85);

    for (i, &p) in st.limit_switch_pulses.iter().enumerate() {
        assert!((1..=3).contains(&p), "arm {i} pulses={p}");
    }
    assert!(st.peak_loads.compression_n < IDSS_MAX_STATIC_COMPRESSION_N);
    assert!(st.peak_loads.tension_n < IDSS_MAX_TENSION_N);
    assert!(st.peak_loads.shear_n < IDSS_MAX_SHEAR_N);
    assert!(st.peak_loads.bending_nm < IDSS_MAX_BENDING_NM);
    assert!(st.peak_loads.torsion_nm < IDSS_MAX_TORSION_NM);

    println!(
        "VV_P4_MATTHEWS_FIG8: peak={peak_val:.4}rad (t={peak_t:.3}s) opp_t={min_t:.3}s overshoot={:.2}% zeta={zeta_inferred:.3} settled_g3={max_after_3:.4} pearson_r={pearson_r:.4} pulses={:?} comp={:.1}N hard_mate_t={hard_captured_t:.2}s",
        overshoot_ratio * 100.0,
        st.limit_switch_pulses,
        st.peak_loads.compression_n
    );
}

#[test]
fn vv_p4_idss_dynamic_compression_abort_rebound_and_hash_coverage() {
    // 1. Duration-aware IDSS Table 3.3.1.4-1 dynamic compression checks:
    let dyn_5kn = InterfaceLoads {
        tension_n: 0.0,
        compression_n: 5_000.0,
        shear_n: 0.0,
        bending_nm: 0.0,
        torsion_nm: 0.0,
    };
    assert!(dyn_5kn.within_idss_table_limits(0.08), "<= 0.10 s dynamic 5 kN must pass");
    assert!(!dyn_5kn.within_idss_table_limits(0.11), "> 0.10 s sustained 5 kN must fail");
    let over_65kn = InterfaceLoads {
        compression_n: 6_600.0,
        ..dyn_5kn
    };
    assert!(!over_65kn.within_idss_table_limits(0.005), "> 6.5 kN dynamic must fail immediately");

    // 2a. IDSS Table 3.3.1.4-1 dynamic-spike allowance: brief < 0.10 s compression pulse
    //     between 3.5 kN and 6.5 kN (c_eddy = 480) is permitted and still captures cleanly:
    let init_ax = ContactInit {
        ring_pos_d: [0.0; 3],
        ring_vel_d: [0.08, 0.0, 0.0],
        rpy_rad: [0.0; 3],
        omega_body_rad_s: [0.0; 3],
    };
    let mut p_dyn_ok = HexapodParams::DEMO1_NOMINAL;
    p_dyn_ok.c_eddy_nms_rad = 480.0;
    let mut st_dyn_ok = SoftCaptureState::from_contact_init(&init_ax, &p_dyn_ok);
    for _ in 0..100 {
        st_dyn_ok.step(&p_dyn_ok, DT);
    }
    assert!(
        st_dyn_ok.peak_loads.compression_n > 3_500.0 && st_dyn_ok.peak_loads.compression_n <= 6_500.0,
        "expected brief 3.5-6.5 kN dynamic pulse, got {:.1} N",
        st_dyn_ok.peak_loads.compression_n
    );
    assert!(st_dyn_ok.idss_loads_ok, "brief <= 0.10 s dynamic pulse <= 6.5 kN must remain within IDSS limits");

    // 2b. MEDIUM-2 check: immediate > 6.5 kN breach (c_eddy = 900) MUST NOT coast forward into ISS;
    //     must release latches and rebound cleanly outward (r_pos_x < 0, r_vel_x < 0)!
    let mut p_breach = HexapodParams::DEMO1_NOMINAL;
    p_breach.c_eddy_nms_rad = 900.0;
    let mut st_b = SoftCaptureState::from_contact_init(&init_ax, &p_breach);
    for _ in 0..1_500 {
        st_b.step(&p_breach, DT);
        if st_b.phase == CapturePhase::FailedBounceRetreat {
            break;
        }
    }
    assert_eq!(st_b.phase, CapturePhase::FailedBounceRetreat);
    assert!(!st_b.idss_loads_ok);
    let (r_pos, r_vel) = st_b.ring_kinematics_d(&p_breach);
    assert!(r_pos[0] < 0.0 && r_vel[0] < 0.0, "aborted capture must rebound outward, not penetrate ISS");

    // 3. HIGH-2 check: centered 30 deg roll at 0.08 m/s MUST be rejected (not latch all 3 petals!)
    let init_roll30 = ContactInit {
        ring_pos_d: [0.0; 3],
        ring_vel_d: [0.08, 0.0, 0.0],
        rpy_rad: [30.0 * DEG, 0.0, 0.0],
        omega_body_rad_s: [0.0; 3],
    };
    let st_r30 = SoftCaptureState::from_contact_init(&init_roll30, &HexapodParams::DEMO1_NOMINAL);
    assert_eq!(st_r30.phase, CapturePhase::PetalCamming, "30 deg roll must not latch");
    assert_eq!(st_r30.petal_latched, [false, false, false]);

    // 4. HIGH-2 check: off-center bounce produces non-zero bending/torsion loads; complete ring miss
    //    (y = 2.0 m > 2 * R_ring) produces ZERO phantom wall contact!
    let init_off = ContactInit {
        ring_pos_d: [0.0, 0.25, 0.0],
        ring_vel_d: [0.10, 0.05, 0.0],
        rpy_rad: [0.0, 3.0 * DEG, 0.0],
        omega_body_rad_s: [0.0; 3],
    };
    let mut st_off = SoftCaptureState::from_contact_init(&init_off, &HexapodParams::DEMO1_NOMINAL);
    for _ in 0..100 {
        st_off.step(&HexapodParams::DEMO1_NOMINAL, DT);
    }
    assert!(st_off.peak_loads.bending_nm > 1.0, "off-center bounce must generate real bending moment");

    let init_miss = ContactInit {
        ring_pos_d: [0.0, 2.0, 0.0],
        ring_vel_d: [0.08, 0.0, 0.0],
        rpy_rad: [0.0; 3],
        omega_body_rad_s: [0.0; 3],
    };
    let mut st_miss = SoftCaptureState::from_contact_init(&init_miss, &HexapodParams::DEMO1_NOMINAL);
    assert_eq!(st_miss.phase, CapturePhase::Approaching, "complete ring miss must not trigger phantom wall");
    st_miss.step(&HexapodParams::DEMO1_NOMINAL, DT);
    assert_eq!(st_miss.peak_loads.compression_n, 0.0);

    // 5. HIGH-5 check: whole-state hash sensitivity on every formerly omitted field
    let base = SoftCaptureState::from_contact_init(&init_ax, &HexapodParams::DEMO1_NOMINAL);
    let h0 = hash_soft_capture_state(FNV_OFFSET, &base);
    let mut muts: Vec<SoftCaptureState> = Vec::new();
    let mut c = base; c.time_s += 0.005; muts.push(c);
    let mut c = base; c.contact_elapsed_s += 0.005; muts.push(c);
    let mut c = base; c.petal_latched[0] = !c.petal_latched[0]; muts.push(c);
    let mut c = base; c.microswitches[3] = !c.microswitches[3]; muts.push(c);
    let mut c = base; c.arm_rates_rad_s[2] += 1e-4; muts.push(c);
    let mut c = base; c.limit_switches[1] = !c.limit_switches[1]; muts.push(c);
    let mut c = base; c.hard_hook_preload_n += 1.0; muts.push(c);
    let mut c = base; c.seal_closure_load_n += 1.0; muts.push(c);
    let mut c = base; c.loads.tension_n += 1.0; muts.push(c);
    let mut c = base; c.peak_loads.tension_n += 1.0; muts.push(c);
    let mut c = base; c.peak_loads.torsion_nm += 1.0; muts.push(c);
    for (idx, m) in muts.iter().enumerate() {
        assert_ne!(hash_soft_capture_state(FNV_OFFSET, m), h0, "mutation {idx} did not change hash");
    }
}

#[test]
fn vv_p4_monte_carlo_capture_and_rejection_envelope() {
    let params = HexapodParams::DEMO1_NOMINAL;

    // 1. 30 nominal & EXACT simultaneous IDSS Rev F boundary corner contacts -> 30/30 HardCaptured!
    let mut rng = 0xCAFE_BEEF_2026_0004_u64;
    let next_pm1 = |s: &mut u64| -> f64 {
        *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 12) as f64 + 0.5) * (1.0 / 4_503_599_627_370_496.0) * 2.0 - 1.0
    };

    let mut nominal_captured = 0_usize;
    let mut max_comp_n = 0.0_f64;
    let mut max_shear_n = 0.0_f64;
    let mut max_bend_nm = 0.0_f64;
    let py_diag = (4.0 * DEG) / libm::sqrt(2.0);
    let rate_diag = (0.20 * DEG) / libm::sqrt(2.0);

    for i in 0..30_usize {
        // First 2 cases test EXACT simultaneous IDSS Rev F Table 3.3.1.1-2 boundary corners
        // (0.10 m lateral, 0.10 / 0.05 m/s closing, 0.04 m/s lateral speed, 4.0 deg roll & pitch/yaw, 0.20 deg/s rate)
        let init = match i {
            0 => ContactInit {
                ring_pos_d: [0.0, 0.10, 0.0],
                ring_vel_d: [0.10, 0.04, 0.0],
                rpy_rad: [4.0 * DEG, py_diag, py_diag],
                omega_body_rad_s: [0.20 * DEG, rate_diag, -rate_diag],
            },
            1 => ContactInit {
                ring_pos_d: [0.0, 0.0, -0.10],
                ring_vel_d: [0.05, 0.0, -0.04],
                rpy_rad: [-4.0 * DEG, -py_diag, py_diag],
                omega_body_rad_s: [-0.20 * DEG, -rate_diag, rate_diag],
            },
            _ => {
                let r_lat = 0.10 * next_pm1(&mut rng).abs();
                let phi = core::f64::consts::PI * next_pm1(&mut rng);
                let v_lat = 0.04 * next_pm1(&mut rng).abs();
                let psi = core::f64::consts::PI * next_pm1(&mut rng);
                ContactInit {
                    ring_pos_d: [0.0, r_lat * libm::cos(phi), r_lat * libm::sin(phi)],
                    ring_vel_d: [
                        0.075 + 0.025 * next_pm1(&mut rng),
                        v_lat * libm::cos(psi),
                        v_lat * libm::sin(psi),
                    ],
                    rpy_rad: [
                        4.0 * DEG * next_pm1(&mut rng),
                        py_diag * next_pm1(&mut rng),
                        py_diag * next_pm1(&mut rng),
                    ],
                    omega_body_rad_s: [
                        0.20 * DEG * next_pm1(&mut rng),
                        rate_diag * next_pm1(&mut rng),
                        rate_diag * next_pm1(&mut rng),
                    ],
                }
            }
        };

        let mut st = SoftCaptureState::from_contact_init(&init, &params);
        for _ in 0..11_000 {
            st.step(&params, DT);
            if st.phase == CapturePhase::HardCaptured || st.phase == CapturePhase::FailedBounceRetreat {
                break;
            }
        }
        assert_eq!(
            st.phase,
            CapturePhase::HardCaptured,
            "IDSS case {i} failed: phase={:?} loads_ok={} peak={:?}",
            st.phase,
            st.idss_loads_ok,
            st.peak_loads
        );
        assert!(st.idss_loads_ok);
        assert_eq!(st.hard_hooks_engaged, IDSS_NUM_HARD_HOOKS);
        assert_eq!(st.seal_closure_load_n, IDSS_SEAL_CLOSURE_LOAD_N);
        nominal_captured += 1;
        if st.peak_loads.compression_n > max_comp_n {
            max_comp_n = st.peak_loads.compression_n;
        }
        if st.peak_loads.shear_n > max_shear_n {
            max_shear_n = st.peak_loads.shear_n;
        }
        if st.peak_loads.bending_nm > max_bend_nm {
            max_bend_nm = st.peak_loads.bending_nm;
        }
    }
    assert_eq!(nominal_captured, 30);

    // 2. 12 off-nominal / out-of-envelope impacts (including excessive roll & lateral speed) -> 12/12 rejected
    let off_nominal = [
        ContactInit { ring_pos_d: [0.0, 0.18, 0.0], ring_vel_d: [0.08, 0.0, 0.0], rpy_rad: [0.0; 3], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0, -0.15, 0.12], ring_vel_d: [0.09, -0.02, 0.01], rpy_rad: [0.0; 3], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0, 0.0, -0.22], ring_vel_d: [0.07, 0.0, -0.01], rpy_rad: [0.0; 3], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0; 3], ring_vel_d: [0.08, 0.0, 0.0], rpy_rad: [0.0, 7.0 * DEG, 0.0], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0; 3], ring_vel_d: [0.08, 0.0, 0.0], rpy_rad: [0.0, 0.0, -8.5 * DEG], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0; 3], ring_vel_d: [0.08, 0.0, 0.0], rpy_rad: [25.0 * DEG, 0.0, 0.0], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0, 0.05, 0.0], ring_vel_d: [0.08, 0.0, 0.0], rpy_rad: [0.0, 5.0 * DEG, 5.0 * DEG], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0; 3], ring_vel_d: [0.015, 0.0, 0.0], rpy_rad: [0.0; 3], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0; 3], ring_vel_d: [0.020, 0.01, 0.0], rpy_rad: [0.0; 3], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0; 3], ring_vel_d: [0.18, 0.0, 0.0], rpy_rad: [0.0; 3], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0, 0.03, 0.0], ring_vel_d: [0.22, 0.02, 0.0], rpy_rad: [0.0; 3], omega_body_rad_s: [0.0; 3] },
        ContactInit { ring_pos_d: [0.0; 3], ring_vel_d: [0.08, 0.12, 0.0], rpy_rad: [0.0; 3], omega_body_rad_s: [0.0; 3] },
    ];
    let mut rejected = 0_usize;
    for (idx, init) in off_nominal.iter().enumerate() {
        let mut st = SoftCaptureState::from_contact_init(init, &params);
        for _ in 0..1_500 {
            st.step(&params, DT);
            if st.phase == CapturePhase::FailedBounceRetreat {
                break;
            }
        }
        assert_eq!(st.phase, CapturePhase::FailedBounceRetreat, "off-nominal case {idx} got {:?}", st.phase);
        let (r_pos, r_vel) = st.ring_kinematics_d(&params);
        assert!(r_pos[0] < 0.0 && r_vel[0] < 0.0);
        assert_eq!(st.hard_hooks_engaged, 0);
        rejected += 1;
    }
    assert_eq!(rejected, 12);

    assert_eq!(scripted_soft_capture_run(1, 500), scripted_soft_capture_run(1, 500));
    assert_ne!(scripted_soft_capture_run(1, 500), scripted_soft_capture_run(999, 500));

    println!(
        "VV_P4_MONTE_CARLO: nominal_captured={nominal_captured}/30 (incl exact IDSS corners) off_nominal_rejected={rejected}/12 max_comp={max_comp_n:.1}N max_shear={max_shear_n:.1}N max_bend={max_bend_nm:.1}Nm"
    );
}
