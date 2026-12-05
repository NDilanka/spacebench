//! SpaceBench v2 Phase 5 — 12-State Multiplicative Error-State Extended Kalman Filter
//! (ES-EKF / MEKF) with Joseph-Form Covariance Updates (`#![no_std]`, `#![forbid(unsafe_code)]`).
//!
//! # Internal State Vector (`12` error states, Chaser CoM in Target Docking Frame `D`)
//! Tracking chaser **Center-of-Mass** kinematics internally eliminates all unmodeled
//! lever-arm/angular-acceleration approximations from the propagation Jacobian `F`,
//! while mapping cleanly to active-ring state at the measurement & output boundaries:
//! - `p_com_d_hat: Vec3` — chaser CoM position relative to ISS CoM in `D` (m)
//! - `v_com_d_hat: Vec3` — rotating-frame chaser CoM velocity relative to ISS CoM in `D` (m/s)
//! - `q_body_to_d_hat: Quat` — chaser body-to-docking-frame attitude quaternion
//! - `b_g_hat: Vec3` — body-frame gyro bias estimate (rad/s)
//!
//! Error state `delta_x = [delta_p(3), delta_v(3), delta_theta(3), delta_b_g(3)]` with
//! right-multiplicative attitude error `q_true = q_hat ⊗ exp(delta_theta)`.
//!
//! Active docking ring estimates are derived exactly from the posterior state:
//! - `d_ring_d_hat = p_com_d_hat + R(q_hat) * r_ring_b - p_target_ring_d`
//! - `u_ring_d_hat = v_com_d_hat + R(q_hat) * (omega_rel_b_hat × r_ring_b)`
//!
//! # Same-Epoch Sensor Fusion & Discretization
//! - `step_packet` enforces exact same-epoch alignment: tick `0` fuses measurements at `t_0`
//!   without premature propagation; each subsequent tick `k > 0` propagates across the
//!   elapsed IMU interval `(k - last_tick) * dt` to `t_k`, fuses `t_k` measurements
//!   (Star Tracker, DragonEye LIDAR, IDA-2 Optical PDT), and refreshes `omega_rel_body_hat`
//!   from the **posterior** attitude and gyro bias.
//! - Covariance propagation uses 2nd-order `Phi = I + F dt + 0.5 F^2 dt^2` with standard
//!   decoupled integrator-chain process noise `Q_d` (approximation for `dt = 0.005 s`).
//! - Measurement updates use Cholesky-verified 3×3 SPD innovation solves, Joseph-form
//!   covariance updates `P = (I - KH) P (I - KH)^T + K R K^T`, and first-order MEKF
//!   attitude reset `G = diag(I, I, I - 0.5 [dtheta]_x, I)`.

use crate::sensors::{
    DRAGONEYE_IFOV_RAD, IMU_ACCEL_VRW_M_S32, IMU_GYRO_ARW_RAD_SQRT_S, IMU_GYRO_BIAS_RW_RAD_S32,
    ImuMeasurement, LidarMeasurement, OpticalPdtMeasurement, STAR_TRACKER_SIGMA_CROSS_RAD,
    STAR_TRACKER_SIGMA_ROLL_RAD, SensorPacket, StarTrackerMeasurement,
};
use spacebench_core::{Quat, Vec3};
use spacebench_env::constants::MU_EARTH_M3_S2;
use spacebench_env::math::{
    hash_byte, hash_f64, hash_quat, hash_u64, hash_vec3, quat_conj, quat_exp, quat_mul,
    quat_normalize, quat_rotate, quat_rotate_inv, vec_add, vec_cross, vec_norm,
    vec_normalize, vec_scale, vec_sub,
};

/// Dimension of the ES-EKF error state (`[dp_com(3), dv_com(3), dtheta(3), bg(3)]`).
pub const ESEKF_DIM: usize = 12;

/// Compact `12x12` fixed-size matrix (`#![no_std]`, zero heap allocation).
pub type Mat12 = [[f64; ESEKF_DIM]; ESEKF_DIM];

/// Compact `3x12` measurement Jacobian matrix.
pub type Mat3x12 = [[f64; ESEKF_DIM]; 3];

/// Compact `12x3` Kalman gain matrix.
pub type Mat12x3 = [[f64; 3]; ESEKF_DIM];

/// Compact `3x3` matrix.
pub type Mat3 = [[f64; 3]; 3];

/// Tuning & process-noise parameters for [`EsEkf12`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EsEkfConfig {
    /// Active docking ring offset from chaser CoM in body frame `r_ring_b` (m).
    pub ring_offset_body_m: Vec3,
    /// Passive docking ring offset from target ISS CoM in `D` (m).
    pub target_ring_in_d_m: Vec3,
    /// Star tracker boresight unit vector in body frame (for anisotropic `R_st`).
    pub star_tracker_boresight_body: Vec3,
    /// Include uniform quantization variance approximation `IFOV^2 / 12` in `R_lidar`.
    pub lidar_quantization_enabled: bool,
    /// Continuous-time accelerometer white-noise + unmodeled bias/drag PSD `sigma_a` (m / s^(3/2)).
    pub sigma_accel_proc_m_s32: f64,
    /// Continuous-time gyro white-noise PSD `sigma_g` (rad / sqrt(s)).
    pub sigma_gyro_arw_rad_sqrt_s: f64,
    /// Continuous-time gyro bias random-walk PSD `sigma_bg` (rad / s^(3/2)).
    pub sigma_gyro_bias_rw_rad_s32: f64,
    /// Mahalanobis `d^2` innovation gate threshold for 3-DOF LIDAR updates (`chi^2_3`).
    pub lidar_gate_chi2: f64,
    /// Mahalanobis `d^2` innovation gate threshold for 3-DOF optical PDT / ST updates.
    pub pose_gate_chi2: f64,
}

impl EsEkfConfig {
    /// Flight-realistic default tuning matched to [`crate::sensors::RelNavSensorSuite`].
    pub const FLIGHT_DEFAULT: Self = Self {
        ring_offset_body_m: [4.0, 0.0, 0.0],
        target_ring_in_d_m: [-5.0, 0.0, 0.0],
        star_tracker_boresight_body: [0.0, 0.0, 1.0],
        lidar_quantization_enabled: true,
        // Covers 1e-4 m/s^1.5 accel VRW + 50 ug (~4.9e-4 m/s^2) unestimated accel bias & drag residuals:
        sigma_accel_proc_m_s32: 1.4e-3,
        sigma_gyro_arw_rad_sqrt_s: IMU_GYRO_ARW_RAD_SQRT_S,
        sigma_gyro_bias_rw_rad_s32: IMU_GYRO_BIAS_RW_RAD_S32,
        lidar_gate_chi2: 30.0,
        pose_gate_chi2: 36.0,
    };
}

