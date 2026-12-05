//! Solar Radiation Pressure (SRP) and cylindrical / conical Earth shadow eclipse
//! geometry (umbra, penumbra, sunlit).

use crate::constants::{
    ASTRONOMICAL_UNIT_M, R_EARTH_WGS84_M, R_SUN_M, SOLAR_RADIATION_PRESSURE_1AU_N_M2,
};
use crate::math::{vec_add, vec_dot, vec_norm, vec_normalize, vec_scale, vec_sub};
use spacebench_core::Vec3;

/// Earth shadow model selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EclipseModel {
    /// Sharp cylindrical Earth shadow of radius `R_EARTH_WGS84_M`.
    Cylindrical,
    /// Dual-cone umbra + penumbra shadow geometry using `R_EARTH`, `R_SUN`, and 1 AU.
    Conical,
}

/// Instantaneous solar illumination status of a spacecraft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EclipseRegime {
    /// Fully sunlit (`illumination = 1.0`).
    Sunlit,
    /// Partial solar occultation in Earth's penumbra (`0.0 < illumination < 1.0`).
    Penumbra,
    /// Total Earth shadow / umbra (`illumination = 0.0`).
    Umbra,
}

/// Evaluation result of Earth shadow geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EclipseSample {
    /// Discrete shadow regime.
    pub regime: EclipseRegime,
    /// Fractional solar flux illumination `nu in [0.0, 1.0]`.
    pub illumination: f64,
}

/// Spacecraft Solar Radiation Pressure (SRP) properties.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SrpProperties {
    /// Reflectivity coefficient `Cr` (`1.0` = pure absorber, `2.0` = mirror).
    pub cr: f64,
    /// Effective illuminated area `A_srp` (m^2).
    pub area_m2: f64,
    /// Spacecraft mass `m` (kg).
    pub mass_kg: f64,
}

/// Evaluates Earth shadow regime and illumination fraction `nu in [0, 1]` at
/// ECI position `r_eci` given unit vector `sun_dir_eci` pointing from Earth to Sun.
pub fn evaluate_eclipse(
    r_eci: &Vec3,
    sun_dir_eci: &Vec3,
    model: EclipseModel,
) -> EclipseSample {
    let s_hat = vec_normalize(sun_dir_eci);
    let proj = vec_dot(r_eci, &s_hat);
    if proj >= 0.0 {
        return EclipseSample {
            regime: EclipseRegime::Sunlit,
            illumination: 1.0,
        };
    }

    // Spacecraft is behind Earth relative to Sun; `x = -proj > 0` is shadow depth.
    let x = -proj;
    let perp = vec_sub(r_eci, &vec_scale(&s_hat, proj));
    let p = vec_norm(&perp);

    match model {
        EclipseModel::Cylindrical => {
            if p < R_EARTH_WGS84_M {
                EclipseSample {
                    regime: EclipseRegime::Umbra,
                    illumination: 0.0,
                }
            } else {
                EclipseSample {
                    regime: EclipseRegime::Sunlit,
                    illumination: 1.0,
                }
            }
        }
        EclipseModel::Conical => {
            let sin_u = (R_SUN_M - R_EARTH_WGS84_M) / ASTRONOMICAL_UNIT_M;
            let cos_u = libm::sqrt(1.0 - sin_u * sin_u);
            let tan_u = sin_u / cos_u;
            let sin_p = (R_SUN_M + R_EARTH_WGS84_M) / ASTRONOMICAL_UNIT_M;
            let cos_p = libm::sqrt(1.0 - sin_p * sin_p);
            let tan_p = sin_p / cos_p;

            // Exact tangent-cone radii at shadow depth x: intercept at x=0 is R_E / cos(alpha).
            let r_u = R_EARTH_WGS84_M / cos_u - x * tan_u;
            let r_p = R_EARTH_WGS84_M / cos_p + x * tan_p;

            if p <= r_u {
                EclipseSample {
                    regime: EclipseRegime::Umbra,
                    illumination: 0.0,
                }
            } else if p >= r_p {
                EclipseSample {
                    regime: EclipseRegime::Sunlit,
                    illumination: 1.0,
                }
            } else {
                // Smooth linear-in-radius fractional illumination across the thin
                // (~20-40 km wide at LEO) penumbra cone.
                let nu = ((p - r_u) / (r_p - r_u)).clamp(0.0, 1.0);
                EclipseSample {
                    regime: EclipseRegime::Penumbra,
                    illumination: nu,
                }
            }
        }
    }
}

/// Closed-form cylindrical shadow eclipse fraction for a circular orbit of radius `a`
/// and orbital beta angle `beta_rad` (`|beta| < pi/2`):
///
/// `f_ecl = (1 / pi) * acos( sqrt(1 - (R_E / a)^2) / cos(beta) )` when
/// `cos(beta) > sqrt(1 - (R_E / a)^2)`, and `0.0` in full-sun beta-angle regimes.
/// At `beta = 0`: simplifies identically to `(1 / pi) * asin(R_E / a)`.
pub fn closed_form_cylindrical_eclipse_fraction(semi_major_axis_m: f64, beta_rad: f64) -> f64 {
    let ratio = R_EARTH_WGS84_M / semi_major_axis_m;
    if ratio >= 1.0 {
        return 0.5;
    }
    let cos_beta = libm::cos(beta_rad).abs();
    let crit = libm::sqrt(1.0 - ratio * ratio);
    if cos_beta <= crit {
        return 0.0;
    }
    libm::acos(crit / cos_beta) / core::f64::consts::PI
}

/// Solar Radiation Pressure acceleration in ECI (m/s^2):
/// `a_srp = -nu * P_sun * Cr * (A_srp / m) * s_hat`.
pub fn srp_accel(
    r_eci: &Vec3,
    sun_dir_eci: &Vec3,
    props: &SrpProperties,
    eclipse_model: EclipseModel,
) -> Vec3 {
    if props.area_m2 == 0.0 || props.cr == 0.0 {
        return [0.0; 3];
    }
    let s_hat = vec_normalize(sun_dir_eci);
    let sample = evaluate_eclipse(r_eci, &s_hat, eclipse_model);
    if sample.illumination == 0.0 {
        return [0.0; 3];
    }
    let mag = -sample.illumination
        * SOLAR_RADIATION_PRESSURE_1AU_N_M2
        * props.cr
        * (props.area_m2 / props.mass_kg);
    vec_scale(&s_hat, mag)
}

/// Differential SRP acceleration on chaser minus target in ECI (m/s^2).
pub fn relative_srp_accel(
    r_target: &Vec3,
    rho: &Vec3,
    sun_dir_eci: &Vec3,
    target_props: &SrpProperties,
    chaser_props: &SrpProperties,
    eclipse_model: EclipseModel,
) -> Vec3 {
    let r_chaser = vec_add(r_target, rho);
    let a_c = srp_accel(&r_chaser, sun_dir_eci, chaser_props, eclipse_model);
    let a_t = srp_accel(r_target, sun_dir_eci, target_props, eclipse_model);
    vec_sub(&a_c, &a_t)
}
