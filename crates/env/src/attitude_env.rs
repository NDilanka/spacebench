//! Gravity-gradient torque and As-Flown Nominal ISS Torque Equilibrium Attitude
//! (TEA) with bounded CMG micro-motion.

use crate::math::{
    mat_vec, quat_from_axis_angle, quat_from_basis, quat_mul, quat_normalize, quat_rotate_inv,
    vec_cross, vec_dot, vec_norm, vec_norm_sq, vec_normalize,
};
use spacebench_core::{Mat3, Quat, Vec3};

/// Exact first-order gravity-gradient torque in the spacecraft body frame (N m):
///
/// `tau_gg = (3 * mu / |r|^3) * (u_r_body x (I * u_r_body))`
///
/// where `u_r_body = R_BI * (r_eci / |r_eci|)` is the Earth-to-spacecraft radial
/// unit vector expressed in the body frame and `q_body_to_eci` rotates body
/// vectors into ECI.
///
/// Sign check: if `I_xx < I_yy = I_zz` and body `+x` is rotated by a small
/// positive angle `theta` about `+z` from radial `e_r`, then
/// `u_r_body = [cos theta, -sin theta, 0]`, giving
/// `tau_z = -3*(mu/r^3)*(I_yy - I_xx)*sin(theta)*cos(theta)`, which restores
/// the minimum-inertia axis toward the local vertical with small-angle
/// libration frequency `omega = sqrt(3 * (mu/r^3) * (I_yy - I_xx) / I_zz)`.
pub fn gravity_gradient_torque_body(
    r_eci: &Vec3,
    q_body_to_eci: &Quat,
    inertia_body: &Mat3,
    mu: f64,
) -> Vec3 {
    let r2 = vec_norm_sq(r_eci);
    let r = libm::sqrt(r2);
    let u_r_eci = [r_eci[0] / r, r_eci[1] / r, r_eci[2] / r];
    let u_r_body = quat_rotate_inv(q_body_to_eci, &u_r_eci);
    let i_ur = mat_vec(inertia_body, &u_r_body);
    let cross = vec_cross(&u_r_body, &i_ur);
    let coeff = 3.0 * mu / (r2 * r);
    [coeff * cross[0], coeff * cross[1], coeff * cross[2]]
}

/// Instantaneous LVLH / Hill frame `(e_R, e_T, e_N)` derived from an arbitrary
/// (possibly eccentric / J2-perturbed) target ECI state `(r_t, v_t)`.
///
/// Conventions match SpaceBench Dock (`R` radial-out, `N` orbit normal
/// `r x v / |r x v|`, `T = N x R` completing right-handed triad `(R, T, N)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LvlhFrame {
    /// Radial-out unit vector `e_R` in ECI.
    pub e_r: Vec3,
    /// Along-track unit vector `e_T = e_N x e_R` in ECI.
    pub e_t: Vec3,
    /// Orbit-normal unit vector `e_N = normalize(r x v)` in ECI.
    pub e_n: Vec3,
    /// Quaternion rotating LVLH `(R, T, N)` vectors into ECI.
    pub q_lvlh_to_eci: Quat,
    /// Instantaneous orbital frame angular velocity in ECI (rad/s):
    /// `omega_lvlh = (r x v) / |r|^2`.
    pub omega_lvlh_eci: Vec3,
}

/// Computes instantaneous LVLH frame from target ECI position and velocity
/// (planar orbit approximation: `omega_lvlh = h / |r|^2`).
pub fn lvlh_from_eci(r_target: &Vec3, v_target: &Vec3) -> LvlhFrame {
    lvlh_from_eci_with_accel(r_target, v_target, &[0.0, 0.0, 0.0])
}

/// Computes exact instantaneous LVLH frame and angular velocity including
/// out-of-plane orbital plane precession under perturbing acceleration `a_target`:
///
/// `omega_lvlh = (h / |r|^2) + ((|r| / |h|) * (a_target · e_N)) * e_R`.
pub fn lvlh_from_eci_with_accel(
    r_target: &Vec3,
    v_target: &Vec3,
    a_target_eci: &Vec3,
) -> LvlhFrame {
    let r2 = vec_norm_sq(r_target);
    let r_mag = libm::sqrt(r2);
    let e_r = vec_normalize(r_target);
    let h_vec = vec_cross(r_target, v_target);
    let h_mag = vec_norm(&h_vec);
    let e_n = vec_normalize(&h_vec);
    let e_t = vec_normalize(&vec_cross(&e_n, &e_r));
    let q_lvlh_to_eci = quat_from_basis(&e_r, &e_t, &e_n);
    let a_n = vec_dot(a_target_eci, &e_n);
    let omega_r = if h_mag > 0.0 {
        (r_mag / h_mag) * a_n
    } else {
        0.0
    };
    let omega_lvlh_eci = [
        h_vec[0] / r2 + omega_r * e_r[0],
        h_vec[1] / r2 + omega_r * e_r[1],
        h_vec[2] / r2 + omega_r * e_r[2],
    ];
    LvlhFrame {
        e_r,
        e_t,
        e_n,
        q_lvlh_to_eci,
        omega_lvlh_eci,
    }
}