/// Idealized ISS navigation & docking-attitude uplink supplied to the ES-EKF
/// (represents ISS ephemeris/attitude broadcast — contains ZERO chaser truth).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetOrbitalContext {
    /// Target ISS ECI position (m) for two-body gravity-gradient tensor.
    pub target_pos_eci_m: Vec3,
    /// Target docking frame `D -> ECI` attitude quaternion.
    pub q_d_to_eci: Quat,
    /// Target docking frame inertial angular velocity expressed in `D` (rad/s).
    pub omega_d_in_d: Vec3,
    /// Target docking frame inertial angular acceleration expressed in `D` (rad/s^2).
    pub omega_d_dot_in_d: Vec3,
    /// Uplinked non-gravitational acceleration of target ISS in `D` (m/s^2; 0 if unmodeled).
    pub target_nongrav_accel_d_m_s2: Vec3,
}

/// Estimated-only navigation snapshot handed to the closed-loop GNC controller
/// (structurally prevents any access to ground-truth chaser state).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GncNavEstimate {
    /// Estimated active-minus-passive ring displacement in `D` (m).
    pub d_ring_d_hat: Vec3,
    /// Estimated rotating-frame active-ring velocity in `D` (m/s).
    pub u_ring_d_hat: Vec3,
    /// Estimated relative attitude `q_body_to_d`.
    pub q_body_to_d_hat: Quat,
    /// Posterior relative angular velocity of chaser wrt `D` in chaser body frame (rad/s).
    pub omega_rel_body_hat: Vec3,
    /// Estimated body-frame gyro bias (rad/s).
    pub gyro_bias_hat: Vec3,
    /// 1-sigma RSS CoM position uncertainty `sqrt(P_xx + P_yy + P_zz)` (m).
    pub pos_sigma_rss_m: f64,
    /// 1-sigma RSS CoM velocity uncertainty `sqrt(P_vx + P_vy + P_vz)` (m/s).
    pub vel_sigma_rss_m_s: f64,
    /// 1-sigma RSS attitude uncertainty `sqrt(P_tx + P_ty + P_tz)` (rad).
    pub att_sigma_rss_rad: f64,
    /// Ticks elapsed since last valid relative range/pose measurement (LIDAR or Optical PDT).
    pub ticks_since_rel_update: u64,
}

/// 12-state Multiplicative Error-State Extended Kalman Filter (`#![no_std]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EsEkf12 {
    /// Filter configuration.
    pub config: EsEkfConfig,
    /// Nominal estimated chaser CoM position relative to ISS CoM in `D` (m).
    pub p_com_d_hat: Vec3,
    /// Nominal estimated rotating-frame chaser CoM velocity in `D` (m/s).
    pub v_com_d_hat: Vec3,
    /// Nominal estimated chaser body-to-docking-frame quaternion `q_body_to_d`.
    pub q_body_to_d_hat: Quat,
    /// Nominal estimated body-frame gyro bias (rad/s).
    pub b_g_hat: Vec3,
    /// Latest posterior relative angular rate in body frame (rad/s).
    pub omega_rel_body_hat: Vec3,
    /// Cached latest raw IMU measurement for exact `[t_{k-1} -> t_k]` propagation.
    pub last_imu: Option<ImuMeasurement>,
    /// Last processed tick (`None` before first `step_packet`).
    pub last_tick: Option<u64>,
    /// `12x12` symmetric positive-definite error-state covariance matrix `P`.
    pub cov: Mat12,
    /// Ticks elapsed since last accepted LIDAR or Optical PDT relative update.
    pub ticks_since_rel_update: u64,
    /// Total accepted DragonEye LIDAR updates.
    pub lidar_updates: u64,
    /// Total accepted IDA-2 Optical PDT updates.
    pub optical_updates: u64,
    /// Total accepted zenith Star Tracker updates.
    pub star_tracker_updates: u64,
    /// Total updates rejected by the Mahalanobis chi-squared innovation gate or SPD check.
    pub gated_rejections: u64,
}

#[inline]
fn skew(v: &Vec3) -> Mat3 {
    [
        [0.0, -v[2], v[1]],
        [v[2], 0.0, -v[0]],
        [-v[1], v[0], 0.0],
    ]
}

#[inline]
fn quat_to_dcm(q: &Quat) -> Mat3 {
    let [w, x, y, z] = quat_normalize(q);
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - w * z),
            2.0 * (x * z + w * y),
        ],
        [
            2.0 * (x * y + w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - w * x),
        ],
        [
            2.0 * (x * z - w * y),
            2.0 * (y * z + w * x),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

#[inline]
fn mat3_mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    out
}

#[inline]
fn mat3_transpose(a: &Mat3) -> Mat3 {
    [
        [a[0][0], a[1][0], a[2][0]],
        [a[0][1], a[1][1], a[2][1]],
        [a[0][2], a[1][2], a[2][2]],
    ]
}

