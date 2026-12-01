use spacebench_core::{DT, State};
use spacebench_dock::contact::{
    ContactRule, ContactSample, ContactVerdict, FailedLimits, IdssRevFRule,
};
use spacebench_dock::frames::{
    quat_from_axis_angle, quat_mul, quat_rotate, quat_to_euler_321, relative_ring_kinematics,
};
use spacebench_dock::geometry::{DEFAULT_GEOMETRY, SweepHit, sweep_tick};
use spacebench_dock::orbit::{
    PROVISIONAL_ORBIT_MEAN_MOTION_RAD_S, TargetMotion, hill_frame, target_pose,
};
use spacebench_dock::{Episode, Tier};

const DEG: f64 = core::f64::consts::PI / 180.0;

fn nominal_passing_sample() -> ContactSample {
    ContactSample {
        tick: 100,
        fraction: 0.5,
        closing_speed_m_s: 0.075,
        ring_lateral_offset_m: 0.02,
        ring_lateral_speed_m_s: 0.01,
        cg_lateral_speed_m_s: 0.01,
        roll_deg: 0.5,
        pitch_deg: 0.5,
        yaw_deg: -0.5,
        roll_rate_deg_s: 0.02,
        pitch_rate_deg_s: 0.03,
        yaw_rate_deg_s: -0.03,
    }
}

#[test]
fn idss_rev_f_enforces_every_limit_boundary_and_vector_sums() {
    let rule = IdssRevFRule;
    assert!(rule.evaluate(&nominal_passing_sample()).passed);

    // Closing speed bounds [0.05, 0.10] m/s.
    let mut s = nominal_passing_sample();
    s.closing_speed_m_s = 0.0499;
    let v = rule.evaluate(&s);
    assert!(!v.passed && v.failed.closing_too_slow && !v.failed.closing_too_fast);
    s.closing_speed_m_s = 0.0501;
    assert!(rule.evaluate(&s).passed);
    s.closing_speed_m_s = 0.0999;
    assert!(rule.evaluate(&s).passed);
    s.closing_speed_m_s = 0.1001;
    let v = rule.evaluate(&s);
    assert!(!v.passed && !v.failed.closing_too_slow && v.failed.closing_too_fast);

    // Lateral offset <= 0.10 m.
    let mut s = nominal_passing_sample();
    s.ring_lateral_offset_m = 0.1001;
    let v = rule.evaluate(&s);
    assert!(!v.passed && v.failed.lateral_offset);

    // Ring lateral speed <= 0.04 m/s and Note 1 CG lateral speed <= 0.04 m/s independently.
    let mut s = nominal_passing_sample();
    s.ring_lateral_speed_m_s = 0.041;
    s.cg_lateral_speed_m_s = 0.01;
    let v = rule.evaluate(&s);
    assert!(!v.passed && v.failed.ring_lateral_speed && !v.failed.cg_lateral_speed);

    let mut s = nominal_passing_sample();
    s.ring_lateral_speed_m_s = 0.01;
    s.cg_lateral_speed_m_s = 0.041;
    let v = rule.evaluate(&s);
    assert!(!v.passed && !v.failed.ring_lateral_speed && v.failed.cg_lateral_speed);

    // Roll <= 4 deg; pitch/yaw vector sum <= 4 deg.
    let mut s = nominal_passing_sample();
    s.roll_deg = -4.01;
    let v = rule.evaluate(&s);
    assert!(!v.passed && v.failed.roll_angle);

    let mut s = nominal_passing_sample();
    s.pitch_deg = 2.9;
    s.yaw_deg = 2.9; // hypot = 4.101 > 4.0
    let v = rule.evaluate(&s);
    assert!(!v.passed && v.failed.pitch_yaw_angle);
    s.pitch_deg = 2.8;
    s.yaw_deg = 2.8; // hypot = 3.960 <= 4.0
    assert!(rule.evaluate(&s).passed);

    // Roll rate <= 0.20 deg/s; pitch/yaw rate vector sum <= 0.20 deg/s.
    let mut s = nominal_passing_sample();
    s.roll_rate_deg_s = 0.201;
    let v = rule.evaluate(&s);
    assert!(!v.passed && v.failed.roll_rate);

    let mut s = nominal_passing_sample();
    s.pitch_rate_deg_s = 0.145;
    s.yaw_rate_deg_s = -0.145; // hypot = 0.205 > 0.20
    let v = rule.evaluate(&s);
    assert!(!v.passed && v.failed.pitch_yaw_rate);
    s.pitch_rate_deg_s = 0.14;
    s.yaw_rate_deg_s = -0.14; // hypot = 0.198 <= 0.20
    assert!(rule.evaluate(&s).passed);
}

