//! Tabulated NRLMSIS-2.0-class LEO thermospheric density model and co-rotating
//! aerodynamic drag acceleration.
//!
//! # Provenance
//! Density profiles across Solar Minimum (`F10.7 = 70, Ap = 4`), Solar Mean
//! (`F10.7 = 140, Ap = 15`), and Solar Maximum (`F10.7 = 220, Ap = 30`) are
//! tagged `DERIVED/ESTIMATE` piecewise-exponential tables calibrated to
//! standard LEO thermosphere profiles (Vallado, *Fundamentals of Astrodynamics
//! and Applications*, Table 8-4; NRLMSIS-2.0 Emmert et al. 2021, Earth and
//! Space Science 8, e2020EA001321, https://doi.org/10.1029/2020EA001321).

use crate::constants::{EARTH_FLATTENING_WGS84, OMEGA_EARTH_RAD_S, R_EARTH_WGS84_M};
use crate::math::{vec_add, vec_norm, vec_sub};
use spacebench_core::Vec3;

/// Solar & geomagnetic activity regime for LEO thermospheric density.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolarActivity {
    /// Quiet sun (`F10.7 ~ 70 sfu, Ap ~ 4`): ~`5e-13 kg/m^3` at 415 km.
    Low,
    /// Moderate / nominal solar activity (`F10.7 ~ 140 sfu, Ap ~ 15`): ~`2.5e-12 kg/m^3` at 415 km.
    Mean,
    /// Active sun / solar maximum (`F10.7 ~ 220 sfu, Ap ~ 30`): ~`7.5e-12 kg/m^3` at 415 km.
    High,
}

/// Aerodynamic drag properties of a spacecraft (`Cd * A / m`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragProperties {
    /// Drag coefficient `Cd` (dimensionless).
    pub cd: f64,
    /// Cross-sectional drag area `A` (m^2).
    pub area_m2: f64,
    /// Spacecraft mass `m` (kg).
    pub mass_kg: f64,
}

impl DragProperties {
    /// Ballistic parameter `Cd * A / m` (m^2/kg).
    #[inline]
    pub fn ballistic_coeff(&self) -> f64 {
        self.cd * self.area_m2 / self.mass_kg
    }
}

/// Altitude grid knots in km for piecewise log-linear (exponential) density interpolation.
const ALT_KNOTS_KM: [f64; 10] = [
    200.0, 250.0, 300.0, 350.0, 400.0, 420.0, 450.0, 500.0, 550.0, 600.0,
];

/// DERIVED/ESTIMATE. NRLMSIS-2.0-class density at Solar Minimum (kg/m^3).
const RHO_LOW_KG_M3: [f64; 10] = [
    1.78e-10, 3.60e-11, 8.70e-12, 2.35e-12, 6.95e-13, 4.45e-13, 2.25e-13, 7.60e-14, 2.75e-14,
    1.08e-14,
];

/// DERIVED/ESTIMATE. NRLMSIS-2.0-class density at Solar Mean (kg/m^3).
const RHO_MEAN_KG_M3: [f64; 10] = [
    2.78e-10, 7.25e-11, 2.15e-11, 7.20e-12, 2.65e-12, 1.85e-12, 1.07e-12, 4.40e-13, 1.90e-13,
    8.60e-14,
];

/// DERIVED/ESTIMATE. NRLMSIS-2.0-class density at Solar Maximum (kg/m^3).
const RHO_HIGH_KG_M3: [f64; 10] = [
    3.95e-10, 1.25e-10, 4.45e-11, 1.78e-11, 7.80e-12, 5.75e-12, 3.65e-12, 1.75e-12, 8.80e-13,
    4.55e-13,
];

/// Approximate geodetic altitude above the WGS 84 reference ellipsoid (m).
///
/// Uses the first-order oblate ellipsoid surface radius
/// `R_surf(phi) = R_E * (1 - f * sin^2(phi))` where `sin(phi) = z / |r|`,
/// accurate to `< 50 m` at LEO altitudes (negligible vs. `~55 km` scale height).
pub fn geodetic_altitude_m(r_eci: &Vec3) -> f64 {
    let r = vec_norm(r_eci);
    let sin_lat = r_eci[2] / r;
    let r_surf = R_EARTH_WGS84_M * (1.0 - EARTH_FLATTENING_WGS84 * sin_lat * sin_lat);
    r - r_surf
}