#[inline]
fn mat3_vec(m: &Mat3, v: &Vec3) -> Vec3 {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// Exact 3x3 Cholesky factorization `S = L L^T` verifying strict positive definiteness,
/// returning `(S^-1, y^T S^-1 y)` with guaranteed `d2 >= 0` or `None` if non-SPD.
fn spd_cholesky_3_inv_and_nis(s: &Mat3, y: &Vec3) -> Option<(Mat3, f64)> {
    // Symmetrize upper/lower and check finiteness:
    let s00 = s[0][0];
    let s10 = 0.5 * (s[1][0] + s[0][1]);
    let s20 = 0.5 * (s[2][0] + s[0][2]);
    let s11 = s[1][1];
    let s21 = 0.5 * (s[2][1] + s[1][2]);
    let s22 = s[2][2];

    if !s00.is_finite() || s00 <= 1.0e-30 {
        return None;
    }
    let l00 = libm::sqrt(s00);
    let l10 = s10 / l00;
    let l20 = s20 / l00;
    let d1 = s11 - l10 * l10;
    if !d1.is_finite() || d1 <= 1.0e-30 {
        return None;
    }
    let l11 = libm::sqrt(d1);
    let l21 = (s21 - l20 * l10) / l11;
    let d2_diag = s22 - l20 * l20 - l21 * l21;
    if !d2_diag.is_finite() || d2_diag <= 1.0e-30 {
        return None;
    }
    let l22 = libm::sqrt(d2_diag);

    // Solve L z = y => NIS = ||z||^2 >= 0 strictly:
    let z0 = y[0] / l00;
    let z1 = (y[1] - l10 * z0) / l11;
    let z2 = (y[2] - l20 * z0 - l21 * z1) / l22;
    let nis = z0 * z0 + z1 * z1 + z2 * z2;
    if !nis.is_finite() {
        return None;
    }

    // Invert lower-triangular L:
    let inv00 = 1.0 / l00;
    let inv11 = 1.0 / l11;
    let inv22 = 1.0 / l22;
    let inv10 = -l10 * inv00 * inv11;
    let inv20 = -(l20 * inv00 + l21 * inv10) * inv22;
    let inv21 = -l21 * inv11 * inv22;

    // S^-1 = L^-T L^-1 (symmetric positive definite):
    let a00 = inv00 * inv00 + inv10 * inv10 + inv20 * inv20;
    let a01 = inv10 * inv11 + inv20 * inv21;
    let a02 = inv20 * inv22;
    let a11 = inv11 * inv11 + inv21 * inv21;
    let a12 = inv21 * inv22;
    let a22 = inv22 * inv22;

    Some(([[a00, a01, a02], [a01, a11, a12], [a02, a12, a22]], nis))
}

#[inline]
fn mat12_zero() -> Mat12 {
    [[0.0; ESEKF_DIM]; ESEKF_DIM]
}

#[inline]
fn mat12_eye() -> Mat12 {
    let mut m = mat12_zero();
    for (i, row) in m.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    m
}

fn mat12_mul(a: &Mat12, b: &Mat12) -> Mat12 {
    let mut out = mat12_zero();
    for i in 0..ESEKF_DIM {
        for k in 0..ESEKF_DIM {
            let aik = a[i][k];
            if aik != 0.0 {
                for j in 0..ESEKF_DIM {
                    out[i][j] += aik * b[k][j];
                }
            }
        }
    }
    out
}

fn mat12_mul_t(a: &Mat12, b: &Mat12) -> Mat12 {
    let mut out = mat12_zero();
    for i in 0..ESEKF_DIM {
        for j in 0..ESEKF_DIM {
            let mut sum = 0.0;
            for k in 0..ESEKF_DIM {
                sum += a[i][k] * b[j][k];
            }
            out[i][j] = sum;
        }
    }
    out
}

fn symmetrize_12(p: &mut Mat12) {
    for i in 0..ESEKF_DIM {
        for j in (i + 1)..ESEKF_DIM {
            let avg = 0.5 * (p[i][j] + p[j][i]);
            p[i][j] = avg;
            p[j][i] = avg;
        }
    }
}

/// Exact rotation vector `log(q) = 2 * atan2(|v|, w) * v / |v|` in `(-pi, pi]`
/// with canonical `w >= 0` hemisphere selection.
pub fn quat_log(q: &Quat) -> Vec3 {
    let qn = quat_normalize(q);
    let (w, vx, vy, vz) = if qn[0] < 0.0 {
        (-qn[0], -qn[1], -qn[2], -qn[3])
    } else {
        (qn[0], qn[1], qn[2], qn[3])
    };
    let v_norm = libm::sqrt(vx * vx + vy * vy + vz * vz);
    if v_norm < 1.0e-12 {
        [2.0 * vx, 2.0 * vy, 2.0 * vz]
    } else {
        let theta = 2.0 * libm::atan2(v_norm, w);
        let s = theta / v_norm;
        [vx * s, vy * s, vz * s]
    }
}

/// Bounded `O(1)` angle wrap into `[-pi, pi]` (safe for any finite input; caller checks finiteness).
#[inline]
fn wrap_pi(angle: f64) -> f64 {
    libm::atan2(libm::sin(angle), libm::cos(angle))
}

/// Exact two-body gravity-gradient tensor `G = (mu / r^3) * (3 r_hat r_hat^T - I)`
/// expressed in the target docking frame `D`.
fn tidal_gravity_tensor_d(target_pos_eci_m: &Vec3, q_d_to_eci: &Quat) -> Mat3 {
    let r = vec_norm(target_pos_eci_m);
    if r < 1.0 {
        return [[0.0; 3]; 3];
    }
    let r_hat_eci = vec_scale(target_pos_eci_m, 1.0 / r);
    let r_hat_d = quat_rotate_inv(q_d_to_eci, &r_hat_eci);
    let coeff = MU_EARTH_M3_S2 / (r * r * r);
    let mut g = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let delta_ij = if i == j { 1.0 } else { 0.0 };
            g[i][j] = coeff * (3.0 * r_hat_d[i] * r_hat_d[j] - delta_ij);
        }
    }
    g
}

impl EsEkf12 {
    /// Constructs an initialized 12-state CoM-state ES-EKF directly from CoM state
    /// `(p_com_d_init, v_com_d_init, q_body_to_d_init, b_g_init)` and diagonal prior sigmas.
    #[allow(clippy::too_many_arguments)] // explicit initial nominal CoM state & diagonal prior sigmas
    pub fn from_com_state(
        config: EsEkfConfig,
        p_com_d_init: Vec3,
        v_com_d_init: Vec3,
        q_body_to_d_init: Quat,
        b_g_init: Vec3,
        sigma_pos_m: f64,
        sigma_vel_m_s: f64,
        sigma_att_rad: f64,
        sigma_bg_rad_s: f64,
    ) -> Self {
        let mut cov = mat12_zero();
        for i in 0..3 {
            cov[i][i] = sigma_pos_m * sigma_pos_m;
            cov[3 + i][3 + i] = sigma_vel_m_s * sigma_vel_m_s;
            cov[6 + i][6 + i] = sigma_att_rad * sigma_att_rad;
            cov[9 + i][9 + i] = sigma_bg_rad_s * sigma_bg_rad_s;
        }
        Self {
            config,
            p_com_d_hat: p_com_d_init,
            v_com_d_hat: v_com_d_init,
            q_body_to_d_hat: quat_normalize(&q_body_to_d_init),
            b_g_hat: b_g_init,
            omega_rel_body_hat: [0.0; 3],
            last_imu: None,
            last_tick: None,
            cov,
            ticks_since_rel_update: 0,
            lidar_updates: 0,
            optical_updates: 0,
            star_tracker_updates: 0,
            gated_rejections: 0,
        }
    }

