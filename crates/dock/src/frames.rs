//! Frame transforms, quaternion algebra (`libm`-backed), 3-2-1 Euler angles,
//! and moving-port relative kinematics between frames `I`, `H`, and `D`.

use crate::orbit::TargetPose;
use spacebench_core::{Quat, State, Vec3};

/// Intrinsic 3-2-1 (yaw `Z`, pitch `Y`, roll `X`) attitude angles in radians
/// of the active docking frame relative to the passive docking frame `D`,
/// defined by `R_rel = R_z(yaw) * R_y(pitch) * R_x(roll)` where `R_rel`
/// maps chaser body vectors into `D`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Euler321 {
    /// Roll about body `x` (radians).
    pub roll_rad: f64,
    /// Pitch about intermediate `y` (radians).
    pub pitch_rad: f64,
    /// Yaw about `D` `z` (radians).
    pub yaw_rad: f64,
}

/// Instantaneous true relative kinematics of the active chaser ring with
/// respect to the passive target docking frame `D`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RelativeKinematics {
    /// Active-minus-passive ring displacement in `D`: `d = R_ID^T (p_A - p_P)` (m).
    /// Range along the docking axis is `-d_ring_d[0]`.
    pub d_ring_d: Vec3,
    /// Rotating-frame derivative `u = R_ID^T (v_A - v_P) - omega_D^D x d` (m/s).
    /// Closing speed is `+u_ring_d[0]`.
    pub u_ring_d: Vec3,
    /// Relative attitude quaternion rotating chaser body vectors into `D`:
    /// `q_rel = conj(q_D_to_I) * q_B_to_I`.
    pub q_rel_body_to_d: Quat,
    /// Chaser angular velocity relative to `D`, expressed in chaser body
    /// components (rad/s): `w_rel_B = w_B - R_rel^T * w_D^D`.
    pub omega_rel_body: Vec3,
    /// Chaser angular velocity relative to `D`, expressed in `D` components
    /// (rad/s): `w_rel_D = R_rel * w_rel_B`. Used for contact scoring.
    pub omega_rel_d: Vec3,
    /// Target docking frame angular velocity relative to `I`, expressed in `D` (rad/s).
    pub omega_d_in_d: Vec3,
    /// Resultant lateral velocity `[v_y, v_z]` in `D` evaluated at the chaser
    /// centre of mass (m/s) via `r_D = R_rel * r_ring_B`,
    /// `u_CG^D = u_ring_d - omega_rel_d x r_D` (IDSS Rev F Note 1).
    pub cg_lateral_velocity_d: [f64; 2],
}

/// Hamilton quaternion product `a * b` (scalar first `[w, x, y, z]`).
pub fn quat_mul(a: &Quat, b: &Quat) -> Quat {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

/// Quaternion conjugate `[w, -x, -y, -z]`.
pub fn quat_conj(q: &Quat) -> Quat {
    [q[0], -q[1], -q[2], -q[3]]
}

/// Rotates vector `v` by unit quaternion `q`: `q * (0, v) * conj(q)`.
pub fn quat_rotate(q: &Quat, v: &Vec3) -> Vec3 {
    let pure = [0.0, v[0], v[1], v[2]];
    let rotated = quat_mul(&quat_mul(q, &pure), &quat_conj(q));
    [rotated[1], rotated[2], rotated[3]]
}

/// Inverse rotation of `v` by unit quaternion `q`: `conj(q) * (0, v) * q`.
pub fn quat_rotate_inv(q: &Quat, v: &Vec3) -> Vec3 {
    quat_rotate(&quat_conj(q), v)
}

/// Unit quaternion representing a rotation of `angle_rad` about unit `axis`.
pub fn quat_from_axis_angle(axis: &Vec3, angle_rad: f64) -> Quat {
    let norm = libm::sqrt(axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]);
    if norm == 0.0 || !norm.is_finite() {
        return [1.0, 0.0, 0.0, 0.0];
    }
    let half = 0.5 * angle_rad;
    let s = libm::sin(half) / norm;
    [libm::cos(half), axis[0] * s, axis[1] * s, axis[2] * s]
}