/// Evaluates thermospheric mass density `rho(h)` (kg/m^3) via piecewise
/// exponential interpolation on the NRLMSIS-2.0-class altitude table.
pub fn atmospheric_density_kg_m3(altitude_m: f64, activity: SolarActivity) -> f64 {
    let h_km = altitude_m * 1e-3;
    let table = match activity {
        SolarActivity::Low => &RHO_LOW_KG_M3,
        SolarActivity::Mean => &RHO_MEAN_KG_M3,
        SolarActivity::High => &RHO_HIGH_KG_M3,
    };

    if h_km <= ALT_KNOTS_KM[0] {
        // Exponential extrapolation below 200 km using the first slab's scale height.
        let dh = ALT_KNOTS_KM[1] - ALT_KNOTS_KM[0];
        let inv_h = (libm::log(table[0]) - libm::log(table[1])) / dh;
        return table[0] * libm::exp((ALT_KNOTS_KM[0] - h_km) * inv_h);
    }
    let last = ALT_KNOTS_KM.len() - 1;
    if h_km >= ALT_KNOTS_KM[last] {
        // Exponential extrapolation above 600 km using the top slab's scale height.
        let dh = ALT_KNOTS_KM[last] - ALT_KNOTS_KM[last - 1];
        let inv_h = (libm::log(table[last - 1]) - libm::log(table[last])) / dh;
        return table[last] * libm::exp(-(h_km - ALT_KNOTS_KM[last]) * inv_h);
    }

    // Locate containing altitude bracket [i, i+1].
    let mut i = 0_usize;
    while i + 1 < last && h_km > ALT_KNOTS_KM[i + 1] {
        i += 1;
    }
    let h0 = ALT_KNOTS_KM[i];
    let h1 = ALT_KNOTS_KM[i + 1];
    let frac = (h_km - h0) / (h1 - h0);
    let ln_rho = libm::log(table[i]) * (1.0 - frac) + libm::log(table[i + 1]) * frac;
    libm::exp(ln_rho)
}

/// Velocity of the spacecraft relative to Earth's co-rotating atmosphere in ECI (m/s):
/// `v_rel = v_eci - omega_earth x r_eci`, where `omega_earth = [0, 0, OMEGA_EARTH]`.
#[inline]
pub fn atmosphere_relative_velocity(r_eci: &Vec3, v_eci: &Vec3) -> Vec3 {
    [
        v_eci[0] + OMEGA_EARTH_RAD_S * r_eci[1],
        v_eci[1] - OMEGA_EARTH_RAD_S * r_eci[0],
        v_eci[2],
    ]
}

/// Inertial aerodynamic drag acceleration in ECI (m/s^2):
/// `a_drag = -0.5 * rho(h) * (Cd * A / m) * |v_rel| * v_rel`.
pub fn drag_accel(
    r_eci: &Vec3,
    v_eci: &Vec3,
    props: &DragProperties,
    activity: SolarActivity,
) -> Vec3 {
    let alt_m = geodetic_altitude_m(r_eci);
    let rho = atmospheric_density_kg_m3(alt_m, activity);
    let v_rel = atmosphere_relative_velocity(r_eci, v_eci);
    let v_mag = vec_norm(&v_rel);
    let factor = -0.5 * rho * props.ballistic_coeff() * v_mag;
    [factor * v_rel[0], factor * v_rel[1], factor * v_rel[2]]
}

/// Differential atmospheric drag acceleration on chaser minus target in ECI (m/s^2).
pub fn relative_drag_accel(
    r_target: &Vec3,
    v_target: &Vec3,
    rho: &Vec3,
    v_rho: &Vec3,
    target_props: &DragProperties,
    chaser_props: &DragProperties,
    activity: SolarActivity,
) -> Vec3 {
    let r_chaser = vec_add(r_target, rho);
    let v_chaser = vec_add(v_target, v_rho);
    let a_c = drag_accel(&r_chaser, &v_chaser, chaser_props, activity);
    let a_t = drag_accel(r_target, v_target, target_props, activity);
    vec_sub(&a_c, &a_t)
}
