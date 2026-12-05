//! Propellant mass, center-of-mass (CoM), and inertia tensor depletion model.
//!
//! # Provenance
//! - Initial wet mass (`12,000 kg`) and principal inertia (`[28,000, 55,000, 55,000]`):
//!   `ESTIMATE` matching `DESIGN.md` / IDSS Rev F 10-15 t design envelope.
//! - Vacuum `Isp` (`300 s`), initial usable propellant (`1,388 kg`), and propellant
//!   tank CoM offset (`[-1.10, 0.0, 0.0] m` in service section): `ESTIMATE`
//!   (SpaceX does not publish Crew Dragon internal tank mass properties).
//! - Verified analytically against the Tsiolkovsky rocket equation
//!   `dV = Isp * g0 * ln(m0 / m1)` to `< 1e-9` relative error.

use spacebench_core::{Mat3, Vec3};
use spacebench_env::constants::{
    ESTIMATE_DRAGON_INERTIA_KG_M2, ESTIMATE_DRAGON_MASS_KG, ESTIMATE_DRACO_ISP_S, G0_M_S2,
};

/// Propellant depletion configuration and instantaneous mass-property state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MassPropertyState {
    /// Dry vehicle mass excluding usable Draco propellant (kg). `ESTIMATE`.
    pub dry_mass_kg: f64,
    /// Dry vehicle CoM in structural body frame (m). `ESTIMATE`.
    pub dry_com_body_m: Vec3,
    /// Dry vehicle inertia tensor about `dry_com_body_m` (kg m^2). `ESTIMATE`.
    pub dry_inertia_kg_m2: Mat3,
    /// Remaining usable Draco propellant mass (kg).
    pub prop_mass_kg: f64,
    /// Initial usable propellant mass (kg) for reporting propellant fraction.
    pub initial_prop_mass_kg: f64,
    /// Propellant tank cluster CoM in structural body frame (m). `ESTIMATE`.
    pub prop_tank_com_body_m: Vec3,
    /// Propellant specific radius-of-gyration squared `k_p^2` about tank CoM (m^2). `ESTIMATE`.
    pub prop_rg_sq_m2: f64,
    /// Vacuum specific impulse `Isp` (s). `ESTIMATE`.
    pub isp_s: f64,
}

impl MassPropertyState {
    /// Nominal Dragon-class wet vehicle (`12,000 kg` total = `10,612 kg` dry +
    /// `1,388 kg` MMH/NTO propellant, `Isp = 300 s`), constructed so initial wet
    /// CoM is `[0, 0, 0]` and initial wet inertia matches `ESTIMATE_DRAGON_INERTIA_KG_M2`.
    pub fn dragon_nominal() -> Self {
        let total_m = ESTIMATE_DRAGON_MASS_KG;
        let prop_m = 1_388.0_f64;
        let dry_m = total_m - prop_m;
        let tank_com = [-1.10, 0.0, 0.0];
        // Choose dry_com so initial wet CoM = (dry_m * dry_com + prop_m * tank_com) / total_m == 0:
        let dry_com = [
            -(prop_m / dry_m) * tank_com[0],
            -(prop_m / dry_m) * tank_com[1],
            -(prop_m / dry_m) * tank_com[2],
        ];
        let prop_rg_sq = 1.5_f64; // ~1.22 m radius of gyration for 4 distributed tanks

        // Subtract propellant inertia (about wet CoM = 0) and dry parallel-axis term from wet I
        // so that at `prop_m == initial_prop_mass_kg`, `total_inertia()` equals `ESTIMATE_DRAGON_INERTIA_KG_M2`!
        let mut dry_i = ESTIMATE_DRAGON_INERTIA_KG_M2;
        let prop_i_at_origin = parallel_axis_contribution(prop_m, &tank_com, prop_rg_sq);
        let dry_shift_at_origin = parallel_axis_contribution(dry_m, &dry_com, 0.0);
        for r in 0..3 {
            for c in 0..3 {
                dry_i[r][c] -= prop_i_at_origin[r][c] + dry_shift_at_origin[r][c];
            }
        }

        Self {
            dry_mass_kg: dry_m,
            dry_com_body_m: dry_com,
            dry_inertia_kg_m2: dry_i,
            prop_mass_kg: prop_m,
            initial_prop_mass_kg: prop_m,
            prop_tank_com_body_m: tank_com,
            prop_rg_sq_m2: prop_rg_sq,
            isp_s: ESTIMATE_DRACO_ISP_S,
        }
    }

    /// Effective exhaust velocity `v_e = Isp * g0` (m/s).
    #[inline]
    pub fn exhaust_velocity_m_s(&self) -> f64 {
        self.isp_s * G0_M_S2
    }

