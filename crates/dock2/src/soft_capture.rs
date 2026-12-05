//! SpaceBench v2 Phase 4 — 6-Strut Passive Stewart-Gough Hexapod Compliant
//! Soft-Capture & Hard-Capture Mechanism (`#![no_std]`, `#![forbid(unsafe_code)]`).
//!
//! Models a Dragon-class passive compliant soft-capture system adhering to:
//! - **IDSS IDD Rev F (`NTRS 20220011643`, PUBLIC):** `Ø1200.0 mm` (`R = 0.600 m`)
//!   SCS ring mating plane, 3 inward-pointing guide petals (`120 deg`), striker
//!   dimensions (`B = 114.0 mm`, `E = 2.0 mm`), Table 3.3.1.4-1 interface load
//!   limits (including duration-aware `<= 0.1 s` dynamic compression up to
//!   `6,500 N` vs `3,500 N` static), and 12 hard-capture hooks (`31,300-44,340 N`
//!   preload, `97,150 N` seal closure).
//! - **Matthews et al. (2020), 45th Aerospace Mechanisms Symposium (PUBLIC):**
//!   3 units x (Left, Right) passive rotary helical spring + eddy-current damper
//!   attenuator arms with opposing Left/Right encoder polarity, 6 plunger
//!   microswitches (2 per petal) with capture AND loss-of-capture persistence
//!   counters, binary travel limit switches, and 3 dual-wound linear retraction
//!   actuators.
//! - **IRSIS Baseline 2019 (PUBLIC):** Free Drift activated upon resolved contact.
//!
//! # Provenance Honesty
//! Matthews et al. (2020) intentionally redacts numeric values of SpaceX rotary
//! spring stiffness, preload, eddy-current damping, crank length, and Figure 8
//! axis ticks. All mechanism stiffness, damping, and capture-funnel numbers below
//! are explicitly tagged `ESTIMATE`, calibrated strictly within IDSS Rev F Table
//! 3.3.1.4-1 interface load envelopes and verified against the dimensionless
//! response-shape calibration target (`matthews_fig8_shape_target.csv`). Note
//! that `idss_loads_ok` checks Table 3.3.1.4-1 resultant interface loads (not
//! separate Table 3.3.1.4-2 component loads).

use spacebench_core::{DT, FNV_OFFSET, Mat3, Quat, Vec3};
use spacebench_env::math::{
    f64_max, hash_byte, hash_f64, hash_quat, hash_u64, hash_vec3, mat_vec, mat3_inverse,
    quat_conj, quat_mul, quat_normalize, quat_rotate, quat_rotate_inv, vec_add, vec_cross,
    vec_dot, vec_norm, vec_scale, vec_sub,
};

const DEG_TO_RAD: f64 = core::f64::consts::PI / 180.0;

/// Number of passive Stewart-Gough attenuator struts (`3 units x Left/Right`).
pub const NUM_HEXAPOD_STRUTS: usize = 6;

/// Number of IDSS Rev F inward-pointing alignment petals (`120 deg` spacing).
pub const NUM_PETALS: usize = 3;

/// Number of plunger microswitches (`2 per petal`, `PRIMARY-SOURCED` Matthews 2020).
pub const NUM_MICROSWITCHES: usize = 6;

/// PRIMARY-SOURCED (`IDSS Rev F`, `NTRS 20220011643`). Active/passive SCS ring
/// mating plane radius (`Ø1200.0 mm` -> `0.600 m`).
pub const IDSS_SCS_RING_RADIUS_M: f64 = 0.600;

/// PRIMARY-SOURCED (`IDSS Rev F Table 3.3.1.4-1`, `NTRS 20220011643`).
/// Maximum SCS resultant interface loads (`<= 0.1 s` dynamic compression ceiling `6,500 N`).
pub const IDSS_MAX_TENSION_N: f64 = 3_900.0;
pub const IDSS_MAX_STATIC_COMPRESSION_N: f64 = 3_500.0;
pub const IDSS_MAX_DYNAMIC_COMPRESSION_N: f64 = 6_500.0;
pub const IDSS_DYNAMIC_COMPRESSION_MAX_DURATION_S: f64 = 0.10;
pub const IDSS_MAX_SHEAR_N: f64 = 3_200.0;
pub const IDSS_MAX_BENDING_NM: f64 = 2_800.0;
pub const IDSS_MAX_TORSION_NM: f64 = 1_500.0;

/// PRIMARY-SOURCED (`IDSS Rev F Sec. 3.2.3.4 & Table 3.3.2.1-1`).
/// Hard-Capture System (HCS): 12 hooks, preload band `31,300-44,340 N`, seal closure `97,150 N`.
pub const IDSS_NUM_HARD_HOOKS: u8 = 12;
pub const IDSS_HOOK_PRELOAD_NOM_N: f64 = 37_800.0;
pub const IDSS_SEAL_CLOSURE_LOAD_N: f64 = 97_150.0;

/// PRIMARY-SOURCED (`IDSS Rev F`). Striker capture width `B = 114.0 mm`, clearance `E = 2.0 mm`.
pub const IDSS_STRIKER_WIDTH_M: f64 = 0.114;
pub const IDSS_STRIKER_CLEARANCE_M: f64 = 0.002;

/// ESTIMATE. Nominal deployed Soft-Capture Ring (SCR) axial extension (`0.35 m`),
/// bulkhead anchor radius (`0.70 m`), and attenuator crank arm radius (`0.14 m`).
pub const ESTIMATE_SCR_EXTENSION_M: f64 = 0.35;
pub const ESTIMATE_HEXAPOD_BASE_RADIUS_M: f64 = 0.70;
pub const ESTIMATE_CRANK_ARM_RADIUS_M: f64 = 0.14;

/// ESTIMATE. Active ring offset forward of chaser CoM along `+x_B` (m).
pub const ESTIMATE_RING_OFFSET_X_BODY_M: f64 = 4.0;

/// DERIVED. Reduced two-body mass `(m_chaser * m_iss) / (m_chaser + m_iss)` (kg)
/// for Demo-1/2 class chaser (`12,519 kg`) and NASA OEM ISS (`477,610 kg`).
pub const DERIVED_DEMO1_REDUCED_MASS_KG: f64 =
    (12_519.0 * 477_610.0) / (12_519.0 + 477_610.0);

/// ESTIMATE. Nominal Demo-1 class chaser principal inertia tensor about CoM (kg m^2).
pub const ESTIMATE_CHASER_INERTIA_KG_M2: Mat3 = [
    [16_500.0, 0.0, 0.0],
    [0.0, 35_000.0, 0.0],
    [0.0, 0.0, 35_000.0],
];

/// ESTIMATE. Continuous microswitch capture & loss-of-capture debounce durations (s).
pub const ESTIMATE_PERSISTENCE_S: f64 = 0.50;
pub const ESTIMATE_LOSS_PERSISTENCE_S: f64 = 0.15;

/// Smooth C1 crank linearization threshold `|s| = |(L_nom - L) / r_arm|` (`asin(0.92) = 1.168 rad`,
/// strictly beyond `theta_stop_rad = 1.05 rad` so hard stops engage before tangent continuation).
const CRANK_S_LIN: f64 = 0.92;

/// Soft-capture & hard-capture state machine phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CapturePhase {
    /// Pre-contact free flight (`max_petal_x < 0`).
    Approaching = 0,
    /// Unilateral 3-petal contact & bounce repulsion (out-of-envelope impact or aborted capture).
    PetalCamming = 1,
    /// All 3 petals latched; 6-strut Stewart hexapod attenuating kinetic energy
    /// under `IRSIS 2019` Free Drift.
    Attenuating = 2,
    /// `3/3` petals latched & `6/6` microswitches debounced (`>= 0.50 s`), motion attenuated.
    SoftCaptured = 3,
    /// 3 dual-wound linear actuators physically retracting chaser bulkhead & aligning
    /// mating plane (`scr_extension_m: 0.35 m -> 0.0 m`).
    Retracting = 4,
    /// Hard-mate geometry tolerances verified; 12 hard-capture hooks preloaded & seal closed.
    HardCaptured = 5,
    /// Confirmed outward separation after failed/rejected capture (`x_ring < 0 && v_x < 0`).
    FailedBounceRetreat = 6,
}