    /// Convenience constructor initializing internal CoM state from an initial ring-plane
    /// estimate `(d_ring_d_init, u_ring_d_init, q_body_to_d_init, omega_rel_init, b_g_init)`.
    #[allow(clippy::too_many_arguments)] // explicit ring-plane state & diagonal prior sigmas
    pub fn from_ring_state(
        config: EsEkfConfig,
        d_ring_d_init: Vec3,
        u_ring_d_init: Vec3,
        q_body_to_d_init: Quat,
        omega_rel_init: Vec3,
        b_g_init: Vec3,
        sigma_pos_m: f64,
        sigma_vel_m_s: f64,
        sigma_att_rad: f64,
        sigma_bg_rad_s: f64,
    ) -> Self {
        let qn = quat_normalize(&q_body_to_d_init);
        let r_ring_d = quat_rotate(&qn, &config.ring_offset_body_m);
        let p_com_d = vec_sub(&vec_add(&config.target_ring_in_d_m, &d_ring_d_init), &r_ring_d);
        let v_rot_d = quat_rotate(&qn, &vec_cross(&omega_rel_init, &config.ring_offset_body_m));
        let v_com_d = vec_sub(&u_ring_d_init, &v_rot_d);
        let mut ekf = Self::from_com_state(
            config,
            p_com_d,
            v_com_d,
            qn,
            b_g_init,
            sigma_pos_m,
            sigma_vel_m_s,
            sigma_att_rad,
            sigma_bg_rad_s,
        );
        ekf.omega_rel_body_hat = omega_rel_init;
        ekf
    }

    /// Computes instantaneous estimated active-minus-passive ring displacement in `D` (m).
    #[inline]
    pub fn d_ring_d_hat(&self) -> Vec3 {
        let r_ring_d = quat_rotate(&self.q_body_to_d_hat, &self.config.ring_offset_body_m);
        vec_sub(&vec_add(&self.p_com_d_hat, &r_ring_d), &self.config.target_ring_in_d_m)
    }

    /// Computes instantaneous estimated rotating-frame active-ring velocity in `D` (m/s).
    #[inline]
    pub fn u_ring_d_hat(&self) -> Vec3 {
        let v_rot_d = quat_rotate(
            &self.q_body_to_d_hat,
            &vec_cross(&self.omega_rel_body_hat, &self.config.ring_offset_body_m),
        );
        vec_add(&self.v_com_d_hat, &v_rot_d)
    }

    /// Refreshes posterior `omega_rel_body_hat` from the latest IMU gyro sample,
    /// posterior `b_g_hat`, posterior `q_body_to_d_hat`, and target frame rate `omega_d_in_d`.
    #[inline]
    pub fn refresh_omega_rel(&mut self, imu: &ImuMeasurement, omega_d_in_d: &Vec3) {
        let omega_b_eci = vec_sub(&imu.omega_body_meas, &self.b_g_hat);
        let omega_d_in_b = quat_rotate_inv(&self.q_body_to_d_hat, omega_d_in_d);
        self.omega_rel_body_hat = vec_sub(&omega_b_eci, &omega_d_in_b);
    }

    /// Returns the estimated-only [`GncNavEstimate`] snapshot for closed-loop guidance.
    pub fn nav_estimate(&self) -> GncNavEstimate {
        let pos_var = self.cov[0][0] + self.cov[1][1] + self.cov[2][2];
        let vel_var = self.cov[3][3] + self.cov[4][4] + self.cov[5][5];
        let att_var = self.cov[6][6] + self.cov[7][7] + self.cov[8][8];
        GncNavEstimate {
            d_ring_d_hat: self.d_ring_d_hat(),
            u_ring_d_hat: self.u_ring_d_hat(),
            q_body_to_d_hat: self.q_body_to_d_hat,
            omega_rel_body_hat: self.omega_rel_body_hat,
            gyro_bias_hat: self.b_g_hat,
            pos_sigma_rss_m: libm::sqrt(if pos_var > 0.0 { pos_var } else { 0.0 }),
            vel_sigma_rss_m_s: libm::sqrt(if vel_var > 0.0 { vel_var } else { 0.0 }),
            att_sigma_rss_rad: libm::sqrt(if att_var > 0.0 { att_var } else { 0.0 }),
            ticks_since_rel_update: self.ticks_since_rel_update,
        }
    }

    /// Computes exact continuous-time CoM acceleration in `D` and exact `12x12` error-state
    /// Jacobian `F` for `(p_com_d, v_com_d, q_body_to_d, b_g)`. Exposed for finite-difference V&V.
    pub fn continuous_dynamics_and_jacobian(
        &self,
        imu: &ImuMeasurement,
        ctx: &TargetOrbitalContext,
    ) -> (Vec3, Mat12) {
        let qn = quat_normalize(&self.q_body_to_d_hat);
        let r_b_to_d = quat_to_dcm(&qn);
        let omega_b_eci = vec_sub(&imu.omega_body_meas, &self.b_g_hat);
        let g_tid = tidal_gravity_tensor_d(&ctx.target_pos_eci_m, &ctx.q_d_to_eci);

        // Exact rotating-frame CoM relative acceleration in D (zero lever-arm approximations!):
        let a_tidal_d = mat3_vec(&g_tid, &self.p_com_d_hat);
        let a_coriolis_d = vec_scale(&vec_cross(&ctx.omega_d_in_d, &self.v_com_d_hat), -2.0);
        let a_centrif_d = vec_scale(
            &vec_cross(
                &ctx.omega_d_in_d,
                &vec_cross(&ctx.omega_d_in_d, &self.p_com_d_hat),
            ),
            -1.0,
        );
        let a_euler_d = vec_scale(&vec_cross(&ctx.omega_d_dot_in_d, &self.p_com_d_hat), -1.0);
        let a_nongrav_d = vec_sub(
            &quat_rotate(&qn, &imu.specific_force_body_meas),
            &ctx.target_nongrav_accel_d_m_s2,
        );
        let a_com_d = vec_add(
            &vec_add(&vec_add(&a_tidal_d, &a_coriolis_d), &vec_add(&a_centrif_d, &a_euler_d)),
            &a_nongrav_d,
        );

        // Exact 12x12 continuous-time error-state Jacobian F:
        let mut f = mat12_zero();
        // d(dp_com)/dt = dv_com
        for i in 0..3 {
            f[i][3 + i] = 1.0;
        }
        // d(dv_com)/dt = (G_tid - [omega_d]_x^2 - [omega_d_dot]_x) dp_com
        //                - 2 [omega_d]_x dv_com - R(q) [f_imu_b]_x dtheta
        let om_d_x = skew(&ctx.omega_d_in_d);
        let om_d_x2 = mat3_mul(&om_d_x, &om_d_x);
        let om_d_dot_x = skew(&ctx.omega_d_dot_in_d);
        let f_b_x = skew(&imu.specific_force_body_meas);
        let rf_x = mat3_mul(&r_b_to_d, &f_b_x);
        for i in 0..3 {
            for j in 0..3 {
                f[3 + i][j] = g_tid[i][j] - om_d_x2[i][j] - om_d_dot_x[i][j];
                f[3 + i][3 + j] = -2.0 * om_d_x[i][j];
                f[3 + i][6 + j] = -rf_x[i][j];
            }
        }
        // d(dtheta)/dt = -[omega_b_eci]_x dtheta - I_3 d(b_g)
        let om_b_x = skew(&omega_b_eci);
        for i in 0..3 {
            for j in 0..3 {
                f[6 + i][6 + j] = -om_b_x[i][j];
            }
            f[6 + i][9 + i] = -1.0;
        }

        (a_com_d, f)
    }

