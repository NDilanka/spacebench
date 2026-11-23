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
    let _ = (a, b);
    todo!("order 2.2: implement quat_mul")
}

/// Quaternion conjugate `[w, -x, -y, -z]`.
pub fn quat_conj(q: &Quat) -> Quat {
    let _ = q;
    todo!("order 2.2: implement quat_conj")
}

/// Rotates vector `v` by unit quaternion `q`: `q * (0, v) * conj(q)`.
pub fn quat_rotate(q: &Quat, v: &Vec3) -> Vec3 {
    let _ = (q, v);
    todo!("order 2.2: implement quat_rotate")
}

/// Inverse rotation of `v` by unit quaternion `q`: `conj(q) * (0, v) * q`.
pub fn quat_rotate_inv(q: &Quat, v: &Vec3) -> Vec3 {
    let _ = (q, v);
    todo!("order 2.2: implement quat_rotate_inv")
}

/// Unit quaternion representing a rotation of `angle_rad` about unit `axis`.
pub fn quat_from_axis_angle(axis: &Vec3, angle_rad: f64) -> Quat {
    let _ = (axis, angle_rad);
    todo!("order 2.2: implement quat_from_axis_angle")
}

/// Extracts intrinsic 3-2-1 (yaw-pitch-roll) Euler angles from `q` (body to `D`).
pub fn quat_to_euler_321(q: &Quat) -> Euler321 {
    let _ = q;
    todo!("order 2.2: implement quat_to_euler_321")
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
    let _ = (
        chaser_state,
        chaser_ring_body_m,
        target_pose,
        target_ring_in_d_m,
    );
    todo!("order 2.2: implement relative_ring_kinematics")
}