/// Configurable parameters for the 6-strut Stewart hexapod soft-capture mechanism.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HexapodParams {
    /// Reduced two-body mass `m_eff` (kg).
    pub reduced_mass_kg: f64,
    /// Chaser rigid-body inertia tensor about CoM in body frame (kg m^2).
    pub inertia_body_kg_m2: Mat3,
    /// Active ring forward offset from chaser CoM along `+x_B` (m).
    pub ring_offset_x_m: f64,
    /// Deployed axial extension `x_ext` of the SCR ahead of the bulkhead (m).
    pub scr_extension_m: f64,
    /// Bulkhead anchor circle radius `R_base` (m).
    pub base_radius_m: f64,
    /// SCR mating plane anchor circle radius `R_ring` (`0.600 m`, `PRIMARY-SOURCED`).
    pub ring_radius_m: f64,
    /// Rotary attenuator crank arm radius `r_arm` (m).
    pub crank_arm_radius_m: f64,
    /// Per-arm rotary helical spring stiffness `k_theta` (N m / rad, `ESTIMATE`).
    pub k_theta_nm_rad: f64,
    /// Per-arm eddy-current velocity-proportional damping `c_eddy` (N m s / rad, `ESTIMATE`).
    pub c_eddy_nms_rad: f64,
    /// Per-arm caged spring preload torque `tau_preload` (N m, `ESTIMATE`).
    pub tau_preload_nm: f64,
    /// Smooth tanh transition width for preload torque (rad).
    pub preload_smooth_rad: f64,
    /// End-stop deflection angle `|theta_stop|` (rad) and stop stiffness (N m / rad).
    pub theta_stop_rad: f64,
    pub k_stop_nm_rad: f64,
    /// Binary travel limit-switch trigger threshold `|theta|` (rad, `ESTIMATE`).
    pub limit_switch_threshold_rad: f64,
    /// Per-petal striker capture lateral tolerance (m), tilt tolerance (rad),
    /// lateral speed tolerance (m/s), rate tolerance (rad/s), and closing band (m/s).
    pub max_petal_striker_err_m: f64,
    pub max_capture_tilt_rad: f64,
    pub max_capture_lat_speed_m_s: f64,
    pub max_capture_rate_rad_s: f64,
    pub min_latch_closing_m_s: f64,
    pub max_latch_closing_m_s: f64,
    /// Required continuous microswitch capture persistence duration (s) before `SoftCaptured`.
    pub persistence_s: f64,
    /// Consecutive unpressed microswitch duration (s) declaring loss of latch (Matthews 2020).
    pub loss_persistence_s: f64,
    /// Maximum attenuation time (s) before aborting capture.
    pub capture_timeout_s: f64,
    /// Linear actuator retraction rate (m/s, `ESTIMATE`).
    pub retraction_speed_m_s: f64,
}

impl HexapodParams {
    /// Nominal Demo-1 class parameters (`ESTIMATE` calibrated to `k_ax ~ 16,000 N/m`,
    /// `zeta ~ 0.30`, Matthews Fig. 8 `30-45%` overshoot, peak loads `<< 3,500 N`).
    pub const DEMO1_NOMINAL: Self = Self {
        reduced_mass_kg: DERIVED_DEMO1_REDUCED_MASS_KG,
        inertia_body_kg_m2: ESTIMATE_CHASER_INERTIA_KG_M2,
        ring_offset_x_m: ESTIMATE_RING_OFFSET_X_BODY_M,
        scr_extension_m: ESTIMATE_SCR_EXTENSION_M,
        base_radius_m: ESTIMATE_HEXAPOD_BASE_RADIUS_M,
        ring_radius_m: IDSS_SCS_RING_RADIUS_M,
        crank_arm_radius_m: ESTIMATE_CRANK_ARM_RADIUS_M,
        k_theta_nm_rad: 90.0,
        c_eddy_nms_rad: 55.6,
        tau_preload_nm: 0.35,
        preload_smooth_rad: 0.04,
        theta_stop_rad: 1.05,
        k_stop_nm_rad: 2_500.0,
        limit_switch_threshold_rad: 0.085,
        // At 0.10 m offset + 4.0 deg roll (0.042 m tangent) + 4.0 deg pitch/yaw,
        // worst simultaneous IDSS Rev F petal striker displacement is ~0.145 m -> allow 0.155 m,
        // while rejecting 0.17+ m miss or >= 15 deg roll (0.157+ m) cleanly!
        max_petal_striker_err_m: 0.155,
        max_capture_tilt_rad: 5.5 * DEG_TO_RAD,
        max_capture_lat_speed_m_s: 0.065,
        max_capture_rate_rad_s: 0.60 * DEG_TO_RAD,
        min_latch_closing_m_s: 0.025,
        max_latch_closing_m_s: 0.145,
        persistence_s: ESTIMATE_PERSISTENCE_S,
        loss_persistence_s: ESTIMATE_LOSS_PERSISTENCE_S,
        capture_timeout_s: 45.0,
        retraction_speed_m_s: 0.05,
    };

    /// Computes bulkhead anchor `B_i` in chaser body frame (`i = 0..6`, 3 units x Left/Right).
    pub fn base_anchors_body(&self) -> [Vec3; NUM_HEXAPOD_STRUTS] {
        let mut out = [[0.0; 3]; NUM_HEXAPOD_STRUTS];
        let x_b = self.ring_offset_x_m - self.scr_extension_m;
        for u in 0..NUM_PETALS {
            let alpha = (u as f64) * 120.0 * DEG_TO_RAD;
            let b_left = alpha - 12.0 * DEG_TO_RAD;
            let b_right = alpha + 12.0 * DEG_TO_RAD;
            out[2 * u] = [
                x_b,
                self.base_radius_m * libm::cos(b_left),
                self.base_radius_m * libm::sin(b_left),
            ];
            out[2 * u + 1] = [
                x_b,
                self.base_radius_m * libm::cos(b_right),
                self.base_radius_m * libm::sin(b_right),
            ];
        }
        out
    }

    /// Computes upper SCR anchor `P_i` in passive IDA-2 ring plane `x = 0` (`D` frame).
    pub fn ring_anchors_d(&self) -> [Vec3; NUM_HEXAPOD_STRUTS] {
        let mut out = [[0.0; 3]; NUM_HEXAPOD_STRUTS];
        for u in 0..NUM_PETALS {
            let alpha = (u as f64) * 120.0 * DEG_TO_RAD;
            let p_left = alpha - 48.0 * DEG_TO_RAD;
            let p_right = alpha + 48.0 * DEG_TO_RAD;
            out[2 * u] = [
                0.0,
                self.ring_radius_m * libm::cos(p_left),
                self.ring_radius_m * libm::sin(p_left),
            ];
            out[2 * u + 1] = [
                0.0,
                self.ring_radius_m * libm::cos(p_right),
                self.ring_radius_m * libm::sin(p_right),
            ];
        }
        out
    }

    /// Computes the 3 alignment petal / striker positions on the active ring in body frame
    /// (`120 deg` spacing on `R_ring = 0.600 m` at `x = ring_offset_x_m`).
    pub fn petal_points_body(&self) -> [Vec3; NUM_PETALS] {
        let mut out = [[0.0; 3]; NUM_PETALS];
        for (u, pt) in out.iter_mut().enumerate() {
            let psi = (u as f64) * 120.0 * DEG_TO_RAD;
            *pt = [
                self.ring_offset_x_m,
                self.ring_radius_m * libm::cos(psi),
                self.ring_radius_m * libm::sin(psi),
            ];
        }
        out
    }

    /// Computes the 3 passive IDA-2 mating sockets on `x = 0` in `D` frame.
    pub fn petal_sockets_d(&self) -> [Vec3; NUM_PETALS] {
        let mut out = [[0.0; 3]; NUM_PETALS];
        for (u, pt) in out.iter_mut().enumerate() {
            let psi = (u as f64) * 120.0 * DEG_TO_RAD;
            *pt = [
                0.0,
                self.ring_radius_m * libm::cos(psi),
                self.ring_radius_m * libm::sin(psi),
            ];
        }
        out
    }