    /// Constant-acceleration position / 1st-order velocity nominal CoM step plus
    /// `12x12` covariance propagation across `dt` (representing `1` tick).
    pub fn propagate(&mut self, imu: &ImuMeasurement, ctx: &TargetOrbitalContext, dt: f64) {
        self.propagate_interval(imu, ctx, dt, 1);
    }

    /// Propagates nominal CoM state and `12x12` covariance across `dt` spanning
    /// `elapsed_ticks` simulation ticks, advancing `ticks_since_rel_update` accurately
    /// across any packet gaps.
    pub fn propagate_interval(
        &mut self,
        imu: &ImuMeasurement,
        ctx: &TargetOrbitalContext,
        dt: f64,
        elapsed_ticks: u64,
    ) {
        let q_prev = quat_normalize(&self.q_body_to_d_hat);
        let omega_b_eci = vec_sub(&imu.omega_body_meas, &self.b_g_hat);
        let (a_com_d, f) = self.continuous_dynamics_and_jacobian(imu, ctx);

        // Start-of-step constant-acceleration kinematic integration (exact to O(dt^3) for dt = 5 ms):
        self.p_com_d_hat = vec_add(
            &vec_add(&self.p_com_d_hat, &vec_scale(&self.v_com_d_hat, dt)),
            &vec_scale(&a_com_d, 0.5 * dt * dt),
        );
        self.v_com_d_hat = vec_add(&self.v_com_d_hat, &vec_scale(&a_com_d, dt));

        // Exact constant-rate SO(3) quaternion propagation:
        let dq_b = quat_exp(&vec_scale(&omega_b_eci, dt));
        let dq_d_inv = quat_exp(&vec_scale(&ctx.omega_d_in_d, -dt));
        self.q_body_to_d_hat = quat_normalize(&quat_mul(&dq_d_inv, &quat_mul(&q_prev, &dq_b)));
        self.refresh_omega_rel(imu, &ctx.omega_d_in_d);

        // Second-order state transition matrix Phi = I + F*dt + 0.5*(F*dt)^2:
        let mut f_dt = mat12_zero();
        for i in 0..ESEKF_DIM {
            for j in 0..ESEKF_DIM {
                f_dt[i][j] = f[i][j] * dt;
            }
        }
        let f_dt2 = mat12_mul(&f_dt, &f_dt);
        let mut phi = mat12_eye();
        for i in 0..ESEKF_DIM {
            for j in 0..ESEKF_DIM {
                phi[i][j] += f_dt[i][j] + 0.5 * f_dt2[i][j];
            }
        }

        // Propagate P <- Phi * P * Phi^T + Q_d (decoupled integrator-chain Q_d approximation):
        let phi_p = mat12_mul(&phi, &self.cov);
        let mut p_next = mat12_mul_t(&phi_p, &phi);

        let qa = self.config.sigma_accel_proc_m_s32 * self.config.sigma_accel_proc_m_s32;
        let qg = self.config.sigma_gyro_arw_rad_sqrt_s * self.config.sigma_gyro_arw_rad_sqrt_s;
        let qbg = self.config.sigma_gyro_bias_rw_rad_s32 * self.config.sigma_gyro_bias_rw_rad_s32;
        let dt2 = dt * dt;
        let dt3 = dt2 * dt;
        for i in 0..3 {
            p_next[i][i] += qa * dt3 / 3.0;
            p_next[i][3 + i] += qa * dt2 * 0.5;
            p_next[3 + i][i] += qa * dt2 * 0.5;
            p_next[3 + i][3 + i] += qa * dt;
            p_next[6 + i][6 + i] += qg * dt + qbg * dt3 / 3.0;
            p_next[6 + i][9 + i] -= qbg * dt2 * 0.5;
            p_next[9 + i][6 + i] -= qbg * dt2 * 0.5;
            p_next[9 + i][9 + i] += qbg * dt;
        }

        symmetrize_12(&mut p_next);
        self.cov = p_next;
        self.ticks_since_rel_update += elapsed_ticks;
    }

