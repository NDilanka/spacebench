//! Deterministic scenario generation for Tiers 1 to 6, multi-domain SplitMix64
//! seeding, public mission brief, and Madonna et al. Table 11 vehicle/actuator
//! perturbations (`3 sigma`).

use crate::CONTRACT_VERSION;
use crate::actuation::{MIN_PULSE_TICKS, NUM_THRUSTERS, PROVISIONAL_MAX_TURN_TICKS};
use crate::fault::{FaultSchedule, FaultScheduleError, generate_faults, validate_fault_schedule};
use crate::frames::{
    quat_from_axis_angle, quat_mul, quat_normalize, quat_rotate, quat_rotate_inv, vec_add,
    vec_cross, vec_norm, vec_sub,
};
use crate::geometry::{DEFAULT_GEOMETRY, DockGeometry, HOLD_RANGES_M};
use crate::orbit::{PROVISIONAL_ORBIT_MEAN_MOTION_RAD_S, TargetMotion, target_pose};
use crate::sensor::{DEFAULT_DISPLAY_PRECISION, DisplayPrecision, SENSOR_PERIOD_TICKS};
use spacebench_core::{
    DT, ESTIMATE_INERTIA_KG_M2, ESTIMATE_MASS_KG, Mat3, PLACEHOLDER_THRUSTERS, State, Thruster,
    Vec3,
};

const DEG_TO_RAD: f64 = core::f64::consts::PI / 180.0;

/// PROVISIONAL maximum episode duration in ticks (`1,800 s` at `DT = 0.005 s`).
pub const PROVISIONAL_MAX_EPISODE_TICKS: u64 = 360_000;

/// Default settled hold-point rules for `[250 m, 30 m, 10 m]`.
pub const DEFAULT_HOLD_RULES: [HoldRule; 3] = [
    HoldRule {
        range_m: HOLD_RANGES_M[0],
        range_tol_m: 2.0,
        max_lateral_offset_m: 3.0,
        max_speed_m_s: 0.10,
        dwell_ticks: 200,
    },
    HoldRule {
        range_m: HOLD_RANGES_M[1],
        range_tol_m: 1.0,
        max_lateral_offset_m: 1.0,
        max_speed_m_s: 0.08,
        dwell_ticks: 200,
    },
    HoldRule {
        range_m: HOLD_RANGES_M[2],
        range_tol_m: 0.5,
        max_lateral_offset_m: 0.4,
        max_speed_m_s: 0.06,
        dwell_ticks: 200,
    },
];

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

