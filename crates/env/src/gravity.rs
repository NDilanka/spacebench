//! Earth central two-body gravity, cancellation-safe Battin/Encke differential
//! two-body gravity, and EGM96/EGM2008 zonal harmonics (`J2`, `J3`, `J4`).

use crate::constants::{J2_EARTH, J3_EARTH, J4_EARTH, MU_EARTH_M3_S2, R_EARTH_EGM_M};
use crate::math::{vec_add, vec_dot, vec_norm, vec_norm_sq, vec_sub};
use spacebench_core::Vec3;

/// Gravity field configuration flags for ablation and error-budget studies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GravityConfig {
    /// Earth gravitational parameter `mu` (m^3/s^2).
    pub mu: f64,
    /// Reference equatorial radius `R_E` for zonal harmonics (m).
    pub r_earth: f64,
    /// Enable `J2` oblateness zonal harmonic.
    pub enable_j2: bool,
    /// Enable `J3` pear-shape zonal harmonic.
    pub enable_j3: bool,
    /// Enable `J4` zonal harmonic.
    pub enable_j4: bool,
}

impl GravityConfig {
    /// Pure central two-body gravity (no zonal harmonics).
    pub const TWO_BODY: Self = Self {
        mu: MU_EARTH_M3_S2,
        r_earth: R_EARTH_EGM_M,
        enable_j2: false,
        enable_j3: false,
        enable_j4: false,
    };

    /// Two-body + `J2` only.
    pub const J2_ONLY: Self = Self {
        mu: MU_EARTH_M3_S2,
        r_earth: R_EARTH_EGM_M,
        enable_j2: true,
        enable_j3: false,
        enable_j4: false,
    };

    /// Full EGM96 zonal stack (`J2 + J3 + J4`).
    pub const FULL_ZONAL: Self = Self {
        mu: MU_EARTH_M3_S2,
        r_earth: R_EARTH_EGM_M,
        enable_j2: true,
        enable_j3: true,
        enable_j4: true,
    };
}

/// Central two-body gravitational acceleration `-mu * r / |r|^3` in ECI (m/s^2).
pub fn two_body_accel(r: &Vec3, mu: f64) -> Vec3 {
    let r2 = vec_norm_sq(r);
    let r_mag = libm::sqrt(r2);
    let inv_r3 = -mu / (r2 * r_mag);
    [inv_r3 * r[0], inv_r3 * r[1], inv_r3 * r[2]]
}

/// Battin's cancellation-safe auxiliary function:
/// `f(q) = q * (3 + 3*q + q^2) / (1 + (1 + q)^(3/2))`
/// where `q = (2 * (r_t . rho) + |rho|^2) / |r_t|^2` and `r_c = r_t + rho`.
///
/// Satisfies `(1 + q)^(3/2) - 1 = f(q)` identically without subtracting
/// nearly-equal numbers near `q = 0`.
#[inline]
pub fn battin_f_q(q: f64) -> f64 {
    let one_plus_q = 1.0 + q;
    let s3 = one_plus_q * libm::sqrt(one_plus_q);
    q * (3.0 + 3.0 * q + q * q) / (1.0 + s3)
}

/// Cancellation-safe Encke/Battin relative two-body gravitational acceleration
/// `a_rel = -mu * ((r_t + rho)/|r_t + rho|^3 - r_t/|r_t|^3)` in ECI (m/s^2).
///
/// Algebra (Battin, *An Introduction to the Mathematics and Methods of
/// Astrodynamics*, §9.3, Eq. 9.24):
/// ```text
/// q = (2 * (r_t . rho) + |rho|^2) / |r_t|^2
/// s^3 = (1 + q)^(3/2) = |r_c|^3 / |r_t|^3
/// f(q) = s^3 - 1 = q * (3 + 3q + q^2) / (1 + s^3)
/// a_rel = -(mu / (|r_t|^3 * s^3)) * (rho - f(q) * r_t)
/// ```
/// As `|rho| -> 0`, this smoothly approaches the exact linearized tidal term
/// `(mu / |r_t|^3) * (3 * (e_R . rho) * e_R - rho)` with full binary64 precision.
pub fn encke_two_body_relative_accel(r_target: &Vec3, rho: &Vec3, mu: f64) -> Vec3 {
    let rt2 = vec_norm_sq(r_target);
    let rt = libm::sqrt(rt2);
    let q = (2.0 * vec_dot(r_target, rho) + vec_norm_sq(rho)) / rt2;
    let one_plus_q = 1.0 + q;
    let s3 = one_plus_q * libm::sqrt(one_plus_q);
    let fq = q * (3.0 + 3.0 * q + q * q) / (1.0 + s3);
    let coeff = -mu / (rt2 * rt * s3);
    [
        coeff * (rho[0] - fq * r_target[0]),
        coeff * (rho[1] - fq * r_target[1]),
        coeff * (rho[2] - fq * r_target[2]),
    ]
}

