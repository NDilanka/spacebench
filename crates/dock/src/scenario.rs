//! Deterministic scenario generation for Tiers 1 to 6, multi-domain SplitMix64
//! seeding, public mission brief, and Madonna et al. Table 11 vehicle/actuator
//! perturbations (`3 sigma`).

use crate::actuation::NUM_THRUSTERS;
use crate::fault::{FaultSchedule, FaultScheduleError};
use crate::geometry::DockGeometry;
use crate::orbit::TargetMotion;
use crate::sensor::DisplayPrecision;
use spacebench_core::{Mat3, State, Thruster};

/// Difficulty tier (`DESIGN.md` section 4.4).
///
/// Tier parameters stay provisional until the Build Step 3 pilot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// Aligned approach, no sensor noise (idealised).
    Tier1 = 1,
    /// Full six-axis offset, no sensor noise (idealised).
    Tier2 = 2,
    /// Six-axis offset, noisy lidar/attitude navigation, finite impulse budget.
    Tier3 = 3,
    /// Tier 3 plus fixed vehicle/actuator perturbations and one persistent stuck-on jet.
    Tier4 = 4,
    /// Noisy/perturbed with certified mid-approach failed-off jets (no stuck-on jet).
    Tier5 = 5,
    /// Noisy/perturbed with CW orbital dynamics and prescribed tumbling target.
    Tier6 = 6,
}

/// All six difficulty tiers in ascending order.
pub const ALL_TIERS: [Tier; 6] = [
    Tier::Tier1,
    Tier::Tier2,
    Tier::Tier3,
    Tier::Tier4,
    Tier::Tier5,
    Tier::Tier6,
];

/// Madonna et al. (2025) Table 11 thruster misalignment `3 sigma` (deg).
pub const MADONNA_THRUSTER_MISALIGNMENT_3SIGMA_DEG: f64 = 0.01;

/// Madonna et al. (2025) Table 11 thruster position error `3 sigma` (m).
pub const MADONNA_THRUSTER_POS_3SIGMA_M: f64 = 0.005;

/// Madonna et al. (2025) Table 11 mass and inertia uncertainty `3 sigma` fraction.
pub const MADONNA_MASS_INERTIA_3SIGMA_FRAC: f64 = 0.05;

/// RNG domain tag for initial kinematics and vehicle perturbations.
pub const DOMAIN_INITIAL: u64 = 0x5342_444f_434b_0001;

/// RNG domain tag for fault schedule generation.
pub const DOMAIN_FAULT: u64 = 0x5342_444f_434b_0002;

/// RNG domain tag for sensor noise stream initialization.
pub const DOMAIN_SENSOR: u64 = 0x5342_444f_434b_0003;

/// Settled hold-point requirement (`DESIGN.md` section 4.2: 250 m, 30 m, 10 m).
/// A fly-through does not earn credit; the ring must remain within axial and
/// lateral tolerance and below `max_speed_m_s` for `dwell_ticks` consecutive ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoldRule {
    /// Target ring axial range (m).
    pub range_m: f64,
    /// Allowable axial range half-band around `range_m` (m).
    pub range_tol_m: f64,
    /// Allowable lateral ring offset radius `sqrt(dy^2 + dz^2)` during dwell (m).
    pub max_lateral_offset_m: f64,
    /// Maximum relative ring speed `||u_ring_d||` during dwell (m/s).
    pub max_speed_m_s: f64,
    /// Required consecutive ticks inside the settled hold box.
    pub dwell_ticks: u32,
}

/// Validation error returned when constructing an episode from an explicit
/// [`Scenario`] that violates physical or contract invariants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenarioError {
    /// Non-finite or non-positive timing, precision, or budget field in `PublicBrief`.
    InvalidBrief,
    /// Non-finite, non-positive, or inconsistent [`DockGeometry`] field.
    InvalidGeometry,
    /// Non-finite, non-positive, or non-decreasing-violating [`HoldRule`].
    InvalidHoldRule,
    /// Realized vehicle mass/inertia/thrusters failed finiteness or SPD checks.
    InvalidVehicle,
    /// Initial state contained non-finite values or zero-norm attitude quaternion.
    InvalidInitialState,
    /// Target motion contained non-finite values or zero tumble axis with non-zero rate.
    InvalidTargetMotion,
    /// Fault schedule failed validation or realized 6-DOF controllability checks.
    InvalidFaultSchedule(FaultScheduleError),
}