fn domain_seed(tier: Tier, seed: u64, domain: u64) -> u64 {
    let mut s = seed ^ domain ^ ((tier as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let _ = splitmix64(&mut s);
    s
}

fn uniform_01(rng: &mut u64) -> f64 {
    ((splitmix64(rng) >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

fn uniform_range(rng: &mut u64, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * uniform_01(rng)
}

fn clamped_gaussian(rng: &mut u64, sigma: f64) -> f64 {
    let z = standard_normal(rng).clamp(-3.0, 3.0);
    z * sigma
}

fn build_initial_state(
    rng: &mut u64,
    tier: Tier,
    geometry: &DockGeometry,
    target_motion: &TargetMotion,
) -> State {
    let tp0 = target_pose(target_motion, 0, 0.0, DT);
    let (range, dy, dz, vx_rel, vy_rel, vz_rel, roll_deg, pitch_deg, yaw_deg, wx_deg, wy_deg, wz_deg) =
        match tier {
            Tier::Tier1 => (
                uniform_range(rng, 260.0, 275.0),
                0.0,
                0.0,
                uniform_range(rng, 0.05, 0.15),
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            ),
            Tier::Tier2 | Tier::Tier3 => (
                uniform_range(rng, 260.0, 280.0),
                uniform_range(rng, -15.0, 15.0),
                uniform_range(rng, -15.0, 15.0),
                uniform_range(rng, -0.05, 0.20),
                uniform_range(rng, -0.10, 0.10),
                uniform_range(rng, -0.10, 0.10),
                uniform_range(rng, -12.0, 12.0),
                uniform_range(rng, -12.0, 12.0),
                uniform_range(rng, -12.0, 12.0),
                uniform_range(rng, -0.35, 0.35),
                uniform_range(rng, -0.35, 0.35),
                uniform_range(rng, -0.35, 0.35),
            ),
            Tier::Tier4 | Tier::Tier5 | Tier::Tier6 => (
                uniform_range(rng, 260.0, 278.0),
                uniform_range(rng, -12.0, 12.0),
                uniform_range(rng, -12.0, 12.0),
                uniform_range(rng, -0.05, 0.15),
                uniform_range(rng, -0.08, 0.08),
                uniform_range(rng, -0.08, 0.08),
                uniform_range(rng, -10.0, 10.0),
                uniform_range(rng, -10.0, 10.0),
                uniform_range(rng, -10.0, 10.0),
                uniform_range(rng, -0.30, 0.30),
                uniform_range(rng, -0.30, 0.30),
                uniform_range(rng, -0.30, 0.30),
            ),
        };

    let qx = quat_from_axis_angle(&[1.0, 0.0, 0.0], roll_deg * DEG_TO_RAD);
    let qy = quat_from_axis_angle(&[0.0, 1.0, 0.0], pitch_deg * DEG_TO_RAD);
    let qz = quat_from_axis_angle(&[0.0, 0.0, 1.0], yaw_deg * DEG_TO_RAD);
    let q_rel = quat_normalize(&quat_mul(&qz, &quat_mul(&qy, &qx)));
    let attitude = quat_normalize(&quat_mul(&tp0.attitude_d_to_i, &q_rel));

    let omega_rel_body = [wx_deg * DEG_TO_RAD, wy_deg * DEG_TO_RAD, wz_deg * DEG_TO_RAD];
    let omega_d_in_body = quat_rotate_inv(&q_rel, &tp0.omega_d_in_d);
    let angular_velocity = vec_add(&omega_rel_body, &omega_d_in_body);

    let d_ring_d = [-range, dy, dz];
    let u_ring_d = [vx_rel, vy_rel, vz_rel];

    // Invert moving-port kinematics at t = 0 to obtain exact inertial chaser CoM state.
    let p_p = vec_add(
        &tp0.position_i,
        &quat_rotate(&tp0.attitude_d_to_i, &geometry.target_ring_in_d_m),
    );
    let v_p = vec_add(
        &tp0.velocity_i,
        &quat_rotate(
            &tp0.attitude_d_to_i,
            &vec_cross(&tp0.omega_d_in_d, &geometry.target_ring_in_d_m),
        ),
    );
    let p_a = vec_add(&p_p, &quat_rotate(&tp0.attitude_d_to_i, &d_ring_d));
    let v_a = vec_add(
        &v_p,
        &quat_rotate(
            &tp0.attitude_d_to_i,
            &vec_add(&u_ring_d, &vec_cross(&tp0.omega_d_in_d, &d_ring_d)),
        ),
    );
    let position = vec_sub(&p_a, &quat_rotate(&attitude, &geometry.chaser_ring_body_m));
    let velocity = vec_sub(
        &v_a,
        &quat_rotate(
            &attitude,
            &vec_cross(&angular_velocity, &geometry.chaser_ring_body_m),
        ),
    );

    State {
        tick: 0,
        position,
        velocity,
        attitude,
        angular_velocity,
    }
}

fn perturb_vehicle(rng: &mut u64, apply: bool) -> VehicleParams {
    if !apply {
        return VehicleParams {
            mass_kg: ESTIMATE_MASS_KG,
            inertia_kg_m2: ESTIMATE_INERTIA_KG_M2,
            thrusters: PLACEHOLDER_THRUSTERS,
        };
    }
    let sigma_mass = MADONNA_MASS_INERTIA_3SIGMA_FRAC / 3.0;
    let sigma_pos = MADONNA_THRUSTER_POS_3SIGMA_M / 3.0;
    let sigma_ang = (MADONNA_THRUSTER_MISALIGNMENT_3SIGMA_DEG / 3.0) * DEG_TO_RAD;

    let mass_kg = ESTIMATE_MASS_KG * (1.0 + clamped_gaussian(rng, sigma_mass));
    let mut inertia_kg_m2 = ESTIMATE_INERTIA_KG_M2;
    for (i, row) in inertia_kg_m2.iter_mut().enumerate() {
        row[i] *= 1.0 + clamped_gaussian(rng, sigma_mass);
    }

    let mut thrusters = PLACEHOLDER_THRUSTERS;
    for t in &mut thrusters {
        for p in &mut t.position {
            *p += clamped_gaussian(rng, sigma_pos);
        }
        // Small-angle 3-axis misalignment rotation preserving unit direction.
        let ax = clamped_gaussian(rng, sigma_ang);
        let ay = clamped_gaussian(rng, sigma_ang);
        let az = clamped_gaussian(rng, sigma_ang);
        let qx = quat_from_axis_angle(&[1.0, 0.0, 0.0], ax);
        let qy = quat_from_axis_angle(&[0.0, 1.0, 0.0], ay);
        let qz = quat_from_axis_angle(&[0.0, 0.0, 1.0], az);
        let q_err = quat_normalize(&quat_mul(&qz, &quat_mul(&qy, &qx)));
        let dir = quat_rotate(&q_err, &t.direction);
        let dn = vec_norm(&dir);
        t.direction = [dir[0] / dn, dir[1] / dn, dir[2] / dn];
    }

    VehicleParams {
        mass_kg,
        inertia_kg_m2,
        thrusters,
    }
}

fn generate_target_motion(rng: &mut u64, tier: Tier) -> TargetMotion {
    if tier != Tier::Tier6 {
        return TargetMotion {
            orbital_dynamics: false,
            mean_motion_rad_s: 0.0,
            tumble_axis_h: [0.0, 0.0, 1.0],
            tumble_rate_rad_s: 0.0,
        };
    }
    // Draw a deterministic unit tumble axis in Hill frame H and a dockable tumble rate.
    let mut ax = [
        standard_normal(rng),
        standard_normal(rng),
        standard_normal(rng),
    ];
    let mut n = vec_norm(&ax);
    if n < 1e-6 || !n.is_finite() {
        ax = [0.0, 1.0, 0.0];
        n = 1.0;
    }
    let tumble_axis_h = [ax[0] / n, ax[1] / n, ax[2] / n];
    let tumble_rate_rad_s = uniform_range(rng, 0.0008, 0.0020);
    TargetMotion {
        orbital_dynamics: true,
        mean_motion_rad_s: PROVISIONAL_ORBIT_MEAN_MOTION_RAD_S,
        tumble_axis_h,
        tumble_rate_rad_s,
    }
}

/// Generates a complete deterministic scenario for `(tier, seed)` using
/// independent SplitMix64 domains for initial conditions, faults, and sensors.
///
/// Vehicle/actuator perturbations on Tiers 4 to 6 are sampled from Gaussian
/// distributions matching Madonna et al. Table 11 (`3 sigma` bounds) and
/// clamped to `[-3 sigma, +3 sigma]` so realized mass/inertia remain strictly
/// positive definite and realized thrusters pass [`crate::fault::validate_fault_schedule`].
pub fn generate_scenario(tier: Tier, seed: u64) -> Scenario {
    let mut rng_init = domain_seed(tier, seed, DOMAIN_INITIAL);
    let mut rng_fault = domain_seed(tier, seed, DOMAIN_FAULT);
    let sensor_seed = domain_seed(tier, seed, DOMAIN_SENSOR);

    let idealised = matches!(tier, Tier::Tier1 | Tier::Tier2);
    let perturbed = matches!(tier, Tier::Tier4 | Tier::Tier5 | Tier::Tier6);
    let initial_impulse_budget_n_s = match tier {
        Tier::Tier1 | Tier::Tier2 => 1_000_000.0,
        Tier::Tier3 => 200_000.0,
        // Tier 4 includes continuous ~800 N counterburn against a persistent stuck-on jet.
        Tier::Tier4 => 900_000.0,
        Tier::Tier5 => 250_000.0,
        Tier::Tier6 => 350_000.0,
    };

    let target_motion = generate_target_motion(&mut rng_init, tier);
    let vehicle = perturb_vehicle(&mut rng_init, perturbed);
    let geometry = DEFAULT_GEOMETRY;
    let initial_state = build_initial_state(&mut rng_init, tier, &geometry, &target_motion);
    let faults = generate_faults(tier, &mut rng_fault);

    let brief = PublicBrief {
        contract_version: CONTRACT_VERSION,
        tier,
        idealised,
        dt_s: DT,
        min_pulse_ticks: MIN_PULSE_TICKS,
        max_turn_ticks: PROVISIONAL_MAX_TURN_TICKS,
        max_episode_ticks: PROVISIONAL_MAX_EPISODE_TICKS,
        sensor_period_ticks: SENSOR_PERIOD_TICKS,
        nominal_mass_kg: ESTIMATE_MASS_KG,
        nominal_inertia_kg_m2: ESTIMATE_INERTIA_KG_M2,
        nominal_thrusters: PLACEHOLDER_THRUSTERS,
        geometry,
        holds: DEFAULT_HOLD_RULES,
        initial_impulse_budget_n_s,
        orbital_dynamics: target_motion.orbital_dynamics,
        orbit_mean_motion_rad_s: target_motion.mean_motion_rad_s,
        display_precision: DEFAULT_DISPLAY_PRECISION,
    };

    Scenario {
        tier,
        seed,
        brief,
        vehicle,
        initial_state,
        target_motion,
        faults,
        sensor_seed,
    }
}

fn is_vec3_finite(v: &Vec3) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[2].is_finite()
}

fn is_spd_mat3(m: &Mat3) -> bool {
    for row in m {
        if !is_vec3_finite(row) {
            return false;
        }
    }
    // Check symmetry within tight tolerance.
    if (m[0][1] - m[1][0]).abs() > 1e-9
        || (m[0][2] - m[2][0]).abs() > 1e-9
        || (m[1][2] - m[2][1]).abs() > 1e-9
    {
        return false;
    }
    // Sylvester's criterion + finite non-zero determinant (matching core inverse3).
    let d1 = m[0][0];
    let d2 = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = -(m[1][0] * m[2][2] - m[1][2] * m[2][0]);
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    d1.is_finite()
        && d1 > 0.0
        && d2.is_finite()
        && d2 > 0.0
        && det.is_finite()
        && det > 0.0
}

fn validate_thrusters(thrusters: &[Thruster; NUM_THRUSTERS]) -> bool {
    for t in thrusters {
        if !is_vec3_finite(&t.position)
            || !is_vec3_finite(&t.direction)
            || !t.force.is_finite()
            || t.force <= 0.0
        {
            return false;
        }
        let n = vec_norm(&t.direction);
        if !n.is_finite() || (n - 1.0).abs() > 1e-4 {
            return false;
        }
    }
    true
}

/// Validates an explicit [`Scenario`] before episode construction.
///
/// Checks all physical, reset, benchmark-clock, tier-semantics, and brief-consistency invariants:
/// - `scenario.brief.tier == scenario.tier` and `scenario.brief.contract_version == CONTRACT_VERSION`.
/// - Approved benchmark timing (`dt_s == DT`, `min_pulse_ticks == MIN_PULSE_TICKS`,
///   `sensor_period_ticks == SENSOR_PERIOD_TICKS`) and tier `idealised` flag
///   (`true` on Tiers 1–2, `false` on Tiers 3–6).
/// - Positive finite precision quanta and non-negative finite impulse budget.
/// - `scenario.initial_state.tick == 0`, all state fields finite, unit attitude norm.
/// - Agreement between `tier`, `brief`, and `target_motion`:
///   `orbital_dynamics == (tier == Tier::Tier6)`,
///   `brief.orbital_dynamics == target_motion.orbital_dynamics`,
///   `brief.orbit_mean_motion_rad_s == target_motion.mean_motion_rad_s`,
///   `mean_motion_rad_s == 0.0` and `tumble_rate_rad_s == 0.0` on Tiers 1–5,
///   and `mean_motion_rad_s > 0.0`, `tumble_rate_rad_s > 0.0`, and unit
///   `tumble_axis_h` on Tier 6.
/// - Finite valid [`DockGeometry`], [`HoldRule`]s, SPD [`VehicleParams`], and
///   [`crate::fault::validate_fault_schedule`].
pub fn validate_scenario(scenario: &Scenario) -> Result<(), ScenarioError> {
    let b = &scenario.brief;
    let p = &b.display_precision;
    let expected_idealised = matches!(scenario.tier, Tier::Tier1 | Tier::Tier2);
    if b.contract_version != CONTRACT_VERSION
        || b.tier != scenario.tier
        || b.idealised != expected_idealised
        || !b.dt_s.is_finite()
        || b.dt_s != DT
        || b.min_pulse_ticks != MIN_PULSE_TICKS
        || b.max_turn_ticks < b.min_pulse_ticks
        || b.max_episode_ticks == 0
        || b.sensor_period_ticks != SENSOR_PERIOD_TICKS
        || !b.nominal_mass_kg.is_finite()
        || b.nominal_mass_kg <= 0.0
        || !is_spd_mat3(&b.nominal_inertia_kg_m2)
        || !validate_thrusters(&b.nominal_thrusters)
        || !b.initial_impulse_budget_n_s.is_finite()
        || b.initial_impulse_budget_n_s < 0.0
        || !p.pos_m_quantum.is_finite()
        || p.pos_m_quantum <= 0.0
        || !p.vel_m_s_quantum.is_finite()
        || p.vel_m_s_quantum <= 0.0
        || !p.angle_deg_quantum.is_finite()
        || p.angle_deg_quantum <= 0.0
        || !p.rate_deg_s_quantum.is_finite()
        || p.rate_deg_s_quantum <= 0.0
        || !p.unit_vec_quantum.is_finite()
        || p.unit_vec_quantum <= 0.0
        || !p.impulse_n_s_quantum.is_finite()
        || p.impulse_n_s_quantum <= 0.0
    {
        return Err(ScenarioError::InvalidBrief);
    }

    let g = &b.geometry;
    if !is_vec3_finite(&g.chaser_ring_body_m)
        || !is_vec3_finite(&g.target_ring_in_d_m)
        || !g.chaser_hull_radius_m.is_finite()
        || g.chaser_hull_radius_m <= 0.0
        || !g.ring_capture_aperture_m.is_finite()
        || g.ring_capture_aperture_m <= 0.0
        || !g.station_hull_radius_m.is_finite()
        || g.station_hull_radius_m <= 0.0
        || !g.keep_out_sphere_radius_m.is_finite()
        || g.keep_out_sphere_radius_m <= g.station_hull_radius_m
        || !g.corridor_half_angle_rad.is_finite()
        || g.corridor_half_angle_rad <= 0.0
        || g.corridor_half_angle_rad >= core::f64::consts::FRAC_PI_2
        || !g.corridor_terminal_radius_m.is_finite()
        || g.corridor_terminal_radius_m <= 0.0
        || !g.max_range_m.is_finite()
        || g.max_range_m <= g.keep_out_sphere_radius_m
    {
        return Err(ScenarioError::InvalidGeometry);
    }

    for (i, h) in b.holds.iter().enumerate() {
        if !h.range_m.is_finite()
            || h.range_m <= 0.0
            || !h.range_tol_m.is_finite()
            || h.range_tol_m <= 0.0
            || !h.max_lateral_offset_m.is_finite()
            || h.max_lateral_offset_m <= 0.0
            || !h.max_speed_m_s.is_finite()
            || h.max_speed_m_s <= 0.0
            || h.dwell_ticks == 0
        {
            return Err(ScenarioError::InvalidHoldRule);
        }
        if i > 0 && h.range_m >= b.holds[i - 1].range_m {
            return Err(ScenarioError::InvalidHoldRule);
        }
    }

    let v = &scenario.vehicle;
    if !v.mass_kg.is_finite()
        || v.mass_kg <= 0.0
        || !is_spd_mat3(&v.inertia_kg_m2)
        || !validate_thrusters(&v.thrusters)
    {
        return Err(ScenarioError::InvalidVehicle);
    }

    let s = &scenario.initial_state;
    let qn = libm::sqrt(
        s.attitude[0] * s.attitude[0]
            + s.attitude[1] * s.attitude[1]
            + s.attitude[2] * s.attitude[2]
            + s.attitude[3] * s.attitude[3],
    );
    if s.tick != 0
        || !is_vec3_finite(&s.position)
        || !is_vec3_finite(&s.velocity)
        || !is_vec3_finite(&s.angular_velocity)
        || !s.attitude.iter().all(|c| c.is_finite())
        || !qn.is_finite()
        || (qn - 1.0).abs() > 1e-4
    {
        return Err(ScenarioError::InvalidInitialState);
    }

    let tm = &scenario.target_motion;
    let expected_orbital = scenario.tier == Tier::Tier6;
    if tm.orbital_dynamics != expected_orbital
        || b.orbital_dynamics != tm.orbital_dynamics
        || !tm.mean_motion_rad_s.is_finite()
        || !b.orbit_mean_motion_rad_s.is_finite()
        || b.orbit_mean_motion_rad_s != tm.mean_motion_rad_s
        || (!tm.orbital_dynamics && tm.mean_motion_rad_s != 0.0)
        || (tm.orbital_dynamics && tm.mean_motion_rad_s <= 0.0)
        || !is_vec3_finite(&tm.tumble_axis_h)
        || !tm.tumble_rate_rad_s.is_finite()
        || (!expected_orbital && tm.tumble_rate_rad_s != 0.0)
        || (expected_orbital && tm.tumble_rate_rad_s <= 0.0)
    {
        return Err(ScenarioError::InvalidTargetMotion);
    }
    if tm.tumble_rate_rad_s != 0.0 {
        let an = vec_norm(&tm.tumble_axis_h);
        if !an.is_finite() || (an - 1.0).abs() > 1e-4 {
            return Err(ScenarioError::InvalidTargetMotion);
        }
    }

    validate_fault_schedule(&scenario.faults, &scenario.vehicle.thrusters)
        .map_err(ScenarioError::InvalidFaultSchedule)?;

    Ok(())
}

/// Pure-integer SplitMix64 step, bit-identical across native and WebAssembly.
pub fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Standard normal `N(0, 1)` draw using Box-Muller via `libm` only.
pub fn standard_normal(rng: &mut u64) -> f64 {
    let u1 = (((splitmix64(rng) >> 11) as f64) + 0.5) * (1.0 / ((1_u64 << 53) as f64));
    let u2 = ((splitmix64(rng) >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64));
    libm::sqrt(-2.0 * libm::log(u1)) * libm::cos(2.0 * core::f64::consts::PI * u2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::relative_ring_kinematics;

    #[test]
    fn all_tiers_generate_valid_scenarios_starting_outside_250m() {
        for tier in ALL_TIERS {
            for seed in 0..30_u64 {
                let sc = generate_scenario(tier, seed);
                assert_eq!(validate_scenario(&sc), Ok(()));
                let tp0 = target_pose(&sc.target_motion, 0, 0.0, DT);
                let kin = relative_ring_kinematics(
                    &sc.initial_state,
                    &sc.brief.geometry.chaser_ring_body_m,
                    &tp0,
                    &sc.brief.geometry.target_ring_in_d_m,
                );
                let range = -kin.d_ring_d[0];
                assert!(
                    (259.9..=280.1).contains(&range),
                    "tier={tier:?} seed={seed} range={range}"
                );
            }
        }
    }

    #[test]
    fn validate_scenario_rejects_nonzero_initial_tick_and_orbital_mismatch() {
        let mut sc = generate_scenario(Tier::Tier6, 1);
        sc.initial_state.tick = 1;
        assert_eq!(
            validate_scenario(&sc),
            Err(ScenarioError::InvalidInitialState)
        );

        let mut sc2 = generate_scenario(Tier::Tier6, 1);
        sc2.brief.orbital_dynamics = false;
        assert_eq!(
            validate_scenario(&sc2),
            Err(ScenarioError::InvalidTargetMotion)
        );

        let mut sc3 = generate_scenario(Tier::Tier3, 0);
        sc3.brief.sensor_period_ticks = 1;
        assert_eq!(validate_scenario(&sc3), Err(ScenarioError::InvalidBrief));

        let mut sc4 = generate_scenario(Tier::Tier3, 0);
        sc4.brief.idealised = true;
        assert_eq!(validate_scenario(&sc4), Err(ScenarioError::InvalidBrief));

        let mut sc5 = generate_scenario(Tier::Tier6, 0);
        sc5.brief.orbital_dynamics = false;
        sc5.brief.orbit_mean_motion_rad_s = 0.0;
        sc5.target_motion.orbital_dynamics = false;
        sc5.target_motion.mean_motion_rad_s = 0.0;
        sc5.target_motion.tumble_rate_rad_s = 0.0;
        assert_eq!(
            validate_scenario(&sc5),
            Err(ScenarioError::InvalidTargetMotion)
        );
    }
}