    /// Nominal unloaded strut length `L_nom` (m) — identical for all 6 symmetric struts.
    pub fn nominal_strut_length_m(&self) -> f64 {
        let dphi = 36.0 * DEG_TO_RAD;
        let radial_sq = self.base_radius_m * self.base_radius_m
            + self.ring_radius_m * self.ring_radius_m
            - 2.0 * self.base_radius_m * self.ring_radius_m * libm::cos(dphi);
        libm::sqrt(self.scr_extension_m * self.scr_extension_m + radial_sq)
    }
}

/// Initial contact condition passed into the Phase 4 soft-capture simulator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactInit {
    /// Initial active-minus-passive ring displacement `[x, y, z]` in `D` (m).
    pub ring_pos_d: Vec3,
    /// Initial ring closing & lateral velocity `[vx, vy, vz]` in `D` (m/s).
    /// Positive `vx` is closing toward IDA-2.
    pub ring_vel_d: Vec3,
    /// Initial relative attitude `[roll, pitch, yaw]` (rad) of chaser body wrt `D`.
    pub rpy_rad: [f64; 3],
    /// Initial relative angular rate in chaser body frame (rad/s).
    pub omega_body_rad_s: Vec3,
}

/// Instantaneous 6-DOF resultant interface loads on the passive IDA-2 ring
/// (`IDSS Rev F Table 3.3.1.4-1`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InterfaceLoads {
    pub tension_n: f64,
    pub compression_n: f64,
    pub shear_n: f64,
    pub bending_nm: f64,
    pub torsion_nm: f64,
}

impl InterfaceLoads {
    pub const ZERO: Self = Self {
        tension_n: 0.0,
        compression_n: 0.0,
        shear_n: 0.0,
        bending_nm: 0.0,
        torsion_nm: 0.0,
    };

    /// Checks whether all non-compression limits and the static `3,500 N` compression limit pass.
    pub fn within_idss_static_limits(&self) -> bool {
        self.tension_n <= IDSS_MAX_TENSION_N
            && self.compression_n <= IDSS_MAX_STATIC_COMPRESSION_N
            && self.shear_n <= IDSS_MAX_SHEAR_N
            && self.bending_nm <= IDSS_MAX_BENDING_NM
            && self.torsion_nm <= IDSS_MAX_TORSION_NM
    }

    /// Checks Table 3.3.1.4-1 limits allowing dynamic compression up to `6,500 N`
    /// while `dyn_comp_exceed_s <= 0.10 s`.
    pub fn within_idss_table_limits(&self, dyn_comp_exceed_s: f64) -> bool {
        let comp_ok = if self.compression_n > IDSS_MAX_DYNAMIC_COMPRESSION_N {
            false
        } else if self.compression_n > IDSS_MAX_STATIC_COMPRESSION_N {
            dyn_comp_exceed_s <= IDSS_DYNAMIC_COMPRESSION_MAX_DURATION_S
        } else {
            true
        };
        comp_ok
            && self.tension_n <= IDSS_MAX_TENSION_N
            && self.shear_n <= IDSS_MAX_SHEAR_N
            && self.bending_nm <= IDSS_MAX_BENDING_NM
            && self.torsion_nm <= IDSS_MAX_TORSION_NM
    }
}

/// Full 6-DOF rigid-body + hexapod soft-capture state at tick `tick`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftCaptureState {
    pub tick: u64,
    /// Accumulated simulation time (s), integrated as `+= dt` across steps.
    pub time_s: f64,
    /// Chaser CoM position in `D` (m). Nominal initial touch at `[-ring_offset_x_m, 0, 0]`;
    /// hard-mated flange at `[-(ring_offset_x_m - scr_extension_m), 0, 0]`.
    pub pos_com_d: Vec3,
    /// Chaser CoM velocity in `D` (m/s).
    pub vel_com_d: Vec3,
    /// Chaser body-to-`D` unit quaternion.
    pub q_body_to_d: Quat,
    /// Chaser angular velocity in body frame (rad/s).
    pub omega_body: Vec3,
    /// Cumulative eddy-current energy dissipated (J) — exact RK4 quadrature for energy balance V&V.
    pub energy_dissipated_j: f64,
    /// Current state machine phase.
    pub phase: CapturePhase,
    /// Whether `IRSIS 2019` Free Drift (RCS/CMG inhibit) is active.
    pub free_drift_active: bool,
    /// Set true once an attempted capture fails so `PetalCamming` forces outward retreat.
    pub capture_aborted: bool,
    /// Per-petal latch engagement state (`3` petals).
    pub petal_latched: [bool; NUM_PETALS],
    /// Plunger microswitch states (`6` total, 2 per petal).
    pub microswitches: [bool; NUM_MICROSWITCHES],
    /// Continuous elapsed time (s) all 6 microswitches have remained pressed (capture persistence).
    pub persistence_s: f64,
    /// Continuous elapsed time (s) any microswitch has remained unpressed (loss persistence, Matthews 2020).
    pub unpressed_s: f64,
    /// Latest rotary attenuator arm deflections `theta_i` (rad).
    /// Even indices (`0, 2, 4`) are Left arms (`< 0` on compression); odd (`1, 3, 5`) are Right (`> 0`).
    pub arm_angles_rad: [f64; NUM_HEXAPOD_STRUTS],
    /// Latest rotary attenuator arm angular rates `theta_dot_i` (rad/s).
    pub arm_rates_rad_s: [f64; NUM_HEXAPOD_STRUTS],
    /// Instantaneous binary travel limit-switch state (`0/1` per arm).
    pub limit_switches: [bool; NUM_HEXAPOD_STRUTS],
    /// Cumulative rising-edge travel limit-switch pulse count per arm.
    pub limit_switch_pulses: [u32; NUM_HEXAPOD_STRUTS],
    /// Current SCR retraction extension (m): starts at `scr_extension_m`, retracts to `0.0`.
    pub scr_extension_m: f64,
    /// Number of engaged hard-capture hooks (`0` until `HardCaptured`, then `12`).
    pub hard_hooks_engaged: u8,
    /// Total hard-capture hook preload force (N).
    pub hard_hook_preload_n: f64,
    /// Pressure seal closure load (N) achieved upon `HardCaptured`.
    pub seal_closure_load_n: f64,
    /// Continuous time spent above `3,500 N` static compression (for Table 3.3.1.4-1 `<= 0.10 s` rule).
    pub dyn_comp_exceed_s: f64,
    /// Instantaneous interface loads on passive IDA-2 ring.
    pub loads: InterfaceLoads,
    /// Peak interface loads observed over the entire capture sequence.
    pub peak_loads: InterfaceLoads,
    /// Whether all resultant interface loads satisfied `IDSS Rev F Table 3.3.1.4-1`.
    pub idss_loads_ok: bool,
    /// Time elapsed since first physical contact (s).
    pub contact_elapsed_s: f64,
}

#[derive(Clone, Copy)]
struct Kinematics6 {
    pos: Vec3,
    vel: Vec3,
    q: Quat,
    omega: Vec3,
    e_diss: f64,
}

#[derive(Clone, Copy)]
struct Deriv6 {
    dpos: Vec3,
    dvel: Vec3,
    dq: Quat,
    domega: Vec3,
    de_diss: f64,
}

#[derive(Clone, Copy)]
struct HexapodEval {
    force_on_chaser_d: Vec3,
    torque_on_chaser_b: Vec3,
    potential_energy_j: f64,
    dissipation_power_w: f64,
    arm_angles: [f64; NUM_HEXAPOD_STRUTS],
    arm_rates: [f64; NUM_HEXAPOD_STRUTS],
    petal_forces_n: [f64; NUM_PETALS],
    loads: InterfaceLoads,
}

#[inline]
fn ln_cosh(x: f64) -> f64 {
    let ax = x.abs();
    ax + libm::log(0.5 * (1.0 + libm::exp(-2.0 * ax)))
}

#[inline]
fn quat_deriv(q: &Quat, omega_b: &Vec3) -> Quat {
    let p = [0.0, omega_b[0], omega_b[1], omega_b[2]];
    let qp = quat_mul(q, &p);
    [0.5 * qp[0], 0.5 * qp[1], 0.5 * qp[2], 0.5 * qp[3]]
}