/// Public, non-privileged mission brief provided identically to both the
/// classical pilot and future LLM pilots. Contains no scenario seed, no
/// realized perturbations, no fault schedule, and no exact tumble axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PublicBrief {
    /// Frozen contract schema version.
    pub contract_version: u32,
    /// Difficulty tier of the episode.
    pub tier: Tier,
    /// `true` for Tiers 1 and 2 (no sensor noise), explicitly labelled idealised.
    pub idealised: bool,
    /// Simulation timestep in seconds (`spacebench_core::DT`).
    pub dt_s: f64,
    /// Minimum non-zero thruster pulse width in ticks (`0.035 s` = 7 ticks).
    pub min_pulse_ticks: u32,
    /// Maximum allowed total ticks per turn (`max(on_ticks) + coast_ticks`).
    pub max_turn_ticks: u32,
    /// Maximum episode duration in ticks before timeout failure.
    pub max_episode_ticks: u64,
    /// Fixed sensor update cadence in ticks (`20` ticks = 10 Hz at `DT = 0.005 s`).
    pub sensor_period_ticks: u32,
    /// Nominal estimated vehicle mass (kg).
    pub nominal_mass_kg: f64,
    /// Nominal estimated vehicle inertia tensor (kg m^2).
    pub nominal_inertia_kg_m2: Mat3,
    /// Nominal placeholder 16-thruster layout.
    pub nominal_thrusters: [Thruster; NUM_THRUSTERS],
    /// Declared docking/corridor/keep-out geometry.
    pub geometry: DockGeometry,
    /// Settled hold-point rules for `[250 m, 30 m, 10 m]`.
    pub holds: [HoldRule; 3],
    /// Initial impulse budget in newton-seconds (N s) at constant estimated mass.
    pub initial_impulse_budget_n_s: f64,
    /// Whether linearized CW orbital dynamics are active.
    pub orbital_dynamics: bool,
    /// Public circular-orbit mean motion `n` (rad/s); `0.0` when orbital dynamics are off.
    pub orbit_mean_motion_rad_s: f64,
    /// Quantization quanta applied to [`crate::sensor::PilotDisplay`].
    pub display_precision: DisplayPrecision,
}

/// Realized (possibly perturbed) physical vehicle parameters held by the referee.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleParams {
    /// Realized vehicle mass (kg), strictly positive and finite.
    pub mass_kg: f64,
    /// Realized symmetric positive-definite inertia tensor (kg m^2).
    pub inertia_kg_m2: Mat3,
    /// Realized 16-thruster table with optional misalignment and position errors.
    pub thrusters: [Thruster; NUM_THRUSTERS],
}

/// Complete deterministic scenario specification owned by the referee.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scenario {
    /// Difficulty tier.
    pub tier: Tier,
    /// Scenario seed (referee only; never exposed in [`PublicBrief`]).
    pub seed: u64,
    /// Public brief shared with the pilot.
    pub brief: PublicBrief,
    /// Realized physical vehicle parameters.
    pub vehicle: VehicleParams,
    /// Initial true chaser state in inertial frame `I`, starting outside the 250 m hold.
    pub initial_state: State,
    /// Prescribed target motion (stationary in `H` on Tiers 1 to 5; tumbling in `H` on Tier 6).
    pub target_motion: TargetMotion,
    /// Scheduled actuator faults (Tier 4 persistent stuck-on; Tier 5 certified mid-approach failed-off).
    pub faults: FaultSchedule,
    /// Derived deterministic initial state for the sensor RNG domain.
    pub sensor_seed: u64,
}

/// Generates a complete deterministic scenario for `(tier, seed)` using
/// independent SplitMix64 domains for initial conditions, faults, and sensors.
///
/// Vehicle/actuator perturbations on Tiers 4 to 6 are sampled from Gaussian
/// distributions matching Madonna et al. Table 11 (`3 sigma` bounds) and
/// clamped to `[-3 sigma, +3 sigma]` so realized mass/inertia remain strictly
/// positive definite and realized thrusters pass [`crate::fault::validate_fault_schedule`].
pub fn generate_scenario(tier: Tier, seed: u64) -> Scenario {
    let _ = (tier, seed);
    todo!("order 2.3: implement generate_scenario")
}

/// Validates an explicit [`Scenario`] before episode construction.
///
/// Checks all physical, reset, and brief-consistency invariants:
/// - `scenario.brief.tier == scenario.tier` and `scenario.brief.contract_version == CONTRACT_VERSION`.
/// - Positive finite timing, precision quanta, and non-negative finite impulse budget.
/// - `scenario.initial_state.tick == 0`, all state fields finite, unit attitude norm.
/// - Agreement between `brief` and `target_motion`:
///   `brief.orbital_dynamics == target_motion.orbital_dynamics`,
///   `brief.orbit_mean_motion_rad_s == target_motion.mean_motion_rad_s`,
///   `mean_motion_rad_s == 0.0` when `!orbital_dynamics`, and `> 0.0` when `orbital_dynamics`.
/// - Finite valid [`DockGeometry`], [`HoldRule`]s, SPD [`VehicleParams`],
///   unit `tumble_axis_h` when `tumble_rate_rad_s != 0.0`, and
///   [`crate::fault::validate_fault_schedule`].
pub fn validate_scenario(scenario: &Scenario) -> Result<(), ScenarioError> {
    let _ = scenario;
    todo!("order 2.3: implement validate_scenario")
}

/// Pure-integer SplitMix64 step, bit-identical across native and WebAssembly.
pub fn splitmix64(state: &mut u64) -> u64 {
    let _ = state;
    todo!("order 2.3: implement splitmix64")
}

/// Standard normal `N(0, 1)` draw using Box-Muller via `libm` only.
pub fn standard_normal(rng: &mut u64) -> f64 {
    let _ = rng;
    todo!("order 2.3: implement standard_normal")
}
