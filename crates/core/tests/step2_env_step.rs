use spacebench_core::{
    DT, ESTIMATE_INERTIA_KG_M2, ESTIMATE_MASS_KG, FNV_OFFSET, PLACEHOLDER_THRUSTERS,
    PLACEHOLDER_VEHICLE, State, Vec3, Wrench, hash_state, step, step_with_env, thruster_wrench,
};

fn vec_norm(v: &Vec3) -> f64 {
    libm::sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
}

fn vec_sub(a: &Vec3, b: &Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[test]
fn step_with_env_zero_accel_matches_step_rotation_exactly_and_translation_to_order() {
    let mut s_step = State {
        tick: 7,
        position: [12.5, -43.25, 8.75],
        velocity: [-0.3, 0.45, -0.12],
        attitude: [0.8, 0.36, -0.48, 0.0],
        angular_velocity: [0.05, -0.08, 0.03],
    };
    let mut s_env = s_step;

    // With zero force, both integrators perform pure inertial drift + identical RK4 rotation.
    let zero_force_torque = Wrench {
        force: [0.0; 3],
        torque: [800.0, -400.0, 200.0],
    };
    let a0 = step(&PLACEHOLDER_VEHICLE, &s_step, &zero_force_torque, DT);
    let b0 = step_with_env(
        &PLACEHOLDER_VEHICLE,
        &s_env,
        &zero_force_torque,
        DT,
        |_, _, _, _| [0.0; 3],
    );
    assert_eq!(a0, b0);
    assert_eq!(hash_state(FNV_OFFSET, &a0), hash_state(FNV_OFFSET, &b0));

    // Under rotating body-fixed thrust, RK4 rotation is bit-identical while Simpson-based
    // translation (`step`) and explicit midpoint RK2 (`step_with_env`) agree to local O(dt^3)
    // (O(dt^2) accumulated over fixed integration time).
    for i in 0..200_u32 {
        let mask = (i.wrapping_mul(2654435761) >> 16) & 0xFFFF;
        let w = thruster_wrench(&PLACEHOLDER_THRUSTERS, mask);
        s_step = step(&PLACEHOLDER_VEHICLE, &s_step, &w, DT);
        s_env = step_with_env(&PLACEHOLDER_VEHICLE, &s_env, &w, DT, |_, _, _, _| [0.0; 3]);
        assert_eq!(s_step.tick, s_env.tick);
        assert_eq!(s_step.attitude, s_env.attitude, "attitude mismatch at step {i}");
        assert_eq!(
            s_step.angular_velocity, s_env.angular_velocity,
            "rate mismatch at step {i}"
        );
    }
    let pos_diff = vec_norm(&vec_sub(&s_step.position, &s_env.position));
    let vel_diff = vec_norm(&vec_sub(&s_step.velocity, &s_env.velocity));
    assert!(pos_diff < 1e-7, "pos diff too large: {pos_diff}");
    assert!(vel_diff < 1e-7, "vel diff too large: {vel_diff}");
}

#[test]
fn step_with_env_preserves_rotation_bit_for_bit_under_large_env_accel() {
    let init = State {
        tick: 42,
        position: [100.0, -50.0, 25.0],
        velocity: [0.4, -0.2, 0.1],
        attitude: [0.5, 0.5, -0.5, 0.5],
        angular_velocity: [0.12, -0.07, 0.09],
    };
    let w = Wrench {
        force: [400.0, -400.0, 0.0],
        torque: [800.0, -400.0, 600.0],
    };
    let a = step(&PLACEHOLDER_VEHICLE, &init, &w, DT);
    let b = step_with_env(&PLACEHOLDER_VEHICLE, &init, &w, DT, |tick, frac, pos, vel| {
        let t = (tick as f64 + frac) * DT;
        [
            -0.01 * pos[0] + 0.02 * vel[1] + 0.5 * libm::cos(t),
            -0.01 * pos[1] - 0.02 * vel[0] + 0.5 * libm::sin(t),
            -0.03 * pos[2],
        ]
    });
    assert_eq!(a.attitude, b.attitude);
    assert_eq!(a.angular_velocity, b.angular_velocity);
    assert_eq!(a.tick, b.tick);
}

#[test]
fn step_with_env_stage_arguments_are_exact_and_non_autonomous_converges_second_order() {
    let omega = 0.7_f64;
    let total_t = 4.0_f64;

    // Exact solution for x'' = cos(omega * t), y'' = sin(omega * t) from rest:
    // x(t) = (1 - cos(omega*t)) / omega^2
    // y(t) = (omega*t - sin(omega*t)) / omega^2
    let exact_pos = [
        (1.0 - libm::cos(omega * total_t)) / (omega * omega),
        (omega * total_t - libm::sin(omega * total_t)) / (omega * omega),
        0.0,
    ];

    let mut errs = [0.0_f64; 3];
    for (idx, &dt) in [0.1_f64, 0.05, 0.025].iter().enumerate() {
        let steps = libm::round(total_t / dt) as u64;
        let mut s = State {
            tick: 0,
            position: [0.0; 3],
            velocity: [0.0; 3],
            attitude: [1.0, 0.0, 0.0, 0.0],
            angular_velocity: [0.0; 3],
        };
        let zero = Wrench {
            force: [0.0; 3],
            torque: [0.0; 3],
        };
        for expected_tick in 0..steps {
            let mut seen = [f64::NAN; 2];
            let mut count = 0_usize;
            s = step_with_env(&PLACEHOLDER_VEHICLE, &s, &zero, dt, |tick, frac, _, _| {
                assert_eq!(tick, expected_tick);
                seen[count] = frac;
                count += 1;
                let t = (tick as f64 + frac) * dt;
                [libm::cos(omega * t), libm::sin(omega * t), 0.0]
            });
            assert_eq!(count, 2);
            assert_eq!(seen[0], 0.0);
            assert_eq!(seen[1], 0.5);
        }
        errs[idx] = vec_norm(&vec_sub(&s.position, &exact_pos));
    }
    let r1 = errs[0] / errs[1];
    let r2 = errs[1] / errs[2];
    assert!(r1 > 3.8 && r1 < 4.3, "expected ~4x error drop, got {r1}");
    assert!(r2 > 3.8 && r2 < 4.3, "expected ~4x error drop, got {r2}");
}

#[test]
fn step_with_env_inertial_cw_gravity_matches_closed_form_hill_solution() {
    // Independent check of inertial CW acceleration a_I = n^2 (3 (e_R . r) e_R - r)
    // against classical closed-form Clohessy-Wiltshire equations in Hill frame (R, T, N).
    let n = 0.00113_f64;
    let r0 = 15.0_f64;
    let t0 = -200.0_f64;
    let n0 = 10.0_f64;
    let vr0 = 0.05_f64;
    let vt0 = -0.02_f64;
    let vn0 = -0.03_f64;

    // At t = 0, H coincides with I: e_R = (1,0,0), e_T = (0,1,0), e_N = (0,0,1),
    // and v_I = v_H + omega_H x r_H = (vr0 - n*t0, vt0 + n*r0, vn0).
    let mut s = State {
        tick: 0,
        position: [r0, t0, n0],
        velocity: [vr0 - n * t0, vt0 + n * r0, vn0],
        attitude: [1.0, 0.0, 0.0, 0.0],
        angular_velocity: [0.0; 3],
    };
    let veh = spacebench_core::Vehicle {
        mass: ESTIMATE_MASS_KG,
        inertia: ESTIMATE_INERTIA_KG_M2,
        thrusters: &[],
    };
    let zero = Wrench {
        force: [0.0; 3],
        torque: [0.0; 3],
    };

    let dt = 0.25_f64;
    let steps = 2_400_u64; // 600 s
    for _ in 0..steps {
        s = step_with_env(&veh, &s, &zero, dt, |tick, frac, pos, _vel| {
            let theta = n * (tick as f64 + frac) * dt;
            let er = [libm::cos(theta), libm::sin(theta), 0.0];
            let dot = er[0] * pos[0] + er[1] * pos[1];
            let n2 = n * n;
            [
                n2 * (3.0 * er[0] * dot - pos[0]),
                n2 * (3.0 * er[1] * dot - pos[1]),
                -n2 * pos[2],
            ]
        });
    }

    let t = (steps as f64) * dt;
    let nt = n * t;
    let c = libm::cos(nt);
    let sn = libm::sin(nt);

    // Closed-form CW in Hill frame (R, T, N):
    let r_exact = (4.0 - 3.0 * c) * r0 + (sn / n) * vr0 + (2.0 / n) * (1.0 - c) * vt0;
    let t_exact = 6.0 * (sn - nt) * r0
        + t0
        - (2.0 / n) * (1.0 - c) * vr0
        + ((4.0 * sn - 3.0 * nt) / n) * vt0;
    let n_exact = n0 * c + (vn0 / n) * sn;

    // Rotate numerical inertial position back into Hill frame at time t:
    let r_num = c * s.position[0] + sn * s.position[1];
    let t_num = -sn * s.position[0] + c * s.position[1];
    let n_num = s.position[2];

    let err = vec_norm(&[r_num - r_exact, t_num - t_exact, n_num - n_exact]);
    assert!(
        err < 1e-4,
        "CW closed-form mismatch after 600 s: err={err} m"
    );
}