/// Globally C1-smooth crank map `theta(L)` and its exact analytical derivative `dtheta/dL`:
/// - For `|s| <= CRANK_S_LIN (0.92)`: exact `theta = sign * asin(s)`
/// - For `|s| > CRANK_S_LIN`: exact tangent continuation matching value and slope at `±0.92`,
///   guaranteeing exact virtual-work energy conservation `d(T+V)/dt = -sum c_eddy * theta_dot^2`
///   at ALL displacements including extreme stroke & hard-stop crossings.
#[inline]
fn crank_angle_and_deriv(l_nom: f64, l_i: f64, r_arm: f64, sign: f64) -> (f64, f64) {
    let s = (l_nom - l_i) / r_arm;
    let abs_s = s.abs();
    if abs_s <= CRANK_S_LIN {
        let theta = sign * libm::asin(s);
        let denom = libm::sqrt(1.0 - s * s);
        let dtheta_dl = -sign / (r_arm * denom);
        (theta, dtheta_dl)
    } else {
        let slope = 1.0 / libm::sqrt(1.0 - CRANK_S_LIN * CRANK_S_LIN);
        let base_ang = libm::asin(CRANK_S_LIN);
        let mag = base_ang + (abs_s - CRANK_S_LIN) * slope;
        let sgn_s = if s >= 0.0 { 1.0 } else { -1.0 };
        let theta = sign * sgn_s * mag;
        let dtheta_dl = -(sign * slope) / r_arm;
        (theta, dtheta_dl)
    }
}

/// Evaluates exact 6-strut Stewart-Gough hexapod forces, body torques, elastic
/// potential energy, eddy-current dissipation power, arm angles/rates, per-unit
/// loads, and IDSS Rev F Table 3.3.1.4-1 resultant interface loads on IDA-2.
fn evaluate_hexapod(
    k: &Kinematics6,
    params: &HexapodParams,
    base_b: &[Vec3; NUM_HEXAPOD_STRUTS],
    ring_d: &[Vec3; NUM_HEXAPOD_STRUTS],
    l_nom: f64,
) -> HexapodEval {
    let qn = quat_normalize(&k.q);
    let mut f_chaser_d = [0.0; 3];
    let mut tau_chaser_b = [0.0; 3];
    let mut f_ida_d = [0.0; 3];
    let mut m_ida_d = [0.0; 3];
    let mut v_total = 0.0_f64;
    let mut p_diss = 0.0_f64;
    let mut arm_angles = [0.0; NUM_HEXAPOD_STRUTS];
    let mut arm_rates = [0.0; NUM_HEXAPOD_STRUTS];
    let mut petal_forces_n = [0.0; NUM_PETALS];

    for i in 0..NUM_HEXAPOD_STRUTS {
        let sign = if i % 2 == 0 { -1.0 } else { 1.0 };

        let b_d = vec_add(&k.pos, &quat_rotate(&qn, &base_b[i]));
        let v_b_d = vec_add(&k.vel, &quat_rotate(&qn, &vec_cross(&k.omega, &base_b[i])));

        let d_vec = vec_sub(&ring_d[i], &b_d);
        let l_i = vec_norm(&d_vec);
        let u_i = if l_i > 1e-12 {
            vec_scale(&d_vec, 1.0 / l_i)
        } else {
            [1.0, 0.0, 0.0]
        };

        let l_dot = -vec_dot(&u_i, &v_b_d);
        let (theta, dtheta_dl) = crank_angle_and_deriv(l_nom, l_i, params.crank_arm_radius_m, sign);
        let theta_dot = dtheta_dl * l_dot;

        arm_angles[i] = theta;
        arm_rates[i] = theta_dot;

        let mut v_i = 0.5 * params.k_theta_nm_rad * theta * theta;
        let mut dvi_dtheta = params.k_theta_nm_rad * theta;
        if params.tau_preload_nm > 0.0 {
            let scaled = theta / params.preload_smooth_rad;
            v_i += params.tau_preload_nm * params.preload_smooth_rad * ln_cosh(scaled);
            dvi_dtheta += params.tau_preload_nm * libm::tanh(scaled);
        }
        let abs_t = theta.abs();
        if abs_t > params.theta_stop_rad {
            let exc = abs_t - params.theta_stop_rad;
            v_i += 0.5 * params.k_stop_nm_rad * exc * exc;
            let sgn_t = if theta >= 0.0 { 1.0 } else { -1.0 };
            dvi_dtheta += params.k_stop_nm_rad * exc * sgn_t;
        }
        v_total += v_i;

        let tau_arm = -dvi_dtheta - params.c_eddy_nms_rad * theta_dot;
        p_diss += params.c_eddy_nms_rad * theta_dot * theta_dot;

        let f_mag = -tau_arm * dtheta_dl;
        let f_on_b_d = vec_scale(&u_i, f_mag);
        let f_on_b_b = quat_rotate_inv(&qn, &f_on_b_d);

        f_chaser_d = vec_add(&f_chaser_d, &f_on_b_d);
        tau_chaser_b = vec_add(&tau_chaser_b, &vec_cross(&base_b[i], &f_on_b_b));

        let f_on_ida = vec_scale(&f_on_b_d, -1.0);
        f_ida_d = vec_add(&f_ida_d, &f_on_ida);
        m_ida_d = vec_add(&m_ida_d, &vec_cross(&ring_d[i], &f_on_ida));
        petal_forces_n[i / 2] += vec_norm(&f_on_ida);
    }

    let loads = InterfaceLoads {
        compression_n: f64_max(f_ida_d[0], 0.0),
        tension_n: f64_max(-f_ida_d[0], 0.0),
        shear_n: libm::hypot(f_ida_d[1], f_ida_d[2]),
        bending_nm: libm::hypot(m_ida_d[1], m_ida_d[2]),
        torsion_nm: m_ida_d[0].abs(),
    };

    HexapodEval {
        force_on_chaser_d: f_chaser_d,
        torque_on_chaser_b: tau_chaser_b,
        potential_energy_j: v_total,
        dissipation_power_w: p_diss,
        arm_angles,
        arm_rates,
        petal_forces_n,
        loads,
    }
}

/// Evaluates unilateral 3-petal point-contact forces and reaction moments on the
/// passive IDA-2 ring during unlatched/off-nominal petal contact (`PetalCamming`).
///
/// Only active petals with `a_u[0] > 0` AND radial ring overlap (`r_yz <= 2 * R_ring`)
/// generate contact forces, producing realistic off-center bending & torsion loads
/// and zero phantom wall forces if the rings do not physically overlap.
fn evaluate_petal_bounce_contact(
    k: &Kinematics6,
    params: &HexapodParams,
    petals_b: &[Vec3; NUM_PETALS],
) -> (Vec3, Vec3, InterfaceLoads, bool) {
    let qn = quat_normalize(&k.q);
    let mut f_chaser_d = [0.0; 3];
    let mut tau_chaser_b = [0.0; 3];
    let mut f_ida_d = [0.0; 3];
    let mut m_ida_d = [0.0; 3];
    let mut any_contact = false;

    // Ring overlap check: centers must be within 2 * R_ring + petal width margin
    let ring_b = [params.ring_offset_x_m, 0.0, 0.0];
    let ring_center_d = vec_add(&k.pos, &quat_rotate(&qn, &ring_b));
    let center_lat = libm::hypot(ring_center_d[1], ring_center_d[2]);
    if center_lat > 2.0 * params.ring_radius_m + 0.15 {
        return ([0.0; 3], [0.0; 3], InterfaceLoads::ZERO, false);
    }

    let k_c = 45_000.0;
    let c_c = 900.0;
    let mu_f = 0.12;

    for pb in petals_b {
        let a_d = vec_add(&k.pos, &quat_rotate(&qn, pb));
        let v_a_d = vec_add(&k.vel, &quat_rotate(&qn, &vec_cross(&k.omega, pb)));
        let r_yz = libm::hypot(a_d[1], a_d[2]);
        // Only contact when petal crosses passive ring plane x > 0 within physical passive ring annulus
        if a_d[0] > 0.0 && r_yz <= 2.0 * params.ring_radius_m + 0.10 {
            any_contact = true;
            let f_normal = f64_max(k_c * a_d[0] + c_c * v_a_d[0], 0.0);
            let v_lat = libm::hypot(v_a_d[1], v_a_d[2]);
            let (fy, fz) = if v_lat > 1e-9 {
                let f_fric = mu_f * f_normal;
                (-f_fric * (v_a_d[1] / v_lat), -f_fric * (v_a_d[2] / v_lat))
            } else {
                (0.0, 0.0)
            };
            let f_pt_chaser_d = [-f_normal, fy, fz];
            let f_pt_chaser_b = quat_rotate_inv(&qn, &f_pt_chaser_d);
            f_chaser_d = vec_add(&f_chaser_d, &f_pt_chaser_d);
            tau_chaser_b = vec_add(&tau_chaser_b, &vec_cross(pb, &f_pt_chaser_b));

            // Equal & opposite point reaction at contact point [0, a_d[1], a_d[2]] on IDA-2 ring:
            let f_pt_ida = vec_scale(&f_pt_chaser_d, -1.0);
            let r_contact_ida = [0.0, a_d[1], a_d[2]];
            f_ida_d = vec_add(&f_ida_d, &f_pt_ida);
            m_ida_d = vec_add(&m_ida_d, &vec_cross(&r_contact_ida, &f_pt_ida));
        }
    }

    let loads = InterfaceLoads {
        compression_n: f64_max(f_ida_d[0], 0.0),
        tension_n: f64_max(-f_ida_d[0], 0.0),
        shear_n: libm::hypot(f_ida_d[1], f_ida_d[2]),
        bending_nm: libm::hypot(m_ida_d[1], m_ida_d[2]),
        torsion_nm: m_ida_d[0].abs(),
    };
    (f_chaser_d, tau_chaser_b, loads, any_contact)
}