/// Extracts intrinsic 3-2-1 (yaw-pitch-roll) Euler angles from `q` (body to `D`).
pub fn quat_to_euler_321(q: &Quat) -> Euler321 {
    let qn = quat_normalize(q);
    let [w, x, y, z] = qn;
    let sin_pitch = (2.0 * (w * y - x * z)).clamp(-1.0, 1.0);
    let pitch_rad = libm::asin(sin_pitch);
    if sin_pitch.abs() >= 1.0 - 1e-12 {
        // Gimbal lock fallback: set roll = 0 and solve yaw from R_01, R_11.
        let r01 = 2.0 * (x * y - w * z);
        let r11 = 1.0 - 2.0 * (x * x + z * z);
        return Euler321 {
            roll_rad: 0.0,
            pitch_rad,
            yaw_rad: libm::atan2(-r01, r11),
        };
    }
    let roll_rad = libm::atan2(2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y));
    let yaw_rad = libm::atan2(2.0 * (x * y + w * z), 1.0 - 2.0 * (y * y + z * z));
    Euler321 {
        roll_rad,
        pitch_rad,
        yaw_rad,
    }
}

/// Computes exact moving-port relative kinematics between chaser and target.
///
/// With `p_A = p_chaser + R_IB r_ring_B`, `v_A = v_chaser + R_IB (w_B x r_ring_B)`,
/// `p_P = p_target + R_ID r_ring_D`, and `v_P = v_target + R_ID (w_D^D x r_ring_D)`:
///
/// - `d = R_ID^T (p_A - p_P)`
/// - `u = R_ID^T (v_A - v_P) - w_D^D x d`
///
/// Two ports rigidly co-rotating at fixed separation yield `u = [0, 0, 0]` and
/// `omega_rel_body = [0, 0, 0]` even when both lever arms are non-zero.
pub fn relative_ring_kinematics(
    chaser_state: &State,
    chaser_ring_body_m: &Vec3,
    target_pose: &TargetPose,
    target_ring_in_d_m: &Vec3,
) -> RelativeKinematics {
    let q_b = quat_normalize(&chaser_state.attitude);
    let q_d = quat_normalize(&target_pose.attitude_d_to_i);

    let p_a = vec_add(
        &chaser_state.position,
        &quat_rotate(&q_b, chaser_ring_body_m),
    );
    let v_a = vec_add(
        &chaser_state.velocity,
        &quat_rotate(
            &q_b,
            &vec_cross(&chaser_state.angular_velocity, chaser_ring_body_m),
        ),
    );

    let p_p = vec_add(
        &target_pose.position_i,
        &quat_rotate(&q_d, target_ring_in_d_m),
    );
    let v_p = vec_add(
        &target_pose.velocity_i,
        &quat_rotate(
            &q_d,
            &vec_cross(&target_pose.omega_d_in_d, target_ring_in_d_m),
        ),
    );

    let d_ring_d = quat_rotate_inv(&q_d, &vec_sub(&p_a, &p_p));
    let u_ring_d = vec_sub(
        &quat_rotate_inv(&q_d, &vec_sub(&v_a, &v_p)),
        &vec_cross(&target_pose.omega_d_in_d, &d_ring_d),
    );

    let q_rel_body_to_d = quat_normalize(&quat_mul(&quat_conj(&q_d), &q_b));
    let omega_d_in_body = quat_rotate_inv(&q_rel_body_to_d, &target_pose.omega_d_in_d);
    let omega_rel_body = vec_sub(&chaser_state.angular_velocity, &omega_d_in_body);
    let omega_rel_d = quat_rotate(&q_rel_body_to_d, &omega_rel_body);

    let r_d = quat_rotate(&q_rel_body_to_d, chaser_ring_body_m);
    let u_cg_d = vec_sub(&u_ring_d, &vec_cross(&omega_rel_d, &r_d));

    RelativeKinematics {
        d_ring_d,
        u_ring_d,
        q_rel_body_to_d,
        omega_rel_body,
        omega_rel_d,
        omega_d_in_d: target_pose.omega_d_in_d,
        cg_lateral_velocity_d: [u_cg_d[1], u_cg_d[2]],
    }
}

pub(crate) fn quat_normalize(q: &Quat) -> Quat {
    let n = libm::sqrt(q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]);
    if n == 0.0 || !n.is_finite() {
        return [1.0, 0.0, 0.0, 0.0];
    }
    [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
}