    /// Executes one 3-DOF Joseph-form Kalman update with Cholesky SPD innovation check,
    /// Mahalanobis chi-squared gating, and first-order MEKF attitude reset.
    fn joseph_update_3(
        &mut self,
        y: &Vec3,
        h: &Mat3x12,
        r: &Mat3,
        gate_chi2: f64,
    ) -> bool {
        if !y[0].is_finite() || !y[1].is_finite() || !y[2].is_finite() {
            self.gated_rejections += 1;
            return false;
        }

        // PH^T (12x3)
        let mut p_ht: Mat12x3 = [[0.0; 3]; ESEKF_DIM];
        for i in 0..ESEKF_DIM {
            for j in 0..3 {
                let mut sum = 0.0;
                for k in 0..ESEKF_DIM {
                    sum += self.cov[i][k] * h[j][k];
                }
                p_ht[i][j] = sum;
            }
        }

        // Innovation covariance S = H P H^T + R (3x3)
        let mut s = *r;
        for i in 0..3 {
            for j in 0..3 {
                let mut sum = 0.0;
                for k in 0..ESEKF_DIM {
                    sum += h[i][k] * p_ht[k][j];
                }
                s[i][j] += sum;
            }
        }

        // Exact 3x3 Cholesky SPD verification & positive-definite NIS:
        let Some((s_inv, d2)) = spd_cholesky_3_inv_and_nis(&s, y) else {
            self.gated_rejections += 1;
            return false;
        };
        if d2 > gate_chi2 {
            self.gated_rejections += 1;
            return false;
        }

        // Kalman gain K = P H^T S^-1 (12x3):
        let mut k_gain: Mat12x3 = [[0.0; 3]; ESEKF_DIM];
        for i in 0..ESEKF_DIM {
            for j in 0..3 {
                k_gain[i][j] = p_ht[i][0] * s_inv[0][j]
                    + p_ht[i][1] * s_inv[1][j]
                    + p_ht[i][2] * s_inv[2][j];
            }
        }

        // Error-state correction dx = K y (12x1):
        let mut dx = [0.0_f64; ESEKF_DIM];
        for i in 0..ESEKF_DIM {
            dx[i] = k_gain[i][0] * y[0] + k_gain[i][1] * y[1] + k_gain[i][2] * y[2];
            if !dx[i].is_finite() {
                self.gated_rejections += 1;
                return false;
            }
        }

        // Joseph-form covariance update: P <- (I - K H) P (I - K H)^T + K R K^T
        let mut i_kh = mat12_eye();
        for i in 0..ESEKF_DIM {
            for j in 0..ESEKF_DIM {
                i_kh[i][j] -=
                    k_gain[i][0] * h[0][j] + k_gain[i][1] * h[1][j] + k_gain[i][2] * h[2][j];
            }
        }
        let tmp = mat12_mul(&i_kh, &self.cov);
        let mut p_new = mat12_mul_t(&tmp, &i_kh);

        let mut kr: Mat12x3 = [[0.0; 3]; ESEKF_DIM];
        for i in 0..ESEKF_DIM {
            for j in 0..3 {
                kr[i][j] =
                    k_gain[i][0] * r[0][j] + k_gain[i][1] * r[1][j] + k_gain[i][2] * r[2][j];
            }
        }
        for i in 0..ESEKF_DIM {
            for j in 0..ESEKF_DIM {
                p_new[i][j] +=
                    kr[i][0] * k_gain[j][0] + kr[i][1] * k_gain[j][1] + kr[i][2] * k_gain[j][2];
            }
        }

        // Multiplicative nominal state injection:
        self.p_com_d_hat[0] += dx[0];
        self.p_com_d_hat[1] += dx[1];
        self.p_com_d_hat[2] += dx[2];
        self.v_com_d_hat[0] += dx[3];
        self.v_com_d_hat[1] += dx[4];
        self.v_com_d_hat[2] += dx[5];
        let dtheta = [dx[6], dx[7], dx[8]];
        self.q_body_to_d_hat = quat_normalize(&quat_mul(&self.q_body_to_d_hat, &quat_exp(&dtheta)));
        self.b_g_hat[0] += dx[9];
        self.b_g_hat[1] += dx[10];
        self.b_g_hat[2] += dx[11];

        // First-order MEKF attitude reset Jacobian G = diag(I, I, I - 0.5 [dtheta]_x, I):
        let mut g_reset = mat12_eye();
        let half_dt_x = skew(&vec_scale(&dtheta, -0.5));
        for i in 0..3 {
            for j in 0..3 {
                g_reset[6 + i][6 + j] += half_dt_x[i][j];
            }
        }
        let gp = mat12_mul(&g_reset, &p_new);
        let mut p_reset = mat12_mul_t(&gp, &g_reset);
        symmetrize_12(&mut p_reset);
        self.cov = p_reset;
        true
    }