fn deriv_latched(
    k: &Kinematics6,
    params: &HexapodParams,
    inv_i: &Mat3,
    base_b: &[Vec3; NUM_HEXAPOD_STRUTS],
    ring_d: &[Vec3; NUM_HEXAPOD_STRUTS],
    l_nom: f64,
) -> Deriv6 {
    let ev = evaluate_hexapod(k, params, base_b, ring_d, l_nom);
    let dvel = vec_scale(&ev.force_on_chaser_d, 1.0 / params.reduced_mass_kg);
    let i_w = mat_vec(&params.inertia_body_kg_m2, &k.omega);
    let rhs = vec_sub(&ev.torque_on_chaser_b, &vec_cross(&k.omega, &i_w));
    let domega = mat_vec(inv_i, &rhs);
    Deriv6 {
        dpos: k.vel,
        dvel,
        dq: quat_deriv(&k.q, &k.omega),
        domega,
        de_diss: ev.dissipation_power_w,
    }
}

fn deriv_bounce(
    k: &Kinematics6,
    params: &HexapodParams,
    inv_i: &Mat3,
    petals_b: &[Vec3; NUM_PETALS],
) -> Deriv6 {
    let (f_d, tau_b, _, _) = evaluate_petal_bounce_contact(k, params, petals_b);
    let dvel = vec_scale(&f_d, 1.0 / params.reduced_mass_kg);
    let i_w = mat_vec(&params.inertia_body_kg_m2, &k.omega);
    let rhs = vec_sub(&tau_b, &vec_cross(&k.omega, &i_w));
    let domega = mat_vec(inv_i, &rhs);
    Deriv6 {
        dpos: k.vel,
        dvel,
        dq: quat_deriv(&k.q, &k.omega),
        domega,
        de_diss: 0.0,
    }
}

/// Classical 4th-order RK4 stage advance on `(pos, vel, q, omega, e_diss)`.
fn advance_stage(base: &Kinematics6, d: &Deriv6, h: f64) -> Kinematics6 {
    Kinematics6 {
        pos: vec_add(&base.pos, &vec_scale(&d.dpos, h)),
        vel: vec_add(&base.vel, &vec_scale(&d.dvel, h)),
        q: [
            base.q[0] + h * d.dq[0],
            base.q[1] + h * d.dq[1],
            base.q[2] + h * d.dq[2],
            base.q[3] + h * d.dq[3],
        ],
        omega: vec_add(&base.omega, &vec_scale(&d.domega, h)),
        e_diss: base.e_diss + d.de_diss * h,
    }
}

/// Exact 4th-order RK4 combination on all 6-DOF states (including exact coupled
/// quaternion stages followed by unit-norm projection, true `O(h^5)` local error).
fn rk4_combine(
    base: &Kinematics6,
    k1: &Deriv6,
    k2: &Deriv6,
    k3: &Deriv6,
    k4: &Deriv6,
    dt: f64,
) -> Kinematics6 {
    let c = dt / 6.0;
    let pos = [
        base.pos[0] + c * (k1.dpos[0] + 2.0 * k2.dpos[0] + 2.0 * k3.dpos[0] + k4.dpos[0]),
        base.pos[1] + c * (k1.dpos[1] + 2.0 * k2.dpos[1] + 2.0 * k3.dpos[1] + k4.dpos[1]),
        base.pos[2] + c * (k1.dpos[2] + 2.0 * k2.dpos[2] + 2.0 * k3.dpos[2] + k4.dpos[2]),
    ];
    let vel = [
        base.vel[0] + c * (k1.dvel[0] + 2.0 * k2.dvel[0] + 2.0 * k3.dvel[0] + k4.dvel[0]),
        base.vel[1] + c * (k1.dvel[1] + 2.0 * k2.dvel[1] + 2.0 * k3.dvel[1] + k4.dvel[1]),
        base.vel[2] + c * (k1.dvel[2] + 2.0 * k2.dvel[2] + 2.0 * k3.dvel[2] + k4.dvel[2]),
    ];
    let q_raw = [
        base.q[0] + c * (k1.dq[0] + 2.0 * k2.dq[0] + 2.0 * k3.dq[0] + k4.dq[0]),
        base.q[1] + c * (k1.dq[1] + 2.0 * k2.dq[1] + 2.0 * k3.dq[1] + k4.dq[1]),
        base.q[2] + c * (k1.dq[2] + 2.0 * k2.dq[2] + 2.0 * k3.dq[2] + k4.dq[2]),
        base.q[3] + c * (k1.dq[3] + 2.0 * k2.dq[3] + 2.0 * k3.dq[3] + k4.dq[3]),
    ];
    let omega = [
        base.omega[0] + c * (k1.domega[0] + 2.0 * k2.domega[0] + 2.0 * k3.domega[0] + k4.domega[0]),
        base.omega[1] + c * (k1.domega[1] + 2.0 * k2.domega[1] + 2.0 * k3.domega[1] + k4.domega[1]),
        base.omega[2] + c * (k1.domega[2] + 2.0 * k2.domega[2] + 2.0 * k3.domega[2] + k4.domega[2]),
    ];
    let e_diss = base.e_diss + c * (k1.de_diss + 2.0 * k2.de_diss + 2.0 * k3.de_diss + k4.de_diss);
    Kinematics6 {
        pos,
        vel,
        q: quat_normalize(&q_raw),
        omega,
        e_diss,
    }
}

/// Normalized linear interpolation of `q` toward identity `[1, 0, 0, 0]` by fraction `alpha in [0, 1]`.
fn quat_nlerp_to_identity(q: &Quat, alpha: f64) -> Quat {
    let qn = quat_normalize(q);
    let q_pos = if qn[0] < 0.0 {
        [-qn[0], -qn[1], -qn[2], -qn[3]]
    } else {
        qn
    };
    let a = alpha.clamp(0.0, 1.0);
    let b = 1.0 - a;
    quat_normalize(&[b * q_pos[0] + a, b * q_pos[1], b * q_pos[2], b * q_pos[3]])
}