pub(crate) fn vec_add(a: &Vec3, b: &Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn vec_sub(a: &Vec3, b: &Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn vec_scale(v: &Vec3, s: f64) -> Vec3 {
    [v[0] * s, v[1] * s, v[2] * s]
}

pub(crate) fn vec_dot(a: &Vec3, b: &Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn vec_cross(a: &Vec3, b: &Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn vec_norm(v: &Vec3) -> f64 {
    libm::sqrt(vec_dot(v, v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{ESTIMATE_CHASER_RING_BODY_M, ESTIMATE_TARGET_RING_IN_D_M};
    use crate::orbit::{PROVISIONAL_ORBIT_MEAN_MOTION_RAD_S, TargetMotion, target_pose};
    use spacebench_core::DT;

    fn close(a: f64, b: f64, tol: f64) {
        assert!(
            (a - b).abs() <= tol,
            "expected {a} to be within {tol} of {b}"
        );
    }

    #[test]
    fn euler_321_matches_rz_ry_rx_composition() {
        let roll = 0.21_f64;
        let pitch = -0.35_f64;
        let yaw = 0.48_f64;
        let qx = quat_from_axis_angle(&[1.0, 0.0, 0.0], roll);
        let qy = quat_from_axis_angle(&[0.0, 1.0, 0.0], pitch);
        let qz = quat_from_axis_angle(&[0.0, 0.0, 1.0], yaw);
        let q = quat_mul(&qz, &quat_mul(&qy, &qx));
        let e = quat_to_euler_321(&q);
        close(e.roll_rad, roll, 1e-13);
        close(e.pitch_rad, pitch, 1e-13);
        close(e.yaw_rad, yaw, 1e-13);
    }

    #[test]
    fn rigid_corotation_with_lever_arms_gives_zero_relative_velocity() {
        let motion = TargetMotion {
            orbital_dynamics: true,
            mean_motion_rad_s: PROVISIONAL_ORBIT_MEAN_MOTION_RAD_S,
            tumble_axis_h: [0.6, 0.8, 0.0],
            tumble_rate_rad_s: 0.015,
        };
        let tp = target_pose(&motion, 1234, 0.5, DT);
        let d_fixed = [-25.0, 0.4, -0.3];
        let q_rel = quat_from_axis_angle(&[0.0, 0.0, 1.0], 0.05);
        let q_b = quat_mul(&tp.attitude_d_to_i, &q_rel);
        let r_chaser_d = quat_rotate(&q_rel, &ESTIMATE_CHASER_RING_BODY_M);
        let com_in_d = vec_sub(&vec_add(&ESTIMATE_TARGET_RING_IN_D_M, &d_fixed), &r_chaser_d);
        let pos_i = vec_add(&tp.position_i, &quat_rotate(&tp.attitude_d_to_i, &com_in_d));
        let vel_i = vec_add(
            &tp.velocity_i,
            &quat_rotate(
                &tp.attitude_d_to_i,
                &vec_cross(&tp.omega_d_in_d, &com_in_d),
            ),
        );
        let omega_b = quat_rotate_inv(&q_rel, &tp.omega_d_in_d);
        let chaser = State {
            tick: 1234,
            position: pos_i,
            velocity: vel_i,
            attitude: q_b,
            angular_velocity: omega_b,
        };
        let kin = relative_ring_kinematics(
            &chaser,
            &ESTIMATE_CHASER_RING_BODY_M,
            &tp,
            &ESTIMATE_TARGET_RING_IN_D_M,
        );
        for k in 0..3 {
            close(kin.d_ring_d[k], d_fixed[k], 1e-12);
            close(kin.u_ring_d[k], 0.0, 1e-12);
            close(kin.omega_rel_body[k], 0.0, 1e-12);
            close(kin.omega_rel_d[k], 0.0, 1e-12);
        }
        close(kin.cg_lateral_velocity_d[0], 0.0, 1e-12);
        close(kin.cg_lateral_velocity_d[1], 0.0, 1e-12);
    }

    #[test]
    fn cg_lateral_velocity_shifts_by_omega_cross_r_d() {
        let tp = TargetPose {
            position_i: [0.0; 3],
            velocity_i: [0.0; 3],
            attitude_d_to_i: [1.0, 0.0, 0.0, 0.0],
            omega_d_in_d: [0.0; 3],
        };
        // Yaw rate +0.20 deg/s about +z with ring at +4 m along +x produces
        // ring lateral velocity u_y = +w_z * 4 m while CG lateral velocity is 0.
        let wz = 0.20_f64.to_radians();
        let chaser = State {
            tick: 0,
            position: [-9.0, 0.0, 0.0],
            velocity: [0.08, 0.0, 0.0],
            attitude: [1.0, 0.0, 0.0, 0.0],
            angular_velocity: [0.0, 0.0, wz],
        };
        let kin = relative_ring_kinematics(
            &chaser,
            &ESTIMATE_CHASER_RING_BODY_M,
            &tp,
            &ESTIMATE_TARGET_RING_IN_D_M,
        );
        close(kin.u_ring_d[0], 0.08, 1e-14);
        close(kin.u_ring_d[1], wz * 4.0, 1e-14);
        close(kin.cg_lateral_velocity_d[0], 0.0, 1e-14);
        close(kin.cg_lateral_velocity_d[1], 0.0, 1e-14);
    }
}