/// Linearized circular-orbit Clohessy-Wiltshire tidal gravity acceleration in ECI:
/// `a_cw = (mu / |r_t|^3) * (3 * (e_R . rho) * e_R - rho)`.
/// Useful for directly computing nonlinear two-body minus CW residuals in `E2.0`.
pub fn linearized_cw_tidal_accel(r_target: &Vec3, rho: &Vec3, mu: f64) -> Vec3 {
    let rt2 = vec_norm_sq(r_target);
    let rt = libm::sqrt(rt2);
    let n2 = mu / (rt2 * rt);
    let er = [r_target[0] / rt, r_target[1] / rt, r_target[2] / rt];
    let dot = vec_dot(&er, rho);
    [
        n2 * (3.0 * er[0] * dot - rho[0]),
        n2 * (3.0 * er[1] * dot - rho[1]),
        n2 * (3.0 * er[2] * dot - rho[2]),
    ]
}

/// `J2` zonal harmonic acceleration in ECI (m/s^2).
/// Gradient of `U_J2 = -(mu / r) * J2 * (R_E / r)^2 * 0.5 * (3 (z/r)^2 - 1)`.
pub fn j2_accel(r: &Vec3, mu: f64, r_earth: f64) -> Vec3 {
    let r2 = vec_norm_sq(r);
    let r_mag = libm::sqrt(r2);
    let s = r[2] / r_mag;
    let s2 = s * s;
    let re2 = r_earth * r_earth;
    let c2 = -1.5 * J2_EARTH * mu * re2 / (r2 * r2 * r_mag);
    let xy_factor = 1.0 - 5.0 * s2;
    let z_factor = 3.0 - 5.0 * s2;
    [
        c2 * r[0] * xy_factor,
        c2 * r[1] * xy_factor,
        c2 * r[2] * z_factor,
    ]
}

/// `J3` zonal harmonic acceleration in ECI (m/s^2).
/// Gradient of `U_J3 = -(mu / r) * J3 * (R_E / r)^3 * 0.5 * (5 (z/r)^3 - 3 (z/r))`.
pub fn j3_accel(r: &Vec3, mu: f64, r_earth: f64) -> Vec3 {
    let r2 = vec_norm_sq(r);
    let r_mag = libm::sqrt(r2);
    let s = r[2] / r_mag;
    let s2 = s * s;
    let re3 = r_earth * r_earth * r_earth;
    let r5 = r2 * r2 * r_mag;
    let r7 = r5 * r2;
    let c3_xy = 2.5 * J3_EARTH * mu * re3 / r7;
    let xy_factor = r[2] * (7.0 * s2 - 3.0);
    let c3_z = 0.5 * J3_EARTH * mu * re3 / r5;
    let z_factor = 35.0 * s2 * s2 - 30.0 * s2 + 3.0;
    [
        c3_xy * r[0] * xy_factor,
        c3_xy * r[1] * xy_factor,
        c3_z * z_factor,
    ]
}

/// `J4` zonal harmonic acceleration in ECI (m/s^2).
/// Gradient of `U_J4 = -(mu / r) * J4 * (R_E / r)^4 * (1/8) * (35 s^4 - 30 s^2 + 3)`.
pub fn j4_accel(r: &Vec3, mu: f64, r_earth: f64) -> Vec3 {
    let r2 = vec_norm_sq(r);
    let r_mag = libm::sqrt(r2);
    let s = r[2] / r_mag;
    let s2 = s * s;
    let s4 = s2 * s2;
    let re2 = r_earth * r_earth;
    let re4 = re2 * re2;
    let r7 = r2 * r2 * r2 * r_mag;
    let c4_xy = (15.0 / 8.0) * J4_EARTH * mu * re4 / r7;
    let xy_factor = 21.0 * s4 - 14.0 * s2 + 1.0;
    let c4_z = (5.0 / 8.0) * J4_EARTH * mu * re4 / r7;
    let z_factor = 63.0 * s4 - 70.0 * s2 + 15.0;
    [
        c4_xy * r[0] * xy_factor,
        c4_xy * r[1] * xy_factor,
        c4_z * r[2] * z_factor,
    ]
}