impl SoftCaptureState {
    /// Initializes a soft-capture simulation from contact-plane kinematics [`ContactInit`].
    pub fn from_contact_init(init: &ContactInit, params: &HexapodParams) -> Self {
        let [roll, pitch, yaw] = init.rpy_rad;
        let qz = spacebench_env::math::quat_from_axis_angle(&[0.0, 0.0, 1.0], yaw);
        let qy = spacebench_env::math::quat_from_axis_angle(&[0.0, 1.0, 0.0], pitch);
        let qx = spacebench_env::math::quat_from_axis_angle(&[1.0, 0.0, 0.0], roll);
        let q_body_to_d = quat_normalize(&quat_mul(&quat_mul(&qz, &qy), &qx));

        let ring_b = [params.ring_offset_x_m, 0.0, 0.0];
        let ring_offset_d = quat_rotate(&q_body_to_d, &ring_b);
        let pos_com_d = vec_sub(&init.ring_pos_d, &ring_offset_d);
        let v_rot_d = quat_rotate(&q_body_to_d, &vec_cross(&init.omega_body_rad_s, &ring_b));
        let vel_com_d = vec_sub(&init.ring_vel_d, &v_rot_d);

        let mut st = Self {
            tick: 0,
            time_s: 0.0,
            pos_com_d,
            vel_com_d,
            q_body_to_d,
            omega_body: init.omega_body_rad_s,
            energy_dissipated_j: 0.0,
            phase: CapturePhase::Approaching,
            free_drift_active: false,
            capture_aborted: false,
            petal_latched: [false; NUM_PETALS],
            microswitches: [false; NUM_MICROSWITCHES],
            persistence_s: 0.0,
            unpressed_s: 0.0,
            arm_angles_rad: [0.0; NUM_HEXAPOD_STRUTS],
            arm_rates_rad_s: [0.0; NUM_HEXAPOD_STRUTS],
            limit_switches: [false; NUM_HEXAPOD_STRUTS],
            limit_switch_pulses: [0; NUM_HEXAPOD_STRUTS],
            scr_extension_m: params.scr_extension_m,
            hard_hooks_engaged: 0,
            hard_hook_preload_n: 0.0,
            seal_closure_load_n: 0.0,
            dyn_comp_exceed_s: 0.0,
            loads: InterfaceLoads::ZERO,
            peak_loads: InterfaceLoads::ZERO,
            idss_loads_ok: true,
            contact_elapsed_s: 0.0,
        };
        st.evaluate_contact_entry(params);
        st
    }

    /// Computes instantaneous active ring center position and velocity in `D`.
    pub fn ring_kinematics_d(&self, params: &HexapodParams) -> (Vec3, Vec3) {
        let ring_b = [params.ring_offset_x_m, 0.0, 0.0];
        let pos = vec_add(&self.pos_com_d, &quat_rotate(&self.q_body_to_d, &ring_b));
        let vel = vec_add(
            &self.vel_com_d,
            &quat_rotate(&self.q_body_to_d, &vec_cross(&self.omega_body, &ring_b)),
        );
        (pos, vel)
    }

    /// Computes instantaneous forward bulkhead mating plane position `[x, y, z]` in `D`.
    pub fn bulkhead_center_d(&self, params: &HexapodParams) -> Vec3 {
        let bh_b = [params.ring_offset_x_m - params.scr_extension_m, 0.0, 0.0];
        vec_add(&self.pos_com_d, &quat_rotate(&self.q_body_to_d, &bh_b))
    }

    /// Computes total mechanical energy `T_kin + V_hexapod` (J) for latched states.
    pub fn total_mechanical_energy_j(&self, params: &HexapodParams) -> f64 {
        let t_trans = 0.5 * params.reduced_mass_kg * vec_dot(&self.vel_com_d, &self.vel_com_d);
        let i_w = mat_vec(&params.inertia_body_kg_m2, &self.omega_body);
        let t_rot = 0.5 * vec_dot(&self.omega_body, &i_w);
        let v_hex = if matches!(
            self.phase,
            CapturePhase::Attenuating | CapturePhase::SoftCaptured
        ) {
            let base_b = params.base_anchors_body();
            let ring_d = params.ring_anchors_d();
            let l_nom = params.nominal_strut_length_m();
            let k = Kinematics6 {
                pos: self.pos_com_d,
                vel: self.vel_com_d,
                q: self.q_body_to_d,
                omega: self.omega_body,
                e_diss: self.energy_dissipated_j,
            };
            evaluate_hexapod(&k, params, &base_b, &ring_d, l_nom).potential_energy_j
        } else {
            0.0
        };
        t_trans + t_rot + v_hex
    }

    /// Evaluates per-petal geometric contact, striker alignment (including roll!),
    /// lateral & angular rates, and passive striker-plate latch pawl engagement.
    fn evaluate_contact_entry(&mut self, params: &HexapodParams) {
        let (ring_pos, ring_vel) = self.ring_kinematics_d(params);
        let petals_b = params.petal_points_body();
        let sockets_d = params.petal_sockets_d();

        let mut max_petal_x = ring_pos[0];
        let mut all_petals_aligned = true;
        for u in 0..NUM_PETALS {
            let a_u = vec_add(&self.pos_com_d, &quat_rotate(&self.q_body_to_d, &petals_b[u]));
            if a_u[0] > max_petal_x {
                max_petal_x = a_u[0];
            }
            let dy = a_u[1] - sockets_d[u][1];
            let dz = a_u[2] - sockets_d[u][2];
            let striker_err = libm::hypot(dy, dz);
            // Per-petal striker alignment check (automatically rejects large roll & lateral misses!)
            if striker_err > params.max_petal_striker_err_m {
                all_petals_aligned = false;
            }
        }

        // Physical overlap check: no contact if active ring plane has not reached passive plane
        if max_petal_x < 0.0 {
            return;
        }
        // Physical radial ring overlap check: if rings miss completely, stay Approaching
        let center_lat = libm::hypot(ring_pos[1], ring_pos[2]);
        if center_lat > 2.0 * params.ring_radius_m + 0.15 {
            return;
        }

        // Activate IRSIS 2019 Free Drift immediately upon first resolved physical contact:
        self.free_drift_active = true;

        let closing = ring_vel[0];
        let lat_speed = libm::hypot(ring_vel[1], ring_vel[2]);
        let rate_mag = vec_norm(&self.omega_body);
        let x_axis_d = quat_rotate(&self.q_body_to_d, &[1.0, 0.0, 0.0]);
        let tilt_rad = libm::acos(x_axis_d[0].clamp(-1.0, 1.0));

        let capture_ok = all_petals_aligned
            && tilt_rad <= params.max_capture_tilt_rad
            && lat_speed <= params.max_capture_lat_speed_m_s
            && rate_mag <= params.max_capture_rate_rad_s
            && closing >= params.min_latch_closing_m_s
            && closing <= params.max_latch_closing_m_s;

        if capture_ok {
            self.phase = CapturePhase::Attenuating;
            self.petal_latched = [true; NUM_PETALS];
            self.microswitches = [true; NUM_MICROSWITCHES];
            let base_b = params.base_anchors_body();
            let ring_d = params.ring_anchors_d();
            let l_nom = params.nominal_strut_length_m();
            let k = Kinematics6 {
                pos: self.pos_com_d,
                vel: self.vel_com_d,
                q: self.q_body_to_d,
                omega: self.omega_body,
                e_diss: self.energy_dissipated_j,
            };
            let ev = evaluate_hexapod(&k, params, &base_b, &ring_d, l_nom);
            self.arm_angles_rad = ev.arm_angles;
            self.arm_rates_rad_s = ev.arm_rates;
            // Record entry loads immediately in peak & compliance tracking:
            self.record_loads(ev.loads, 0.0);
        } else {
            self.phase = CapturePhase::PetalCamming;
            self.capture_aborted = true;
            self.petal_latched = [false; NUM_PETALS];
            self.microswitches = [false; NUM_MICROSWITCHES];
        }
    }

    fn record_loads(&mut self, loads: InterfaceLoads, dt: f64) {
        self.loads = loads;
        self.peak_loads.tension_n = f64_max(self.peak_loads.tension_n, loads.tension_n);
        self.peak_loads.compression_n = f64_max(self.peak_loads.compression_n, loads.compression_n);
        self.peak_loads.shear_n = f64_max(self.peak_loads.shear_n, loads.shear_n);
        self.peak_loads.bending_nm = f64_max(self.peak_loads.bending_nm, loads.bending_nm);
        self.peak_loads.torsion_nm = f64_max(self.peak_loads.torsion_nm, loads.torsion_nm);

        if loads.compression_n > IDSS_MAX_STATIC_COMPRESSION_N {
            self.dyn_comp_exceed_s += dt;
        } else {
            self.dyn_comp_exceed_s = 0.0;
        }
        if !loads.within_idss_table_limits(self.dyn_comp_exceed_s) {
            self.idss_loads_ok = false;
        }
    }

