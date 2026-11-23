//! Circular-orbit Hill frame `H`, linearized Clohessy-Wiltshire relative
//! gravitational acceleration in inertial axes `I`, and target ephemeris.

use spacebench_core::{Quat, Vec3};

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
    let _ = (mean_motion_rad_s, tick, stage_fraction, dt);
    todo!("order 2.2: implement hill_frame")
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
    let _ = (mean_motion_rad_s, tick, stage_fraction, dt, position_i);
    todo!("order 2.2: implement cw_inertial_accel")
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
    let _ = (motion, tick, stage_fraction, dt);
    todo!("order 2.2: implement target_pose")
}