#[test]
fn note1_cg_lateral_speed_diverges_from_ring_speed_under_pitch_yaw_rate() {
    // Ring stationary in D, chaser aligned with D, pitching at 1.0 deg/s:
    // v_ring_d = 0, lever r_d = [4, 0, 0] => v_cg_d = v_ring_d - omega x r_d = [0, 0, +omega_y * 4]
    let motion = TargetMotion {
        orbital_dynamics: false,
        mean_motion_rad_s: 0.0,
        tumble_axis_h: [0.0, 0.0, 1.0],
        tumble_rate_rad_s: 0.0,
    };
    let tp = target_pose(&motion, 0, 0.0, DT);
    let wy = 1.0 * DEG; // 0.01745 rad/s -> |wy * 4| = 0.0698 m/s > 0.04 m/s
    let r_ring = DEFAULT_GEOMETRY.chaser_ring_body_m;
    let p_cg_d = [
        DEFAULT_GEOMETRY.target_ring_in_d_m[0] - r_ring[0],
        DEFAULT_GEOMETRY.target_ring_in_d_m[1] - r_ring[1],
        DEFAULT_GEOMETRY.target_ring_in_d_m[2] - r_ring[2],
    ];
    let v_cg_d = [0.0, 0.0, wy * r_ring[0]];
    let state = State {
        tick: 0,
        position: quat_rotate(&tp.attitude_d_to_i, &p_cg_d),
        velocity: quat_rotate(&tp.attitude_d_to_i, &v_cg_d),
        attitude: tp.attitude_d_to_i,
        angular_velocity: [0.0, wy, 0.0],
    };
    let kin = relative_ring_kinematics(&state, &r_ring, &tp, &DEFAULT_GEOMETRY.target_ring_in_d_m);
    let ring_lat = libm::hypot(kin.u_ring_d[1], kin.u_ring_d[2]);
    let cg_lat = libm::hypot(kin.cg_lateral_velocity_d[0], kin.cg_lateral_velocity_d[1]);
    assert!(
        ring_lat < 1e-12,
        "ring lateral speed should be 0, got {ring_lat}"
    );
    assert!(
        (cg_lat - wy * r_ring[0]).abs() < 1e-12,
        "CG lateral speed should equal |omega x r_ring| = {}, got {cg_lat}",
        wy * r_ring[0]
    );
}

#[test]
fn target_pose_omega_d_matches_finite_difference_of_attitude_on_tier6_tumble() {
    let motion = TargetMotion {
        orbital_dynamics: true,
        mean_motion_rad_s: PROVISIONAL_ORBIT_MEAN_MOTION_RAD_S,
        tumble_axis_h: [0.6, -0.8, 0.0],
        tumble_rate_rad_s: 0.30 * DEG,
    };
    let tick = 5_000_u64;
    let eps = 1e-3;
    let tp_m = target_pose(&motion, tick, 0.5 - eps, DT);
    let tp_0 = target_pose(&motion, tick, 0.5, DT);
    let tp_p = target_pose(&motion, tick, 0.5 + eps, DT);

    let dt_span = 2.0 * eps * DT;
    let basis = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for e_d in basis {
        let v_m = quat_rotate(&tp_m.attitude_d_to_i, &e_d);
        let v_p = quat_rotate(&tp_p.attitude_d_to_i, &e_d);
        let dv_num = [
            (v_p[0] - v_m[0]) / dt_span,
            (v_p[1] - v_m[1]) / dt_span,
            (v_p[2] - v_m[2]) / dt_span,
        ];
        let w = tp_0.omega_d_in_d;
        let wx_e = [
            w[1] * e_d[2] - w[2] * e_d[1],
            w[2] * e_d[0] - w[0] * e_d[2],
            w[0] * e_d[1] - w[1] * e_d[0],
        ];
        let dv_ana = quat_rotate(&tp_0.attitude_d_to_i, &wx_e);
        for k in 0..3 {
            assert!(
                (dv_num[k] - dv_ana[k]).abs() < 1e-8,
                "tumble kinematics mismatch on axis {k}: num={} ana={}",
                dv_num[k],
                dv_ana[k]
            );
        }
    }

    let hf = hill_frame(motion.mean_motion_rad_s, tick, 0.5, DT);
    let r_x_t = [
        hf.e_r_i[1] * hf.e_t_i[2] - hf.e_r_i[2] * hf.e_t_i[1],
        hf.e_r_i[2] * hf.e_t_i[0] - hf.e_r_i[0] * hf.e_t_i[2],
        hf.e_r_i[0] * hf.e_t_i[1] - hf.e_r_i[1] * hf.e_t_i[0],
    ];
    for k in 0..3 {
        assert!((r_x_t[k] - hf.e_n_i[k]).abs() < 1e-12);
    }
}