    /// Instantaneous total mass `m_dry + m_prop` (kg).
    #[inline]
    pub fn total_mass_kg(&self) -> f64 {
        self.dry_mass_kg + self.prop_mass_kg
    }

    /// Instantaneous vehicle CoM offset in structural body frame (m).
    pub fn com_body_m(&self) -> Vec3 {
        let m = self.total_mass_kg();
        [
            (self.dry_mass_kg * self.dry_com_body_m[0]
                + self.prop_mass_kg * self.prop_tank_com_body_m[0])
                / m,
            (self.dry_mass_kg * self.dry_com_body_m[1]
                + self.prop_mass_kg * self.prop_tank_com_body_m[1])
                / m,
            (self.dry_mass_kg * self.dry_com_body_m[2]
                + self.prop_mass_kg * self.prop_tank_com_body_m[2])
                / m,
        ]
    }

    /// Instantaneous vehicle inertia tensor about the current CoM (kg m^2),
    /// computed via the parallel-axis (Steiner) theorem.
    pub fn inertia_about_com_kg_m2(&self) -> Mat3 {
        let com = self.com_body_m();
        let r_dry = [
            self.dry_com_body_m[0] - com[0],
            self.dry_com_body_m[1] - com[1],
            self.dry_com_body_m[2] - com[2],
        ];
        let r_prop = [
            self.prop_tank_com_body_m[0] - com[0],
            self.prop_tank_com_body_m[1] - com[1],
            self.prop_tank_com_body_m[2] - com[2],
        ];
        let dry_shift = parallel_axis_contribution(self.dry_mass_kg, &r_dry, 0.0);
        let prop_contrib =
            parallel_axis_contribution(self.prop_mass_kg, &r_prop, self.prop_rg_sq_m2);

        let mut out = self.dry_inertia_kg_m2;
        for r in 0..3 {
            for c in 0..3 {
                out[r][c] += dry_shift[r][c] + prop_contrib[r][c];
            }
        }
        out
    }

    /// Burns propellant corresponding to delivered scalar total thrust impulse
    /// `total_impulse_n_s` (sum of `|F_j| * dt` over all active thrusters).
    ///
    /// Returns `(actual_mass_burned_kg, effective_mass_for_dv_kg, delivered_scale)` where:
    /// - `effective_mass_for_dv_kg = (m0 - m1) / ln(m0 / m1)` (logarithmic mean mass)
    ///   so that `dV = (I * delivered_scale) / m_eff == v_e * ln(m0 / m1)` matches the
    ///   exact Tsiolkovsky rocket equation to binary64 precision on every tick.
    /// - `delivered_scale in [0.0, 1.0]` is `0.0` when propellant is exhausted and
    ///   `prop_remaining / dm_req` on a partial exhaustion tick, scaling delivered force,
    ///   torque, plume, and reported impulse consistently.
    pub fn consume_impulse(&mut self, total_impulse_n_s: f64) -> (f64, f64, f64) {
        let m0 = self.total_mass_kg();
        if total_impulse_n_s <= 0.0 {
            return (0.0, m0, 1.0);
        }
        if self.prop_mass_kg <= 0.0 {
            return (0.0, m0, 0.0);
        }
        let v_e = self.exhaust_velocity_m_s();
        let dm_req = total_impulse_n_s / v_e;
        let (dm, scale) = if dm_req > self.prop_mass_kg {
            let rem = self.prop_mass_kg;
            (rem, (rem / dm_req).clamp(0.0, 1.0))
        } else {
            (dm_req, 1.0)
        };
        self.prop_mass_kg -= dm;
        let m1 = self.total_mass_kg();
        // Logarithmic mean mass: m_eff = (m0 - m1) / ln(m0 / m1).
        // For tiny dm/m0 < 1e-9, use midpoint (m0 + m1)/2 to avoid 0/0 cancellation.
        let m_eff = if dm / m0 < 1e-9 {
            0.5 * (m0 + m1)
        } else {
            dm / libm::log(m0 / m1)
        };
        (dm, m_eff, scale)
    }

    /// Exact Tsiolkovsky delta-V (m/s) for burning `dm_kg` from `m0_kg` at `Isp`.
    pub fn tsiolkovsky_dv(m0_kg: f64, m1_kg: f64, isp_s: f64) -> f64 {
        isp_s * G0_M_S2 * libm::log(m0_kg / m1_kg)
    }
}

fn parallel_axis_contribution(mass: f64, r: &Vec3, rg_sq: f64) -> Mat3 {
    let r2 = r[0] * r[0] + r[1] * r[1] + r[2] * r[2];
    let mut m = [[0.0_f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let delta = if i == j { r2 + rg_sq } else { 0.0 };
            m[i][j] = mass * (delta - r[i] * r[j]);
        }
    }
    m
}