    /// Advances the Phase 4 soft-capture & hard-capture state machine by `dt` seconds
    /// using exact 4th-order RK4 on all 6-DOF states.
    pub fn step(&mut self, params: &HexapodParams, dt: f64) {
        let inv_i = mat3_inverse(&params.inertia_body_kg_m2);
        let base_b = params.base_anchors_body();
        let ring_d = params.ring_anchors_d();
        let petals_b = params.petal_points_body();
        let l_nom = params.nominal_strut_length_m();

        let base_k = Kinematics6 {
            pos: self.pos_com_d,
            vel: self.vel_com_d,
            q: self.q_body_to_d,
            omega: self.omega_body,
            e_diss: self.energy_dissipated_j,
        };

        match self.phase {
            CapturePhase::Approaching => {
                let k1 = Deriv6 {
                    dpos: base_k.vel,
                    dvel: [0.0; 3],
                    dq: quat_deriv(&base_k.q, &base_k.omega),
                    domega: [0.0; 3],
                    de_diss: 0.0,
                };
                let next = advance_stage(&base_k, &k1, dt);
                self.pos_com_d = next.pos;
                self.vel_com_d = next.vel;
                self.q_body_to_d = quat_normalize(&next.q);
                self.omega_body = next.omega;
                self.evaluate_contact_entry(params);
            }
            CapturePhase::PetalCamming => {
                // Unilateral 3-petal contact & repulsion until confirmed outward separation
                // (never allows a failed capture to coast forward into the station):
                self.contact_elapsed_s += dt;
                let k1 = deriv_bounce(&base_k, params, &inv_i, &petals_b);
                let k2 = deriv_bounce(
                    &advance_stage(&base_k, &k1, 0.5 * dt),
                    params,
                    &inv_i,
                    &petals_b,
                );
                let k3 = deriv_bounce(
                    &advance_stage(&base_k, &k2, 0.5 * dt),
                    params,
                    &inv_i,
                    &petals_b,
                );
                let k4 = deriv_bounce(
                    &advance_stage(&base_k, &k3, dt),
                    params,
                    &inv_i,
                    &petals_b,
                );
                let next = rk4_combine(&base_k, &k1, &k2, &k3, &k4, dt);
                let (_, _, loads, any_contact) =
                    evaluate_petal_bounce_contact(&next, params, &petals_b);
                self.pos_com_d = next.pos;
                self.vel_com_d = next.vel;
                self.q_body_to_d = next.q;
                self.omega_body = next.omega;
                self.record_loads(loads, dt);

                let (r_pos, r_vel) = self.ring_kinematics_d(params);
                // If stagnant zero-speed touch (`x == 0, vx == 0`) lingers > 1.0 s, apply small
                // explicit safe retreat velocity so failed capture confirms separation cleanly:
                if !any_contact && r_vel[0] >= 0.0 && self.contact_elapsed_s > 1.0 {
                    self.vel_com_d[0] = -0.02;
                }
                if !any_contact && r_pos[0] < -0.005 && r_vel[0] < 0.0 {
                    self.phase = CapturePhase::FailedBounceRetreat;
                }
            }
            CapturePhase::Attenuating => {
                self.contact_elapsed_s += dt;
                let k1 = deriv_latched(&base_k, params, &inv_i, &base_b, &ring_d, l_nom);
                let k2 = deriv_latched(
                    &advance_stage(&base_k, &k1, 0.5 * dt),
                    params,
                    &inv_i,
                    &base_b,
                    &ring_d,
                    l_nom,
                );
                let k3 = deriv_latched(
                    &advance_stage(&base_k, &k2, 0.5 * dt),
                    params,
                    &inv_i,
                    &base_b,
                    &ring_d,
                    l_nom,
                );
                let k4 = deriv_latched(
                    &advance_stage(&base_k, &k3, dt),
                    params,
                    &inv_i,
                    &base_b,
                    &ring_d,
                    l_nom,
                );
                let next = rk4_combine(&base_k, &k1, &k2, &k3, &k4, dt);
                let ev = evaluate_hexapod(&next, params, &base_b, &ring_d, l_nom);

                self.pos_com_d = next.pos;
                self.vel_com_d = next.vel;
                self.q_body_to_d = next.q;
                self.omega_body = next.omega;
                self.energy_dissipated_j = next.e_diss;
                self.arm_angles_rad = ev.arm_angles;
                self.arm_rates_rad_s = ev.arm_rates;
                self.record_loads(ev.loads, dt);

                // Update binary travel limit switches (rising-edge pulse counter per arm):
                for i in 0..NUM_HEXAPOD_STRUTS {
                    let triggered = self.arm_angles_rad[i].abs() >= params.limit_switch_threshold_rad;
                    if triggered && !self.limit_switches[i] {
                        self.limit_switch_pulses[i] += 1;
                    }
                    self.limit_switches[i] = triggered;
                }

                // Per-petal plunger microswitches (2 per petal): check per-unit shear/tension
                // bounce & local arm stroke so individual petals can bounce independently:
                let mut all_pressed = true;
                for u in 0..NUM_PETALS {
                    let unit_overload = ev.petal_forces_n[u] > 0.85 * IDSS_MAX_TENSION_N
                        || ev.arm_angles[2 * u].abs() > params.theta_stop_rad
                        || ev.arm_angles[2 * u + 1].abs() > params.theta_stop_rad;
                    let pressed = !unit_overload;
                    self.microswitches[2 * u] = pressed;
                    self.microswitches[2 * u + 1] = pressed;
                    if !pressed {
                        all_pressed = false;
                    }
                }

                // Capture persistence & loss-of-capture persistence (Matthews et al. 2020):
                if all_pressed {
                    self.persistence_s += dt;
                    self.unpressed_s = 0.0;
                } else {
                    self.persistence_s = 0.0;
                    self.unpressed_s += dt;
                }

                // Check soft-capture attenuation criteria:
                let mut max_arm_abs = 0.0_f64;
                for a in self.arm_angles_rad {
                    max_arm_abs = f64_max(max_arm_abs, a.abs());
                }
                let (_, ring_vel_d) = self.ring_kinematics_d(params);
                let ring_speed_m_s = vec_norm(&ring_vel_d);
                let rate_rad_s = vec_norm(&self.omega_body);
                let aligned_settled = ring_speed_m_s < 0.005
                    && rate_rad_s < (0.05 * DEG_TO_RAD)
                    && max_arm_abs < 0.015;
                let tilted_attenuated = self.contact_elapsed_s >= 10.0
                    && ring_speed_m_s < 0.020
                    && ring_vel_d[0].abs() < 0.010
                    && rate_rad_s < (0.50 * DEG_TO_RAD)
                    && max_arm_abs < 0.85 * params.theta_stop_rad;
                let settled = aligned_settled || tilted_attenuated;

                let lost_capture = self.unpressed_s >= params.loss_persistence_s;
                if !self.idss_loads_ok || lost_capture || self.contact_elapsed_s > params.capture_timeout_s {
                    // Release latches and resolve unilateral bounce repulsion rather than coasting into ISS:
                    self.capture_aborted = true;
                    self.petal_latched = [false; NUM_PETALS];
                    self.microswitches = [false; NUM_MICROSWITCHES];
                    self.phase = CapturePhase::PetalCamming;
                } else if self.persistence_s >= params.persistence_s && settled {
                    self.phase = CapturePhase::SoftCaptured;
                }
            }
            CapturePhase::SoftCaptured => {
                // Begin 3-actuator linear retraction bringing chaser bulkhead flush to IDA-2:
                self.phase = CapturePhase::Retracting;
                self.loads = InterfaceLoads::ZERO;
            }
            CapturePhase::Retracting => {
                // 3 dual-wound linear actuators physically retract the chaser rigid body
                // forward from x_bulkhead = -scr_extension_m to x_bulkhead = 0.0 while
                // aligning lateral offset and attitude onto the hard-capture mating flange:
                let prev_ext = self.scr_extension_m;
                let d_ext = if prev_ext > params.retraction_speed_m_s * dt {
                    params.retraction_speed_m_s * dt
                } else {
                    prev_ext
                };
                self.scr_extension_m = prev_ext - d_ext;

                // Target hard-mated chaser CoM position in D (bulkhead flush at x = 0):
                let target_com = [-(params.ring_offset_x_m - params.scr_extension_m), 0.0, 0.0];
                let frac = if prev_ext > 1e-12 {
                    (d_ext / prev_ext).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let new_pos = [
                    self.pos_com_d[0] + frac * (target_com[0] - self.pos_com_d[0]),
                    self.pos_com_d[1] + frac * (target_com[1] - self.pos_com_d[1]),
                    self.pos_com_d[2] + frac * (target_com[2] - self.pos_com_d[2]),
                ];
                self.vel_com_d = vec_scale(&vec_sub(&new_pos, &self.pos_com_d), 1.0 / dt);
                self.pos_com_d = new_pos;
                self.q_body_to_d = quat_nlerp_to_identity(&self.q_body_to_d, frac);
                self.omega_body = vec_scale(&self.omega_body, 1.0 - frac);

                // Linear actuator retraction load (~600 N pull) within IDSS limits:
                self.loads = InterfaceLoads {
                    tension_n: 600.0,
                    compression_n: 0.0,
                    shear_n: 0.0,
                    bending_nm: 0.0,
                    torsion_nm: 0.0,
                };

                // Hard-capture gate: require verified hard-mate flange tolerances,
                // 3/3 latched petals, and Table 3.3.1.4-1 load compliance:
                if self.scr_extension_m <= 1e-12 {
                    self.scr_extension_m = 0.0;
                    let bh = self.bulkhead_center_d(params);
                    let gap_m = bh[0].abs();
                    let lat_m = libm::hypot(bh[1], bh[2]);
                    let dq = quat_normalize(&quat_mul(&quat_conj(&[1.0, 0.0, 0.0, 0.0]), &self.q_body_to_d));
                    let tilt_rad = 2.0 * libm::atan2(vec_norm(&[dq[1], dq[2], dq[3]]), dq[0].abs());
                    let hard_mate_ok = gap_m <= 0.001
                        && lat_m <= 0.002
                        && tilt_rad <= 0.1 * DEG_TO_RAD
                        && self.idss_loads_ok
                        && self.petal_latched == [true; NUM_PETALS];

                    if hard_mate_ok {
                        self.phase = CapturePhase::HardCaptured;
                        self.hard_hooks_engaged = IDSS_NUM_HARD_HOOKS;
                        self.hard_hook_preload_n =
                            (IDSS_NUM_HARD_HOOKS as f64) * IDSS_HOOK_PRELOAD_NOM_N;
                        self.seal_closure_load_n = IDSS_SEAL_CLOSURE_LOAD_N;
                        self.vel_com_d = [0.0; 3];
                        self.omega_body = [0.0; 3];
                        self.arm_angles_rad = [0.0; NUM_HEXAPOD_STRUTS];
                        self.arm_rates_rad_s = [0.0; NUM_HEXAPOD_STRUTS];
                        self.loads = InterfaceLoads::ZERO;
                    } else {
                        self.capture_aborted = true;
                        self.phase = CapturePhase::PetalCamming;
                    }
                }
            }
            CapturePhase::HardCaptured => {}
            CapturePhase::FailedBounceRetreat => {
                // Coast gently away from IDA-2 (guaranteed v_x < 0)
                self.pos_com_d = vec_add(&self.pos_com_d, &vec_scale(&self.vel_com_d, dt));
            }
        }

        self.tick += 1;
        self.time_s += dt;
    }
}

fn hash_loads(hash: u64, l: &InterfaceLoads) -> u64 {
    let mut h = hash_f64(hash, l.tension_n);
    h = hash_f64(h, l.compression_n);
    h = hash_f64(h, l.shear_n);
    h = hash_f64(h, l.bending_nm);
    hash_f64(h, l.torsion_nm)
}

/// Feeds EVERY canonicalized field of [`SoftCaptureState`] into an FNV-1a hash
/// for 100% whole-state bit-exact Native <-> `wasm32-unknown-unknown` verification.
pub fn hash_soft_capture_state(hash: u64, s: &SoftCaptureState) -> u64 {
    let mut h = hash_u64(hash, s.tick);
    h = hash_f64(h, s.time_s);
    h = hash_vec3(h, &s.pos_com_d);
    h = hash_vec3(h, &s.vel_com_d);
    h = hash_quat(h, &s.q_body_to_d);
    h = hash_vec3(h, &s.omega_body);
    h = hash_f64(h, s.energy_dissipated_j);
    h = hash_byte(h, s.phase as u8);
    h = hash_byte(h, u8::from(s.free_drift_active));
    h = hash_byte(h, u8::from(s.capture_aborted));
    for &p in &s.petal_latched {
        h = hash_byte(h, u8::from(p));
    }
    for &m in &s.microswitches {
        h = hash_byte(h, u8::from(m));
    }
    h = hash_f64(h, s.persistence_s);
    h = hash_f64(h, s.unpressed_s);
    for i in 0..NUM_HEXAPOD_STRUTS {
        h = hash_f64(h, s.arm_angles_rad[i]);
        h = hash_f64(h, s.arm_rates_rad_s[i]);
        h = hash_byte(h, u8::from(s.limit_switches[i]));
        h = hash_u64(h, u64::from(s.limit_switch_pulses[i]));
    }
    h = hash_f64(h, s.scr_extension_m);
    h = hash_byte(h, s.hard_hooks_engaged);
    h = hash_f64(h, s.hard_hook_preload_n);
    h = hash_f64(h, s.seal_closure_load_n);
    h = hash_f64(h, s.dyn_comp_exceed_s);
    h = hash_loads(h, &s.loads);
    h = hash_loads(h, &s.peak_loads);
    h = hash_byte(h, u8::from(s.idss_loads_ok));
    hash_f64(h, s.contact_elapsed_s)
}

/// Deterministic seeded Phase 4 soft-capture parity driver running `ticks` at
/// `DT = 0.005 s` and returning the per-tick chained whole-state FNV-1a hash.
pub fn scripted_soft_capture_run(seed: u64, ticks: u32) -> u64 {
    let mut s = seed ^ 0x534F_4654_4341_5034;
    let next_u = |st: &mut u64| -> f64 {
        *st = st.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *st;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 12) as f64 + 0.5) * (1.0 / 4_503_599_627_370_496.0) * 2.0 - 1.0
    };

    // Seed 999 tests an out-of-envelope bounce/rejection trajectory; other seeds test nominal capture!
    let init = if seed == 999 {
        ContactInit {
            ring_pos_d: [0.0, 0.16, -0.05],
            ring_vel_d: [0.09, 0.03, -0.02],
            rpy_rad: [0.02, 0.03, -0.02],
            omega_body_rad_s: [0.001, -0.002, 0.001],
        }
    } else {
        ContactInit {
            ring_pos_d: [0.0, 0.04 * next_u(&mut s), 0.04 * next_u(&mut s)],
            ring_vel_d: [
                0.08 + 0.015 * next_u(&mut s),
                0.015 * next_u(&mut s),
                0.015 * next_u(&mut s),
            ],
            rpy_rad: [
                0.02 * next_u(&mut s),
                0.02 * next_u(&mut s),
                0.02 * next_u(&mut s),
            ],
            omega_body_rad_s: [
                0.0015 * next_u(&mut s),
                0.0015 * next_u(&mut s),
                0.0015 * next_u(&mut s),
            ],
        }
    };

    let params = HexapodParams::DEMO1_NOMINAL;
    let mut sc = SoftCaptureState::from_contact_init(&init, &params);
    let mut hash = hash_soft_capture_state(FNV_OFFSET, &sc);
    for _ in 0..ticks {
        sc.step(&params, DT);
        hash = hash_soft_capture_state(hash, &sc);
    }
    hash
}