    /// Computes predicted DragonEye LIDAR `(range, az, el)` and exact `3x12` Jacobian `H`
    /// wrt `[dp_com, dv_com, dtheta, db_g]` (exposed for finite-difference V&V).
    pub fn lidar_prediction_and_jacobian(&self) -> Option<(Vec3, Mat3x12)> {
        let r_b_to_d = quat_to_dcm(&self.q_body_to_d_hat);
        let r_d_to_b = mat3_transpose(&r_b_to_d);
        // v_d = p_target_ring_d - p_com_d; p_b = R^T v_d - r_ring_b = R^T (-d_ring_d)
        let v_d = vec_sub(&self.config.target_ring_in_d_m, &self.p_com_d_hat);
        let v_b = mat3_vec(&r_d_to_b, &v_d);
        let p_b = vec_sub(&v_b, &self.config.ring_offset_body_m);

        let r_pred = vec_norm(&p_b);
        let horiz2 = p_b[0] * p_b[0] + p_b[1] * p_b[1];
        let horiz = libm::sqrt(horiz2);
        if r_pred < 0.05 || horiz < 1.0e-4 {
            return None;
        }

        let az_pred = libm::atan2(p_b[1], p_b[0]);
        let el_pred = libm::atan2(p_b[2], horiz);

        let inv_r = 1.0 / r_pred;
        let inv_r2 = inv_r * inv_r;
        let inv_h2 = 1.0 / horiz2;
        let dh_dp: Mat3 = [
            [p_b[0] * inv_r, p_b[1] * inv_r, p_b[2] * inv_r],
            [-p_b[1] * inv_h2, p_b[0] * inv_h2, 0.0],
            [
                -p_b[0] * p_b[2] * inv_r2 / horiz,
                -p_b[1] * p_b[2] * inv_r2 / horiz,
                horiz * inv_r2,
            ],
        ];

        // Exact CoM-state derivatives: dp_b/d(dp_com) = -R^T, dp_b/d(dtheta) = +[v_b]_x (since r_ring_b is constant in body!):
        let mut neg_rt = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                neg_rt[i][j] = -r_d_to_b[i][j];
            }
        }
        let h_p = mat3_mul(&dh_dp, &neg_rt);
        let h_th = mat3_mul(&dh_dp, &skew(&v_b));

        let mut h: Mat3x12 = [[0.0; ESEKF_DIM]; 3];
        for i in 0..3 {
            for j in 0..3 {
                h[i][j] = h_p[i][j];
                h[i][6 + j] = h_th[i][j];
            }
        }
        Some(([r_pred, az_pred, el_pred], h))
    }

    /// Processes a DragonEye 3D Flash LIDAR measurement (`5 Hz`).
    pub fn update_lidar(&mut self, lidar: &LidarMeasurement) -> bool {
        if !lidar.status.is_valid()
            || !lidar.range_m.is_finite()
            || !lidar.azimuth_rad.is_finite()
            || !lidar.elevation_rad.is_finite()
            || !lidar.sigma_range_m.is_finite()
            || !lidar.sigma_az_rad.is_finite()
            || !lidar.sigma_el_rad.is_finite()
        {
            return false;
        }
        let Some((pred, h)) = self.lidar_prediction_and_jacobian() else {
            return false;
        };

        let y = [
            lidar.range_m - pred[0],
            wrap_pi(lidar.azimuth_rad - pred[1]),
            wrap_pi(lidar.elevation_rad - pred[2]),
        ];

        // Uniform quantization variance approximation IFOV^2 / 12 when pixel quantization is active:
        let quant_var = if self.config.lidar_quantization_enabled {
            (DRAGONEYE_IFOV_RAD * DRAGONEYE_IFOV_RAD) / 12.0
        } else {
            0.0
        };
        let r_mat: Mat3 = [
            [lidar.sigma_range_m * lidar.sigma_range_m, 0.0, 0.0],
            [0.0, lidar.sigma_az_rad * lidar.sigma_az_rad + quant_var, 0.0],
            [0.0, 0.0, lidar.sigma_el_rad * lidar.sigma_el_rad + quant_var],
        ];

        let accepted = self.joseph_update_3(&y, &h, &r_mat, self.config.lidar_gate_chi2);
        if accepted {
            self.lidar_updates += 1;
            self.ticks_since_rel_update = 0;
        }
        accepted
    }

    /// Computes predicted Optical PDT ring position `d_ring_d_hat` and exact `3x12` Jacobian `H_pos`
    /// wrt `[dp_com, dv_com, dtheta, db_g]` (exposed for finite-difference V&V).
    pub fn optical_pos_prediction_and_jacobian(&self) -> (Vec3, Mat3x12) {
        let pred = self.d_ring_d_hat();
        let r_b_to_d = quat_to_dcm(&self.q_body_to_d_hat);
        // d(p_com + R(q) r_ring_b - p_target) = dp_com - R(q) [r_ring_b]_x dtheta:
        let r_ell_x = mat3_mul(&r_b_to_d, &skew(&self.config.ring_offset_body_m));
        let mut h: Mat3x12 = [[0.0; ESEKF_DIM]; 3];
        for i in 0..3 {
            h[i][i] = 1.0;
            for j in 0..3 {
                h[i][6 + j] = -r_ell_x[i][j];
            }
        }
        (pred, h)
    }

    /// Processes an IDA-2 Optical PDT camera pose sample (`10 Hz`, position + attitude).
    /// Automatically skipped if eclipsed, sun-blinded, out-of-bounds, dropped, or failed.
    pub fn update_optical_pdt(&mut self, opt: &OpticalPdtMeasurement) -> bool {
        if !opt.status.is_valid()
            || !opt.sigma_pos_m.is_finite()
            || !opt.sigma_att_rad.is_finite()
        {
            return false;
        }

        // 1. 3D ring-position update with exact CoM + lever-arm attitude Jacobian:
        let (pred_pos, h_pos) = self.optical_pos_prediction_and_jacobian();
        let y_pos = vec_sub(&opt.d_ring_d_meas, &pred_pos);
        let sp2 = opt.sigma_pos_m * opt.sigma_pos_m;
        let r_pos: Mat3 = [[sp2, 0.0, 0.0], [0.0, sp2, 0.0], [0.0, 0.0, sp2]];
        let ok_pos = self.joseph_update_3(&y_pos, &h_pos, &r_pos, self.config.pose_gate_chi2);

        // 2. 3D relative attitude update: q_hat^* ⊗ q_meas = exp(dtheta + v_att)
        let dq = quat_mul(&quat_conj(&self.q_body_to_d_hat), &opt.q_body_to_d_meas);
        let y_att = quat_log(&dq);
        let mut h_att: Mat3x12 = [[0.0; ESEKF_DIM]; 3];
        for (i, row) in h_att.iter_mut().enumerate() {
            row[6 + i] = 1.0;
        }
        let sa2 = opt.sigma_att_rad * opt.sigma_att_rad;
        let r_att: Mat3 = [[sa2, 0.0, 0.0], [0.0, sa2, 0.0], [0.0, 0.0, sa2]];
        let ok_att = self.joseph_update_3(&y_att, &h_att, &r_att, self.config.pose_gate_chi2);

        if ok_pos || ok_att {
            self.optical_updates += 1;
            if ok_pos {
                self.ticks_since_rel_update = 0;
            }
            true
        } else {
            false
        }
    }

    /// Processes a zenith Star Tracker inertial attitude sample (`5 Hz`).
    /// Automatically skipped if Earth-blinded, Sun-blinded, not updated, or failed.
    pub fn update_star_tracker(
        &mut self,
        st: &StarTrackerMeasurement,
        q_d_to_eci: &Quat,
    ) -> bool {
        if !st.status.is_valid() {
            return false;
        }
        let q_b_to_d_meas = quat_normalize(&quat_mul(&quat_conj(q_d_to_eci), &st.q_body_to_eci_meas));
        let dq = quat_mul(&quat_conj(&self.q_body_to_d_hat), &q_b_to_d_meas);
        let y_st = quat_log(&dq);

        let mut h_st: Mat3x12 = [[0.0; ESEKF_DIM]; 3];
        for (i, row) in h_st.iter_mut().enumerate() {
            row[6 + i] = 1.0;
        }

        let b = vec_normalize(&self.config.star_tracker_boresight_body);
        let sc2 = STAR_TRACKER_SIGMA_CROSS_RAD * STAR_TRACKER_SIGMA_CROSS_RAD;
        let sr2 = STAR_TRACKER_SIGMA_ROLL_RAD * STAR_TRACKER_SIGMA_ROLL_RAD;
        let diff = sr2 - sc2;
        let mut r_st = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                let d_ij = if i == j { sc2 } else { 0.0 };
                r_st[i][j] = d_ij + diff * b[i] * b[j];
            }
        }

        let accepted = self.joseph_update_3(&y_st, &h_st, &r_st, self.config.pose_gate_chi2);
        if accepted {
            self.star_tracker_updates += 1;
        }
        accepted
    }

    /// Exact same-epoch 200 Hz filter step with zero thrust-input delay:
    /// - IMU interval convention: `packet.imu` at tick `k` holds the specific force
    ///   (including thruster acceleration) and angular rate covering interval `(t_{k-1}, t_k]`.
    /// - On first call (`last_tick == None`): fuses `packet` at epoch `t_0` without
    ///   premature propagation, then refreshes posterior `omega_rel_body_hat`.
    /// - On subsequent calls (`packet.tick > prev`): propagates across the elapsed
    ///   interval `(t_prev, t_k]` using `packet.imu` (zero 1-tick thrust lag) and
    ///   advances `ticks_since_rel_update` by exact `packet.tick - prev_tick`, fuses
    ///   `packet` at `t_k`, and refreshes posterior `omega_rel_body_hat`.
    pub fn step_packet(&mut self, packet: &SensorPacket, ctx: &TargetOrbitalContext, dt: f64) {
        if let Some(prev_tick) = self.last_tick
            && packet.tick > prev_tick
        {
            let delta_ticks = packet.tick - prev_tick;
            let elapsed_dt = (delta_ticks as f64) * dt;
            self.propagate_interval(&packet.imu, ctx, elapsed_dt, delta_ticks);
        }
        let _ = self.update_star_tracker(&packet.star_tracker, &ctx.q_d_to_eci);
        let _ = self.update_lidar(&packet.lidar);
        let _ = self.update_optical_pdt(&packet.optical_pdt);
        self.refresh_omega_rel(&packet.imu, &ctx.omega_d_in_d);
        self.last_imu = Some(packet.imu);
        self.last_tick = Some(packet.tick);
    }

    /// Verifies strict positive definiteness of the `12x12` covariance matrix `cov`
    /// via exact Cholesky factorization (`L L^T = P`).
    pub fn is_cov_spd(&self) -> bool {
        let mut l = mat12_zero();
        for i in 0..ESEKF_DIM {
            for j in 0..=i {
                let mut sum = self.cov[i][j];
                for k in 0..j {
                    sum -= l[i][k] * l[j][k];
                }
                if i == j {
                    if !sum.is_finite() || sum <= 0.0 {
                        return false;
                    }
                    l[i][j] = libm::sqrt(sum);
                } else {
                    l[i][j] = sum / l[j][j];
                }
            }
        }
        true
    }

    /// Computes exact 12-state Normalized Estimation Error Squared `NEES = e^T P^-1 e`
    /// on the internal CoM state via `#![no_std]` Cholesky factorization (`L L^T = P`).
    /// Returns `None` if `P` fails strict positive definiteness.
    pub fn compute_nees_com(
        &self,
        p_com_d_true: &Vec3,
        v_com_d_true: &Vec3,
        q_body_to_d_true: &Quat,
        b_g_true: &Vec3,
    ) -> Option<f64> {
        let dp = vec_sub(p_com_d_true, &self.p_com_d_hat);
        let dv = vec_sub(v_com_d_true, &self.v_com_d_hat);
        let dth = quat_log(&quat_mul(&quat_conj(&self.q_body_to_d_hat), q_body_to_d_true));
        let dbg = vec_sub(b_g_true, &self.b_g_hat);
        let e = [
            dp[0], dp[1], dp[2], dv[0], dv[1], dv[2], dth[0], dth[1], dth[2], dbg[0], dbg[1],
            dbg[2],
        ];

        let mut l = mat12_zero();
        for i in 0..ESEKF_DIM {
            for j in 0..=i {
                let mut sum = self.cov[i][j];
                for k in 0..j {
                    sum -= l[i][k] * l[j][k];
                }
                if i == j {
                    if !sum.is_finite() || sum <= 0.0 {
                        return None;
                    }
                    l[i][j] = libm::sqrt(sum);
                } else {
                    l[i][j] = sum / l[j][j];
                }
            }
        }

        let mut z = [0.0_f64; ESEKF_DIM];
        let mut nees = 0.0_f64;
        for i in 0..ESEKF_DIM {
            let mut sum = e[i];
            for k in 0..i {
                sum -= l[i][k] * z[k];
            }
            z[i] = sum / l[i][i];
            nees += z[i] * z[i];
        }
        if nees.is_finite() { Some(nees) } else { None }
    }
}