/// Total inertial gravitational acceleration (two-body + enabled zonal harmonics) in ECI.
pub fn total_gravity_accel(r: &Vec3, cfg: &GravityConfig) -> Vec3 {
    let mut a = two_body_accel(r, cfg.mu);
    if cfg.enable_j2 {
        a = vec_add(&a, &j2_accel(r, cfg.mu, cfg.r_earth));
    }
    if cfg.enable_j3 {
        a = vec_add(&a, &j3_accel(r, cfg.mu, cfg.r_earth));
    }
    if cfg.enable_j4 {
        a = vec_add(&a, &j4_accel(r, cfg.mu, cfg.r_earth));
    }
    a
}

/// Enabled zonal-only gravitational acceleration (`J2 + J3 + J4`) at position `r` in ECI.
pub fn zonal_gravity_accel(r: &Vec3, cfg: &GravityConfig) -> Vec3 {
    let mut a = [0.0; 3];
    if cfg.enable_j2 {
        a = vec_add(&a, &j2_accel(r, cfg.mu, cfg.r_earth));
    }
    if cfg.enable_j3 {
        a = vec_add(&a, &j3_accel(r, cfg.mu, cfg.r_earth));
    }
    if cfg.enable_j4 {
        a = vec_add(&a, &j4_accel(r, cfg.mu, cfg.r_earth));
    }
    a
}

/// Differential gravitational acceleration on chaser (`r_t + rho`) minus target (`r_t`) in ECI.
/// Uses Battin's cancellation-safe formulation for the dominant two-body term and
/// direct differences for the smaller zonal harmonics (`J2`, `J3`, `J4`).
pub fn relative_gravity_accel(r_target: &Vec3, rho: &Vec3, cfg: &GravityConfig) -> Vec3 {
    let mut a = encke_two_body_relative_accel(r_target, rho, cfg.mu);
    if cfg.enable_j2 || cfg.enable_j3 || cfg.enable_j4 {
        let r_chaser = vec_add(r_target, rho);
        let dz = vec_sub(
            &zonal_gravity_accel(&r_chaser, cfg),
            &zonal_gravity_accel(r_target, cfg),
        );
        a = vec_add(&a, &dz);
    }
    a
}

/// Zonal-only gravitational potential `U_zonal(r)` (m^2/s^2) without the dominant
/// central `mu/r` term, enabling full-precision finite-difference gradient checks.
pub fn zonal_potential(r: &Vec3, cfg: &GravityConfig) -> f64 {
    let r_mag = vec_norm(r);
    let s = r[2] / r_mag;
    let s2 = s * s;
    let re_r = cfg.r_earth / r_mag;
    let mut u = 0.0;
    if cfg.enable_j2 {
        let p2 = 0.5 * (3.0 * s2 - 1.0);
        u -= (cfg.mu / r_mag) * J2_EARTH * re_r * re_r * p2;
    }
    if cfg.enable_j3 {
        let p3 = 0.5 * s * (5.0 * s2 - 3.0);
        u -= (cfg.mu / r_mag) * J3_EARTH * re_r * re_r * re_r * p3;
    }
    if cfg.enable_j4 {
        let p4 = 0.125 * (35.0 * s2 * s2 - 30.0 * s2 + 3.0);
        u -= (cfg.mu / r_mag) * J4_EARTH * re_r * re_r * re_r * re_r * p4;
    }
    u
}

/// Exact total gravitational potential `U(r) = mu/r + U_zonal(r)` (m^2/s^2).
pub fn gravity_potential(r: &Vec3, cfg: &GravityConfig) -> f64 {
    cfg.mu / vec_norm(r) + zonal_potential(r, cfg)
}
