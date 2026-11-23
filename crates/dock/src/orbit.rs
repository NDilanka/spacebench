//! Circular-orbit Hill frame `H`, linearized Clohessy-Wiltshire relative
//! gravitational acceleration in inertial axes `I`, and target ephemeris.

use crate::frames::{
    quat_from_axis_angle, quat_mul, quat_normalize, quat_rotate, quat_rotate_inv, vec_add,
    vec_dot, vec_norm, vec_scale,
};
use spacebench_core::{Quat, Vec3};

/// Exact unit quaternion for nominal `R_HD0` mapping `D` vectors into `H`
/// with `(x_D, y_D, z_D) = (+T, +N, +R)`.
const Q_D_TO_H0: Quat = [0.5, 0.5, 0.5, 0.5];

/// PROVISIONAL circular-orbit mean motion `n` (rad/s) for an ISS-like orbit
/// (~408 to 420 km altitude).
pub const PROVISIONAL_ORBIT_MEAN_MOTION_RAD_S: f64 = 0.00113;

/// Instantaneous Hill frame `H = (R, T, N)` relative to inertial frame `I`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HillFrame {
    /// Quaternion rotating Hill-frame vectors into `I`.
    pub q_h_to_i: Quat,
    /// Hill angular velocity relative to `I`, expressed in `I` (rad/s): `[0, 0, n]`.
    pub omega_h_in_i: Vec3,
    /// Radial-out unit vector `e_R(t)` in `I`.
    pub e_r_i: Vec3,
    /// Along-track unit vector `e_T(t)` in `I`.
    pub e_t_i: Vec3,
    /// Orbit-normal unit vector `e_N(t)` in `I`.
    pub e_n_i: Vec3,
}

/// Prescribed target motion model for a scenario.
///
/// For Tiers 1 to 5, `orbital_dynamics` is `false` and `tumble_rate_rad_s` is
/// `0.0`. For Tier 6, `orbital_dynamics` is `true` and the target performs a
/// prescribed constant-axis rotation relative to the Hill frame `H` (not a
/// claim of free, torque-free ISS tumble).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetMotion {
    /// Whether linearized CW relative orbital acceleration is active.
    pub orbital_dynamics: bool,
    /// Circular-orbit mean motion `n` (rad/s); `0.0` when `orbital_dynamics` is false.
    pub mean_motion_rad_s: f64,
    /// Unit rotation axis of the prescribed target tumble in Hill frame `H`.
    pub tumble_axis_h: Vec3,
    /// Constant target tumble angular rate relative to `H` (rad/s).
    pub tumble_rate_rad_s: f64,
}

/// Instantaneous pose of the target station centre of mass and docking frame
/// `D` in inertial axes `I`. For all generated scenarios, the station CoM sits
/// at the reference orbit origin (`position_i = [0, 0, 0]`, `velocity_i = [0, 0, 0]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetPose {
    /// Station CoM position relative to the reference orbit origin in `I` (m).
    pub position_i: Vec3,
    /// Station CoM inertial velocity relative to the reference orbit origin in `I` (m/s).
    pub velocity_i: Vec3,
    /// Attitude rotating target docking frame `D` vectors into `I`.
    pub attitude_d_to_i: Quat,
    /// Angular velocity of `D` relative to `I`, expressed in `D` (rad/s).
    pub omega_d_in_d: Vec3,
}

/// Computes the circular-orbit Hill frame at stage time `(tick + stage_fraction) * dt`.
///
/// At `t = 0`, `e_R = [1, 0, 0]`, `e_T = [0, 1, 0]`, `e_N = [0, 0, 1]`.
pub fn hill_frame(mean_motion_rad_s: f64, tick: u64, stage_fraction: f64, dt: f64) -> HillFrame {
    let t = (tick as f64 + stage_fraction) * dt;
    let theta = mean_motion_rad_s * t;
    let c = libm::cos(theta);
    let s = libm::sin(theta);
    let half = 0.5 * theta;
    HillFrame {
        q_h_to_i: [libm::cos(half), 0.0, 0.0, libm::sin(half)],
        omega_h_in_i: [0.0, 0.0, mean_motion_rad_s],
        e_r_i: [c, s, 0.0],
        e_t_i: [-s, c, 0.0],
        e_n_i: [0.0, 0.0, 1.0],
    }
}