/// Canonical whole-state FNV-1a hash covering EVERY field of [`EsEkf12`]
/// (including `config`, nominal state, `last_imu`, `last_tick`, all 144 covariance entries, and counters).
pub fn hash_esekf_state(mut h: u64, ekf: &EsEkf12) -> u64 {
    h = hash_vec3(h, &ekf.config.ring_offset_body_m);
    h = hash_vec3(h, &ekf.config.target_ring_in_d_m);
    h = hash_vec3(h, &ekf.config.star_tracker_boresight_body);
    h = hash_byte(h, u8::from(ekf.config.lidar_quantization_enabled));
    h = hash_f64(h, ekf.config.sigma_accel_proc_m_s32);
    h = hash_f64(h, ekf.config.sigma_gyro_arw_rad_sqrt_s);
    h = hash_f64(h, ekf.config.sigma_gyro_bias_rw_rad_s32);
    h = hash_f64(h, ekf.config.lidar_gate_chi2);
    h = hash_f64(h, ekf.config.pose_gate_chi2);

    h = hash_vec3(h, &ekf.p_com_d_hat);
    h = hash_vec3(h, &ekf.v_com_d_hat);
    h = hash_quat(h, &ekf.q_body_to_d_hat);
    h = hash_vec3(h, &ekf.b_g_hat);
    h = hash_vec3(h, &ekf.omega_rel_body_hat);
    match ekf.last_tick {
        Some(t) => {
            h = hash_byte(h, 1);
            h = hash_u64(h, t);
        }
        None => {
            h = hash_byte(h, 0);
        }
    }
    match ekf.last_imu {
        Some(imu) => {
            h = hash_byte(h, 1);
            h = hash_vec3(h, &imu.omega_body_meas);
            h = hash_vec3(h, &imu.specific_force_body_meas);
            h = hash_vec3(h, &imu.gyro_bias_rad_s);
        }
        None => {
            h = hash_byte(h, 0);
        }
    }
    for row in &ekf.cov {
        for &val in row {
            h = hash_f64(h, val);
        }
    }
    h = hash_u64(h, ekf.ticks_since_rel_update);
    h = hash_u64(h, ekf.lidar_updates);
    h = hash_u64(h, ekf.optical_updates);
    h = hash_u64(h, ekf.star_tracker_updates);
    h = hash_u64(h, ekf.gated_rejections);
    h
}

/// Convenience constant exposing [`IMU_ACCEL_VRW_M_S32`] for callers checking IMU noise floors.
pub const ESEKF_IMU_ACCEL_VRW_M_S32: f64 = IMU_ACCEL_VRW_M_S32;