/// As-Flown Nominal ISS Torque Equilibrium Attitude (TEA) and bounded CMG
/// micro-motion model.
///
/// # Provenance
/// - TEA concept and ISS bias magnitudes (~1-4 deg yaw/pitch, ~0.5-1 deg roll):
///   `PRIMARY-SOURCED` context from NASA NTRS 19940019976 (Space Station
///   Freedom / ISS TEA attitude control); specific nominal bias angles and
///   bounded CMG jitter amplitudes (`~0.05 deg`, `< 0.002 deg/s`) are tagged
///   `ESTIMATE`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IssTeaConfig {
    /// Steady TEA yaw bias about LVLH nadir/radial axis (rad). `ESTIMATE`.
    pub tea_yaw_rad: f64,
    /// Steady TEA pitch bias about LVLH orbit-normal axis (rad). `ESTIMATE`.
    pub tea_pitch_rad: f64,
    /// Steady TEA roll bias about LVLH along-track axis (rad). `ESTIMATE`.
    pub tea_roll_rad: f64,
    /// Bounded CMG micro-motion amplitude per axis `[roll, pitch, yaw]` (rad). `ESTIMATE`.
    pub cmg_amp_rad: [f64; 3],
    /// CMG micro-motion angular frequencies `[roll, pitch, yaw]` (rad/s). `ESTIMATE`.
    pub cmg_freq_rad_s: [f64; 3],
    /// Initial phases `[roll, pitch, yaw]` (rad). `ESTIMATE`.
    pub cmg_phase_rad: [f64; 3],
}

impl IssTeaConfig {
    /// Nominal As-Flown ISS TEA configuration (`ESTIMATE` within public NASA
    /// ISS TEA ranges: yaw `-1.5 deg`, pitch `+2.0 deg`, roll `-0.5 deg`,
    /// bounded CMG micro-motion `<= 0.05 deg`, rate `<= 0.0015 deg/s`).
    pub const NOMINAL_AS_FLOWN: Self = {
        let d2r = core::f64::consts::PI / 180.0;
        Self {
            tea_yaw_rad: -1.5 * d2r,
            tea_pitch_rad: 2.0 * d2r,
            tea_roll_rad: -0.5 * d2r,
            cmg_amp_rad: [0.03 * d2r, 0.05 * d2r, 0.04 * d2r],
            // Periods ~120 s, ~180 s, ~240 s -> peak rates ~0.0015 deg/s.
            cmg_freq_rad_s: [0.052_359_877_559_829_89, 0.034_906_585_039_886_59, 0.026_179_938_779_914_94],
            cmg_phase_rad: [0.3, 1.4, 2.5],
        }
    };

    /// Pure zero-bias LVLH attitude (exact alignment, zero micro-motion).
    pub const ZERO_LVLH: Self = Self {
        tea_yaw_rad: 0.0,
        tea_pitch_rad: 0.0,
        tea_roll_rad: 0.0,
        cmg_amp_rad: [0.0; 3],
        cmg_freq_rad_s: [0.0; 3],
        cmg_phase_rad: [0.0; 3],
    };
}

/// Instantaneous ISS docking-frame `D` attitude and angular velocity in ECI
/// under the As-Flown TEA + CMG micro-motion model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IssAttitudeState {
    /// Unit quaternion rotating target docking frame `D` vectors into ECI.
    pub q_d_to_eci: Quat,
    /// Angular velocity of `D` relative to ECI, expressed in `D` (rad/s).
    pub omega_d_in_d: Vec3,
    /// Instantaneous small-angle TEA+CMG Euler offsets `[roll, pitch, yaw]` (rad)
    /// relative to nominal docking frame `D0 = (+T, +N, +R)`.
    pub offset_rpy_rad: [f64; 3],
}

/// Nominal rotation `Q_D0_TO_LVLH = [0.5, -0.5, 0.5, -0.5]` mapping target docking
/// frame `D0` aligned 1:1 with TASK-5 Section 1 (Node 2 Forward IDA-2 on `+V_bar`):
/// - `+x_D = -T` (`-V_bar`, Dragon forward / ISS aft closing axis)
/// - `+y_D = -N` (`-H_bar`, Dragon port / ISS starboard)
/// - `+z_D = +R` (`-R_bar`, Dragon dorsal / ISS zenith)
///
/// Maps into LVLH `(R, T, N)`. Right-handed check: `(-T) x (-N) = +R`.
pub const Q_D0_TO_LVLH: Quat = [0.5, -0.5, 0.5, -0.5];

/// Evaluates ISS docking-frame attitude and rate at elapsed time `t_s` for an
/// instantaneous target ECI state `(r_target, v_target)` (planar LVLH rate).
pub fn evaluate_iss_tea_attitude(
    r_target: &Vec3,
    v_target: &Vec3,
    t_s: f64,
    cfg: &IssTeaConfig,
) -> IssAttitudeState {
    evaluate_iss_tea_attitude_with_accel(r_target, v_target, &[0.0, 0.0, 0.0], t_s, cfg)
}

