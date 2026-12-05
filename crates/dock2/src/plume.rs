//! Far-field cosine-power RCS plume impingement load estimator on ISS IDA-2
//! docking adapter and solar arrays.
//!
//! # Provenance
//! - Physical motivation and Dragon scarfed-nozzle ISS impingement problem:
//!   `PRIMARY-SOURCED` context from Lumpkin et al., *"High Fidelity Simulations
//!   of Plume Impingement to the International Space Station"*, NASA
//!   `NTRS 20120017923` (https://ntrs.nasa.gov/citations/20120017923, PUBLIC).
//! - Analytical cosine-power dynamic pressure model (`n_p = 6.0`, `C_p = 1.8`)
//!   and simplified ISS target surface patches (IDA-2 ring, Harmony bulkhead,
//!   port/starboard solar array wings): explicitly tagged `ESTIMATE` engineering
//!   approximation (not a CFD/DSMC replacement).

use crate::draco::NUM_DRACO;
use spacebench_core::{Quat, Thruster, Vec3};
use spacebench_env::math::{quat_rotate, vec_add, vec_dot, vec_norm, vec_scale, vec_sub};

/// ESTIMATE. Cosine-power plume focusing exponent `n_p` for vacuum RCS nozzle
/// (area ratio ~80-100; normalized over exit hemisphere by `(n_p + 1) / (2 * pi)`).
pub const ESTIMATE_PLUME_COSINE_EXPONENT: f64 = 6.0;

/// ESTIMATE. Newtonian diffuse-specular momentum accommodation pressure factor `C_p`.
pub const ESTIMATE_PLUME_PRESSURE_COEFF: f64 = 1.8;

/// Simplified ISS structural surface patch expressed in target docking frame `D`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetSurfacePatch {
    /// Human-readable identifier.
    pub name: &'static str,
    /// Patch center relative to passive docking ring origin in frame `D` (m).
    pub center_d_m: Vec3,
    /// Outward surface normal unit vector in frame `D`.
    pub normal_d: Vec3,
    /// Effective exposed surface area (m^2). `ESTIMATE`.
    pub area_m2: f64,
}

/// ESTIMATE. Four representative ISS target surface patches in passive docking
/// frame `D` (`x_D = +T` closing/aft into Harmony, `y_D = +N`, `z_D = +R`;
/// origin at IDA-2 passive docking ring, outward face points `-x_D` toward chaser).
pub const ESTIMATE_ISS_TARGET_PATCHES: [TargetSurfacePatch; 4] = [
    // IDA-2 adapter collar face (outer diameter ~1.6 m, area ~2.0 m^2)
    TargetSurfacePatch {
        name: "IDA-2_Adapter_Face",
        center_d_m: [0.0, 0.0, 0.0],
        normal_d: [-1.0, 0.0, 0.0],
        area_m2: 2.0,
    },
    // Harmony Node 2 forward bulkhead behind PMA-2/IDA-2 (~4.4 m diameter, area ~14 m^2)
    TargetSurfacePatch {
        name: "Harmony_Fwd_Bulkhead",
        center_d_m: [3.2, 0.0, 0.0],
        normal_d: [-1.0, 0.0, 0.0],
        area_m2: 14.0,
    },
    // Starboard solar array wing representative centroid (~35 m out along +y_D, aft of ring)
    TargetSurfacePatch {
        name: "ISS_Solar_Array_Stbd",
        center_d_m: [18.0, 35.0, 0.0],
        normal_d: [-1.0, 0.0, 0.0],
        area_m2: 240.0,
    },
    // Port solar array wing representative centroid (~35 m out along -y_D, aft of ring)
    TargetSurfacePatch {
        name: "ISS_Solar_Array_Port",
        center_d_m: [18.0, -35.0, 0.0],
        normal_d: [-1.0, 0.0, 0.0],
        area_m2: 240.0,
    },
];

/// Instantaneous plume impingement load summary on the ISS target patches.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlumeLoadSample {
    /// Total scalar normal force impinging on IDA-2 + Harmony forward structure (N).
    pub ida_harmony_force_n: f64,
    /// Total scalar normal force impinging on ISS solar array patches (N).
    pub solar_array_force_n: f64,
    /// Maximum local impingement dynamic pressure across all patches (Pa).
    pub peak_pressure_pa: f64,
    /// Net force vector imparted onto the ISS in docking frame `D` (N).
    pub net_force_d_n: Vec3,
}

/// Evaluates far-field cosine-power plume impingement loads on ISS patches for
/// the instantaneous chaser CoM position `chaser_com_d_m` in frame `D`, body-frame
/// CoM offset `com_offset_body_m`, chaser attitude `q_body_to_d`, and per-thruster
/// normalized thrust fractions `throttles`.
pub fn evaluate_plume_impingement(
    thrusters: &[Thruster; NUM_DRACO],
    com_offset_body_m: &Vec3,
    throttles: &[f64; NUM_DRACO],
    chaser_com_d_m: &Vec3,
    q_body_to_d: &Quat,
) -> PlumeLoadSample {
    let mut out = PlumeLoadSample::default();
    let norm_factor = (ESTIMATE_PLUME_COSINE_EXPONENT + 1.0) / (2.0 * core::f64::consts::PI);

    for j in 0..NUM_DRACO {
        let u = throttles[j];
        if u <= 0.0 {
            continue;
        }
        let t = &thrusters[j];
        let thrust_n = t.force * u;
        let rel_nozzle_b = vec_sub(&t.position, com_offset_body_m);
        let nozzle_d = vec_add(chaser_com_d_m, &quat_rotate(q_body_to_d, &rel_nozzle_b));
        // Exhaust flows opposite to the push force on the chaser hull:
        let push_d = quat_rotate(q_body_to_d, &t.direction);
        let exh_d = [-push_d[0], -push_d[1], -push_d[2]];

        for (p_idx, patch) in ESTIMATE_ISS_TARGET_PATCHES.iter().enumerate() {
            let d = vec_sub(&patch.center_d_m, &nozzle_d);
            let dist = vec_norm(&d);
            if dist <= 1e-12 {
                continue;
            }
            // True unit line-of-sight vector; floor only r_eff >= 0.5 m to bound 1/R^2 pressure at contact.
            let r_eff = if dist < 0.5 { 0.5 } else { dist };
            let d_hat = vec_scale(&d, 1.0 / dist);
            let cos_theta = vec_dot(&d_hat, &exh_d);
            if cos_theta <= 0.0 {
                continue;
            }
            // Incidence on target surface (exhaust arriving against outward normal):
            let cos_alpha = -vec_dot(&d_hat, &patch.normal_d);
            if cos_alpha <= 0.0 {
                continue;
            }
            let cos_pow = libm::pow(cos_theta, ESTIMATE_PLUME_COSINE_EXPONENT);
            let q_dyn = norm_factor * (thrust_n / (r_eff * r_eff)) * cos_pow;
            let pressure_pa = ESTIMATE_PLUME_PRESSURE_COEFF * q_dyn * cos_alpha;
            let force_n = pressure_pa * patch.area_m2;

            if pressure_pa > out.peak_pressure_pa {
                out.peak_pressure_pa = pressure_pa;
            }
            if p_idx < 2 {
                out.ida_harmony_force_n += force_n;
            } else {
                out.solar_array_force_n += force_n;
            }
            // Force pushes along arriving plume direction `d_hat`
            out.net_force_d_n[0] += force_n * d_hat[0];
            out.net_force_d_n[1] += force_n * d_hat[1];
            out.net_force_d_n[2] += force_n * d_hat[2];
        }
    }

    out
}