#[test]
fn euler_321_round_trip_matches_rz_ry_rx_composition() {
    let cases = [
        (0.0, 0.0, 0.0),
        (3.5 * DEG, -2.1 * DEG, 1.8 * DEG),
        (-15.0 * DEG, 12.0 * DEG, -22.0 * DEG),
    ];
    for (r, p, y) in cases {
        let qx = quat_from_axis_angle(&[1.0, 0.0, 0.0], r);
        let qy = quat_from_axis_angle(&[0.0, 1.0, 0.0], p);
        let qz = quat_from_axis_angle(&[0.0, 0.0, 1.0], y);
        let q = quat_mul(&qz, &quat_mul(&qy, &qx));
        let e = quat_to_euler_321(&q);
        assert!((r - e.roll_rad).abs() < 1e-12);
        assert!((p - e.pitch_rad).abs() < 1e-12);
        assert!((y - e.yaw_rad).abs() < 1e-12);
    }
}

#[test]
fn sweep_tick_detects_ring_contact_at_subtick_fraction_without_false_hull_hit() {
    let motion = TargetMotion {
        orbital_dynamics: false,
        mean_motion_rad_s: 0.0,
        tumble_axis_h: [0.0, 0.0, 1.0],
        tumble_rate_rad_s: 0.0,
    };
    let tp = target_pose(&motion, 0, 0.0, DT);
    let g = &DEFAULT_GEOMETRY;
    let p_prev_d = [
        g.target_ring_in_d_m[0] - g.chaser_ring_body_m[0] - 0.001,
        0.02,
        -0.01,
    ];
    let p_next_d = [
        g.target_ring_in_d_m[0] - g.chaser_ring_body_m[0] + 0.001,
        0.02,
        -0.01,
    ];
    let v_d = [0.4, 0.0, 0.0];
    let prev = State {
        tick: 0,
        position: quat_rotate(&tp.attitude_d_to_i, &p_prev_d),
        velocity: quat_rotate(&tp.attitude_d_to_i, &v_d),
        attitude: tp.attitude_d_to_i,
        angular_velocity: [0.0; 3],
    };
    let next = State {
        tick: 1,
        position: quat_rotate(&tp.attitude_d_to_i, &p_next_d),
        velocity: quat_rotate(&tp.attitude_d_to_i, &v_d),
        attitude: tp.attitude_d_to_i,
        angular_velocity: [0.0; 3],
    };
    match sweep_tick(g, &prev, &next, &motion, DT) {
        SweepHit::RingContact { fraction } => {
            assert!(
                (fraction - 0.5).abs() < 1e-6,
                "expected fraction ~0.5, got {fraction}"
            );
        }
        other => panic!("expected RingContact, got {other:?}"),
    }
}

#[derive(Clone, Copy, Debug)]
struct PermissiveRule;

impl ContactRule for PermissiveRule {
    fn rule_id(&self) -> u64 {
        0xDEAD_BEEF_CAFE_0001
    }

    fn evaluate(&self, _sample: &ContactSample) -> ContactVerdict {
        ContactVerdict {
            passed: true,
            failed: FailedLimits::default(),
        }
    }
}

#[test]
fn replaceable_contact_rule_changes_config_hash() {
    let scenario = spacebench_dock::scenario::generate_scenario(Tier::Tier1, 0);
    // reason: generated scenario is always valid.
    let ep_default = Episode::with_rule(scenario, IdssRevFRule).expect("valid");
    // reason: generated scenario is always valid.
    let ep_custom = Episode::with_rule(scenario, PermissiveRule).expect("valid");
    assert_ne!(
        ep_default.hashes().config_hash,
        ep_custom.hashes().config_hash,
        "ContactRule::rule_id must commit into config_hash"
    );
}