/// Evaluates exact ISS docking-frame attitude and angular velocity including
/// non-planar orbital plane precession from `a_target_eci`.
///
/// Uses intrinsic 3-2-1 (`Z` yaw about `+z_D = +R`, `Y` pitch about `+y_D = -N`,
/// `X` roll about `+x_D = -T`) rotation relative to nominal `D0 = (-T, -N, +R)`.
pub fn evaluate_iss_tea_attitude_with_accel(
    r_target: &Vec3,
    v_target: &Vec3,
    a_target_eci: &Vec3,
    t_s: f64,
    cfg: &IssTeaConfig,
) -> IssAttitudeState {
    let lvlh = lvlh_from_eci_with_accel(r_target, v_target, a_target_eci);

    let roll = cfg.tea_roll_rad
        + cfg.cmg_amp_rad[0] * libm::sin(cfg.cmg_freq_rad_s[0] * t_s + cfg.cmg_phase_rad[0]);
    let pitch = cfg.tea_pitch_rad
        + cfg.cmg_amp_rad[1] * libm::sin(cfg.cmg_freq_rad_s[1] * t_s + cfg.cmg_phase_rad[1]);
    let yaw = cfg.tea_yaw_rad
        + cfg.cmg_amp_rad[2] * libm::sin(cfg.cmg_freq_rad_s[2] * t_s + cfg.cmg_phase_rad[2]);

    let d_roll = cfg.cmg_amp_rad[0]
        * cfg.cmg_freq_rad_s[0]
        * libm::cos(cfg.cmg_freq_rad_s[0] * t_s + cfg.cmg_phase_rad[0]);
    let d_pitch = cfg.cmg_amp_rad[1]
        * cfg.cmg_freq_rad_s[1]
        * libm::cos(cfg.cmg_freq_rad_s[1] * t_s + cfg.cmg_phase_rad[1]);
    let d_yaw = cfg.cmg_amp_rad[2]
        * cfg.cmg_freq_rad_s[2]
        * libm::cos(cfg.cmg_freq_rad_s[2] * t_s + cfg.cmg_phase_rad[2]);

    // Intrinsic 3-2-1 offset quaternion: q_off = q_z(yaw) * q_y(pitch) * q_x(roll)
    let qz = quat_from_axis_angle(&[0.0, 0.0, 1.0], yaw);
    let qy = quat_from_axis_angle(&[0.0, 1.0, 0.0], pitch);
    let qx = quat_from_axis_angle(&[1.0, 0.0, 0.0], roll);
    let q_d_to_d0 = quat_normalize(&quat_mul(&quat_mul(&qz, &qy), &qx));

    let q_d0_to_eci = quat_mul(&lvlh.q_lvlh_to_eci, &Q_D0_TO_LVLH);
    let q_d_to_eci = quat_normalize(&quat_mul(&q_d0_to_eci, &q_d_to_d0));

    // Exact body-frame angular rate of D relative to D0 from 3-2-1 Euler rates:
    // w_rel_D = [d_roll - sin(pitch)*d_yaw,
    //            cos(roll)*d_pitch + sin(roll)*cos(pitch)*d_yaw,
    //            -sin(roll)*d_pitch + cos(roll)*cos(pitch)*d_yaw]
    let sr = libm::sin(roll);
    let cr = libm::cos(roll);
    let sp = libm::sin(pitch);
    let cp = libm::cos(pitch);
    let omega_rel_d = [
        d_roll - sp * d_yaw,
        cr * d_pitch + sr * cp * d_yaw,
        -sr * d_pitch + cr * cp * d_yaw,
    ];

    // Add LVLH orbital frame rate rotated into D:
    let omega_lvlh_d = quat_rotate_inv(&q_d_to_eci, &lvlh.omega_lvlh_eci);
    let omega_d_in_d = [
        omega_lvlh_d[0] + omega_rel_d[0],
        omega_lvlh_d[1] + omega_rel_d[1],
        omega_lvlh_d[2] + omega_rel_d[2],
    ];

    IssAttitudeState {
        q_d_to_eci,
        omega_d_in_d,
        offset_rpy_rad: [roll, pitch, yaw],
    }
}

/// Convenience helper returning `|omega_d_in_d - omega_lvlh_d|` (rad/s) for micro-motion checks.
pub fn cmg_micro_rate_norm(
    r_target: &Vec3,
    v_target: &Vec3,
    t_s: f64,
    cfg: &IssTeaConfig,
) -> f64 {
    let lvlh = lvlh_from_eci(r_target, v_target);
    let st = evaluate_iss_tea_attitude(r_target, v_target, t_s, cfg);
    let omega_lvlh_d = quat_rotate_inv(&st.q_d_to_eci, &lvlh.omega_lvlh_eci);
    vec_norm(&[
        st.omega_d_in_d[0] - omega_lvlh_d[0],
        st.omega_d_in_d[1] - omega_lvlh_d[1],
        st.omega_d_in_d[2] - omega_lvlh_d[2],
    ])
}