/// Linearized Clohessy-Wiltshire relative gravitational acceleration in `I`:
///
/// `a_env = n^2 * (3 * e_R(t) * (e_R(t) . r_I) - r_I)`
///
/// Transforming the resulting `(r_I, v_I)` into `H` reproduces the classical
/// CW equations `R'' = 3 n^2 R + 2 n T'`, `T'' = -2 n R'`, `N'' = -n^2 N`
/// without rotating `spacebench_core`'s inertial attitude representation.
/// Returns `[0.0; 3]` when `mean_motion_rad_s == 0.0`.
pub fn cw_inertial_accel(
    mean_motion_rad_s: f64,
    tick: u64,
    stage_fraction: f64,
    dt: f64,
    position_i: &Vec3,
) -> Vec3 {
    if mean_motion_rad_s == 0.0 {
        return [0.0; 3];
    }
    let hf = hill_frame(mean_motion_rad_s, tick, stage_fraction, dt);
    let dot = vec_dot(&hf.e_r_i, position_i);
    let n2 = mean_motion_rad_s * mean_motion_rad_s;
    [
        n2 * (3.0 * hf.e_r_i[0] * dot - position_i[0]),
        n2 * (3.0 * hf.e_r_i[1] * dot - position_i[1]),
        n2 * (3.0 * hf.e_r_i[2] * dot - position_i[2]),
    ]
}

/// Evaluates the target docking frame `D` pose and angular velocity at stage
/// time `t = (tick as f64 + stage_fraction) * dt`.
///
/// Frozen composition:
/// - Nominal `D -> H` rotation `R_HD0` maps `D` vectors into `H`, with columns
///   `(+T, +N, +R)` expressed in `H` (`[[0, 0, 1], [1, 0, 0], [0, 1, 0]]`),
///   so `(x_D, y_D, z_D) = (+T, +N, +R)`.
/// - `R_ID(t) = R_IH(t) * Rot(tumble_axis_h, tumble_rate_rad_s * t) * R_HD0`.
/// - `omega_D^D = R_ID(t)^T * (n * e_N^I + R_IH(t) * (tumble_axis_h * tumble_rate_rad_s))`.
pub fn target_pose(motion: &TargetMotion, tick: u64, stage_fraction: f64, dt: f64) -> TargetPose {
    let n = if motion.orbital_dynamics {
        motion.mean_motion_rad_s
    } else {
        0.0
    };
    let t = (tick as f64 + stage_fraction) * dt;
    let hf = hill_frame(n, tick, stage_fraction, dt);

    let axis_norm = vec_norm(&motion.tumble_axis_h);
    let (q_tumble_h, omega_tumble_h) =
        if motion.tumble_rate_rad_s == 0.0 || axis_norm == 0.0 || !axis_norm.is_finite() {
            ([1.0, 0.0, 0.0, 0.0], [0.0; 3])
        } else {
            let unit_axis = vec_scale(&motion.tumble_axis_h, 1.0 / axis_norm);
            (
                quat_from_axis_angle(&unit_axis, motion.tumble_rate_rad_s * t),
                vec_scale(&unit_axis, motion.tumble_rate_rad_s),
            )
        };

    let q_d_to_h = quat_mul(&q_tumble_h, &Q_D_TO_H0);
    let attitude_d_to_i = quat_normalize(&quat_mul(&hf.q_h_to_i, &q_d_to_h));
    let omega_d_in_i = vec_add(&hf.omega_h_in_i, &quat_rotate(&hf.q_h_to_i, &omega_tumble_h));
    let omega_d_in_d = quat_rotate_inv(&attitude_d_to_i, &omega_d_in_i);

    TargetPose {
        position_i: [0.0; 3],
        velocity_i: [0.0; 3],
        attitude_d_to_i,
        omega_d_in_d,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacebench_core::{DT, PLACEHOLDER_VEHICLE, State, Wrench, step_with_env};

    fn close(a: f64, b: f64, tol: f64) {
        assert!(
            (a - b).abs() <= tol,
            "expected {a} to be within {tol} of {b}"
        );
    }

    #[test]
    fn nominal_d_to_h_maps_axes_to_t_n_r() {
        let motion = TargetMotion {
            orbital_dynamics: false,
            mean_motion_rad_s: 0.0,
            tumble_axis_h: [0.0, 0.0, 1.0],
            tumble_rate_rad_s: 0.0,
        };
        let tp = target_pose(&motion, 0, 0.0, DT);
        // At t = 0, H == I, so D axes in I are x_D = +T = [0,1,0], y_D = +N = [0,0,1], z_D = +R = [1,0,0].
        let xd = quat_rotate(&tp.attitude_d_to_i, &[1.0, 0.0, 0.0]);
        let yd = quat_rotate(&tp.attitude_d_to_i, &[0.0, 1.0, 0.0]);
        let zd = quat_rotate(&tp.attitude_d_to_i, &[0.0, 0.0, 1.0]);
        close(xd[1], 1.0, 1e-15);
        close(yd[2], 1.0, 1e-15);
        close(zd[0], 1.0, 1e-15);
    }

    /// Closed-form CW free-drift solution in Hill frame H:
    /// For initial Hill state R(0) = R0, T(0) = T0, N(0) = N0, R'(0) = vR, T'(0) = vT, N'(0) = vN:
    /// R(t) = (4 - 3 cos nt) R0 + (sin nt / n) vR + (2/n)(1 - cos nt) vT
    /// T(t) = 6(sin nt - nt) R0 + T0 - (2/n)(1 - cos nt) vR + (1/n)(4 sin nt - 3 nt) vT
    /// N(t) = N0 cos nt + (vN / n) sin nt
    #[test]
    fn inertial_cw_accel_matches_closed_form_hill_solution() {
        let n = PROVISIONAL_ORBIT_MEAN_MOTION_RAD_S;
        let r0 = 15.0_f64;
        let t0 = -250.0_f64;
        let n0 = 8.0_f64;
        let vr0 = 0.05_f64;
        let vt0 = -0.02_f64;
        let vn0 = -0.03_f64;

        // At t = 0, H == I and omega_H = [0, 0, n], so v_I = v_H + omega_H x r_H.
        let mut state = State {
            tick: 0,
            position: [r0, t0, n0],
            velocity: [vr0 - n * t0, vt0 + n * r0, vn0],
            attitude: [1.0, 0.0, 0.0, 0.0],
            angular_velocity: [0.0; 3],
        };
        let zero = Wrench {
            force: [0.0; 3],
            torque: [0.0; 3],
        };
        let ticks = 4000_u64; // 20 s
        for _ in 0..ticks {
            state = step_with_env(&PLACEHOLDER_VEHICLE, &state, &zero, DT, |tick, frac, x, _| {
                cw_inertial_accel(n, tick, frac, DT, x)
            });
        }
        let t = (ticks as f64) * DT;
        let hf = hill_frame(n, ticks, 0.0, DT);
        let r_h = quat_rotate_inv(&hf.q_h_to_i, &state.position);

        let nt = n * t;
        let c = libm::cos(nt);
        let s = libm::sin(nt);
        let r_exact = (4.0 - 3.0 * c) * r0 + (s / n) * vr0 + (2.0 / n) * (1.0 - c) * vt0;
        let t_exact = 6.0 * (s - nt) * r0 + t0 - (2.0 / n) * (1.0 - c) * vr0
            + (1.0 / n) * (4.0 * s - 3.0 * nt) * vt0;
        let n_exact = n0 * c + (vn0 / n) * s;

        close(r_h[0], r_exact, 1e-6);
        close(r_h[1], t_exact, 1e-6);
        close(r_h[2], n_exact, 1e-6);
    }
}
