//! SpaceBench v2 Phase 5 — End-to-End Closed-Loop GNC Mission Runner
//! (`#![no_std]`, `#![forbid(unsafe_code)]`).
//!
//! Couples all five phases of SpaceBench v2 into a single deterministic,
//! strictly truth-isolated flight loop:
//! 1. **Phase 1 (`crates/env`):** Full 6-DOF Encke + `J2–J4` + corotating drag +
//!    conical SRP/eclipse + gravity-gradient + ISS TEA micro-motion.
//! 2. **Phase 2 (`draco.rs`, `valve.rs`, `depletion.rs`, `plume.rs`):**
//!    16-Draco 6-DOF allocation (single-jet fault tolerant), solenoid valve lag &
//!    MIB, Tsiolkovsky propellant depletion + Steiner inertia update, and ISS plume loads.
//! 3. **Phase 3 (`sensors.rs`):** 5 Hz DragonEye Flash LIDAR, 10 Hz IDA-2 Optical PDT
//!    (eclipse & sun-in-FOV coupled), 5 Hz zenith Star Tracker, and 200 Hz FOG IMU.
//! 4. **Phase 5a (`esekf.rs`):** 12-state Joseph-form ES-EKF/MEKF (CoM internal state)
//!    driving the GNC controller strictly from [`GncNavEstimate`] and nominal onboard
//!    mass/thruster models — ZERO access to dispersed plant truth.
//! 5. **Phase 4 (`soft_capture.rs`):** Pre-contact **Free Drift** handoff (gated on
//!    estimated IDSS envelope + healthy navigation, and verified `all_valves_closed_at_contact`
//!    starting from first leading-petal physical contact) into the 6-strut passive
//!    Stewart-Gough hexapod → microswitch persistence → physical bulkhead retraction →
//!    **12-hook Hard-Capture (`97,150 N` seal)**, or active **Safe Abort Retreat** if
//!    relative navigation is degraded/blacked-out or out-of-envelope inside close range.

use crate::depletion::MassPropertyState;
use crate::draco::{
    NUM_DRACO, Wrench6, dispatch_wrench_6dof, dragon2_draco_layout, wrench_from_throttles,
};
use crate::esekf::{
    EsEkf12, EsEkfConfig, GncNavEstimate, TargetOrbitalContext, hash_esekf_state, quat_log,
};
use crate::plume::{PlumeLoadSample, evaluate_plume_impingement};
use crate::scenario2::{
    AsFlownScenario, Dock2Kinematics, ESTIMATE_CHASER_RING_BODY_M, ESTIMATE_TARGET_RING_IN_D_M,
    IDSS_MAX_CLOSING_M_S, IDSS_MIN_CLOSING_M_S, compute_dock2_kinematics,
    evaluate_idss_precontact_referee, generate_as_flown_scenario, initial_state_from_scenario,
    quat_to_rpy_rad,
};
use crate::sensors::{RelNavSensorSuite, SensorSuiteConfig, hash_sensor_packet};
use crate::soft_capture::{
    CapturePhase, ContactInit, HexapodParams, InterfaceLoads, SoftCaptureState,
    hash_soft_capture_state,
};
use crate::valve::{ValveBankState, ValveParams};
use spacebench_core::{DT, FNV_OFFSET, Quat, Vec3, Wrench};
use spacebench_env::atmosphere::drag_accel;
use spacebench_env::attitude_env::evaluate_iss_tea_attitude_with_accel;
use spacebench_env::gravity::total_gravity_accel;
use spacebench_env::math::{
    f64_max, hash_byte, hash_f64, hash_u64, quat_conj, quat_exp, quat_mul, quat_normalize,
    quat_rotate, quat_rotate_inv, vec_add, vec_norm, vec_scale, vec_sub,
};
use spacebench_env::propagator::{hash_relative_state, rk4_step_relative_6dof};
use spacebench_env::srp_eclipse::{EclipseRegime, srp_accel};

const DEG_TO_RAD: f64 = core::f64::consts::PI / 180.0;
const RAD_TO_DEG: f64 = 180.0 / core::f64::consts::PI;

/// NASA/JSC/FOD/TOPO ISS OEM reference mass (kg) used for two-body reduced mass at contact.
const ISS_REF_MASS_KG: f64 = 477_610.0;

/// Close-range navigation-health abort zone (m): inside this range, if relative sensors
/// have been blind for `>= ABORT_REL_BLACKOUT_TICKS` or `pos_sigma_rss_m > ABORT_POS_SIGMA_M`,
/// the flight computer latches an active retreat abort instead of entering Free Drift.
const ABORT_ZONE_RANGE_M: f64 = 4.5;
const ABORT_REL_BLACKOUT_TICKS: u64 = 400; // 2.0 s without LIDAR or Optical PDT update
const ABORT_POS_SIGMA_M: f64 = 0.30;
const ABORT_SAFE_CLEAR_RANGE_M: f64 = 10.0;

/// Explicit onboard initial navigation prior handed to the flight computer at startup
/// (allows strict zero-truth initialization decoupled from plant state).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnboardInitialPrior {
    /// Initial estimated active-minus-passive ring displacement in `D` (m).
    pub d_ring_d_init: Vec3,
    /// Initial estimated active-ring velocity in `D` (m/s).
    pub u_ring_d_init: Vec3,
    /// Initial estimated relative attitude `q_body_to_d`.
    pub q_body_to_d_init: Quat,
    /// Initial estimated relative angular rate in body frame (rad/s).
    pub omega_rel_init: Vec3,
    /// Initial estimated body-frame gyro bias (rad/s).
    pub b_g_init: Vec3,
}

/// High-level mission phase for end-to-end closed-loop docking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ClosedLoopMissionPhase {
    /// Active ES-EKF closed-loop 16-Draco approach.
    ActiveApproach = 0,
    /// Pre-contact Free Drift coast (all thrusters commanded OFF, valves closing/closed).
    FreeDriftApproach = 1,
    /// Post-contact compliant 6-DOF Stewart-Gough hexapod capture & retraction.
    SoftCaptureContact = 2,
    /// Mission terminated in verified IDSS-compliant 12-hook hard-capture mate.
    HardMated = 3,
    /// Mission terminated in safe abort, out-of-envelope/powered rejection, or bounce retreat.
    AbortedOrRetreated = 4,
}

/// Guidance mode directive emitted by [`compute_closed_loop_gnc_wrench`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum GncModeCommand {
    /// Normal active closed-loop 6-DOF approach.
    Active = 0,
    /// Navigation healthy and within estimated IDSS envelope inside `free_drift_range_m`: shut down all thrusters.
    EnterFreeDrift = 1,
    /// Navigation degraded/blacked-out or out-of-envelope inside close range: actively brake and retreat.
    AbortRetreat = 2,
}

/// Configuration for one end-to-end closed-loop docking mission.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClosedLoopConfig {
    /// Underlying orbital, spacecraft, valve, and thruster dispersion scenario (plant truth).
    pub scenario: AsFlownScenario,
    /// Phase 3 sensor suite configuration (including any injected sensor faults).
    pub sensor_config: SensorSuiteConfig,
    /// Phase 5 ES-EKF configuration.
    pub esekf_config: EsEkfConfig,
    /// Phase 4 hexapod mechanism base parameters (reduced mass & inertia updated at contact).
    pub hexapod_params: HexapodParams,
    /// Optional explicit onboard initial navigation prior (`None` synthesizes a realistic
    /// noisy handoff from `init_*_err_sigma_*`).
    pub onboard_initial_prior: Option<OnboardInitialPrior>,
    /// Optional explicit startup failed-jet bitmask known to flight software (`None` defaults
    /// to `scenario.failed_off_mask` for pre-existing pre-flight-known failures).
    pub onboard_known_failed_mask: Option<u32>,
    /// Estimated axial range at which Free Drift is entered (m; `ESTIMATE`, default `0.35 m`,
    /// providing ~4.6 s coast >> 0.185 s valve rundown so every valve is exact `0.0` at contact).
    pub free_drift_range_m: f64,
    /// Maximum active-approach closing speed at long range (m/s; default `0.55 m/s`).
    pub max_closing_speed_m_s: f64,
    /// Optional mid-approach hard failed-off Draco jet index `0..16`.
    pub midflight_failed_jet: Option<usize>,
    /// Mission time (s) at which `midflight_failed_jet` physically fails OFF.
    pub midflight_fail_time_s: f64,
    /// Onboard fault-detection latency (s) before GNC reallocates around the failed jet.
    pub fault_detect_delay_s: f64,
    /// Initial ES-EKF 1-sigma position/velocity/attitude initialization errors (zero-mean seeded).
    pub init_pos_err_sigma_m: f64,
    pub init_vel_err_sigma_m_s: f64,
    pub init_att_err_sigma_rad: f64,
    /// Maximum approach ticks before timeout.
    pub max_approach_ticks: u64,
    /// Maximum post-contact soft-capture ticks (`60 s = 12,000` ticks).
    pub max_capture_ticks: u64,
}

impl ClosedLoopConfig {
    /// Builds a nominal dispersed end-to-end mission starting at `initial_range_m`.
    pub fn nominal(seed: u64, initial_range_m: f64) -> Self {
        let scenario = generate_as_flown_scenario(seed, initial_range_m);
        let sensor_config = SensorSuiteConfig::flight_realistic(seed ^ 0x5345_4E53_0005);
        Self {
            scenario,
            sensor_config,
            esekf_config: EsEkfConfig::FLIGHT_DEFAULT,
            hexapod_params: HexapodParams::DEMO1_NOMINAL,
            onboard_initial_prior: None,
            onboard_known_failed_mask: None,
            free_drift_range_m: 0.35,
            max_closing_speed_m_s: 0.55,
            midflight_failed_jet: None,
            midflight_fail_time_s: 0.0,
            fault_detect_delay_s: 0.25,
            init_pos_err_sigma_m: 0.06,
            init_vel_err_sigma_m_s: 0.005,
            init_att_err_sigma_rad: 0.12 * DEG_TO_RAD,
            max_approach_ticks: 220_000,
            max_capture_ticks: 12_000,
        }
    }
}

/// Complete telemetry & V&V receipt for an end-to-end closed-loop flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClosedLoopOutcome {
    /// Final high-level mission phase (`HardMated` strictly requires IDSS pre-contact +
    /// Free Drift before leading-petal contact + all valves closed + hexapod loads OK + 12 hooks).
    pub mission_phase: ClosedLoopMissionPhase,
    /// Whether the active ring reached physical contact (`d_ring_d[0] >= 0`).
    pub contacted: bool,
    /// Whether physical first contact satisfied all `IDSS Rev F Table 3.3.1.1-2` limits.
    pub idss_precontact_passed: bool,
    /// Whether the chaser remained inside the strict `±10 deg` `IRSIS 2019` approach cone.
    pub corridor_ok: bool,
    /// Whether Free Drift was cleanly entered prior to first physical leading-petal contact.
    pub free_drift_entered: bool,
    /// Maximum physical solenoid valve thrust fraction across all 16 Dracos from first
    /// leading-petal contact through ring-center plane contact.
    pub max_valve_fraction_at_contact: f64,
    /// Whether every physical thruster valve was exact `0.0` at first physical contact.
    pub all_valves_closed_at_contact: bool,
    /// Whether onboard navigation-health or out-of-envelope fault detection latched a safe abort retreat.
    pub abort_triggered: bool,
    /// Final true axial separation `-d_ring_d[0]` at end of approach phase (m; `> 0` on retreat).
    pub final_axial_separation_m: f64,
    /// Whether the chaser completed compliant soft-capture, retraction, and 12-hook hard mate.
    pub hard_captured: bool,
    /// Final Phase 4 soft-capture state machine phase (`Approaching` if never contacted).
    pub final_capture_phase: CapturePhase,
    /// Approach ticks elapsed until first contact, abort clear, or timeout.
    pub approach_ticks: u64,
    /// Post-contact soft-capture / retraction ticks elapsed.
    pub capture_ticks: u64,
    /// True closing speed at first contact (m/s).
    pub contact_closing_m_s: f64,
    /// True lateral offset at first contact (m).
    pub contact_lat_offset_m: f64,
    /// True pitch/yaw vector-sum misalignment at first contact (deg).
    pub contact_py_deg: f64,
    /// True roll misalignment at first contact (deg).
    pub contact_roll_deg: f64,
    /// Peak ES-EKF 3D position estimation error during approach (m).
    pub peak_pos_est_err_m: f64,
    /// ES-EKF 3D position estimation error at contact/termination (m).
    pub contact_pos_est_err_m: f64,
    /// Peak ES-EKF 3D attitude estimation error during approach (deg).
    pub peak_att_est_err_deg: f64,
    /// Peak ES-EKF 1-sigma RSS position uncertainty during approach (m).
    pub peak_pos_sigma_m: f64,
    /// Peak hexapod interface loads experienced during soft-capture.
    pub peak_hexapod_loads: InterfaceLoads,
    /// Whether hexapod interface loads stayed strictly within `IDSS Table 3.3.1.4-1`.
    pub hexapod_idss_loads_ok: bool,
    /// Number of hard-capture hooks engaged (`12` at hard mate).
    pub hard_hooks_engaged: u8,
    /// Final hard-mate bulkhead seal closure load (`97,150 N` at hard mate).
    pub seal_closure_load_n: f64,
    /// Total true propellant burned during approach (kg).
    pub propellant_burned_kg: f64,
    /// Peak plume impingement force on IDA-2 + Harmony bulkhead (N).
    pub peak_ida_plume_force_n: f64,
    /// Accepted DragonEye LIDAR updates during approach.
    pub lidar_updates: u64,
    /// Accepted IDA-2 Optical PDT updates during approach.
    pub optical_updates: u64,
    /// Accepted Star Tracker updates during approach.
    pub star_tracker_updates: u64,
    /// Ticks spent in full sunlight during approach.
    pub sunlit_ticks: u64,
    /// Ticks spent in Earth penumbra or umbra during approach.
    pub eclipse_ticks: u64,
    /// Per-tick chained whole-state FNV-1a hash across approach + ES-EKF + soft-capture.
    pub state_hash: u64,
}

#[inline]
fn splitmix64(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn rand_normal_pair(s: &mut u64) -> (f64, f64) {
    let u1 = (((splitmix64(s) >> 12) as f64) + 0.5) * (1.0 / 4_503_599_627_370_496.0);
    let u2 = (((splitmix64(s) >> 12) as f64) + 0.5) * (1.0 / 4_503_599_627_370_496.0);
    let r = libm::sqrt(-2.0 * libm::log(u1));
    let phi = 2.0 * core::f64::consts::PI * u2;
    (r * libm::cos(phi), r * libm::sin(phi))
}

/// Checks whether the active ring's leading petal or center plane has reached physical
/// contact (`x >= 0` with radial ring overlap matching `soft_capture.rs::evaluate_contact_entry`).
#[inline]
fn leading_petal_contact(kin: &Dock2Kinematics, hp: &HexapodParams) -> bool {
    let center_lat = libm::hypot(kin.d_ring_d[1], kin.d_ring_d[2]);
    if center_lat > 2.0 * hp.ring_radius_m + 0.15 {
        return false;
    }
    let mut max_petal_x = kin.d_ring_d[0];
    let petals_b = hp.petal_points_body();
    for petal in &petals_b {
        let local_petal_b = [0.0, petal[1], petal[2]];
        let offset_d = quat_rotate(&kin.q_body_to_d, &local_petal_b);
        let px = kin.d_ring_d[0] + offset_d[0];
        if px > max_petal_x {
            max_petal_x = px;
        }
    }
    max_petal_x >= 0.0
}

/// Checks whether onboard navigation health requires an immediate close-range abort.
#[inline]
pub fn nav_requires_close_range_abort(nav: &GncNavEstimate) -> bool {
    let range_hat = -nav.d_ring_d_hat[0];
    let nav_degraded = nav.ticks_since_rel_update >= ABORT_REL_BLACKOUT_TICKS
        || nav.pos_sigma_rss_m > ABORT_POS_SIGMA_M;
    range_hat < ABORT_ZONE_RANGE_M && nav_degraded
}

/// Checks whether the **estimated** approach kinematics at Free Drift entry satisfy
/// the IDSS Rev F Table 3.3.1.1-2 contact envelope (with conservative margin so the
/// vehicle never enters Free Drift into an out-of-envelope impact).
#[inline]
pub fn nav_within_estimated_idss_envelope(nav: &GncNavEstimate) -> bool {
    let closing = nav.u_ring_d_hat[0];
    let lat_off = libm::hypot(nav.d_ring_d_hat[1], nav.d_ring_d_hat[2]);
    let lat_spd = libm::hypot(nav.u_ring_d_hat[1], nav.u_ring_d_hat[2]);
    let rpy = quat_to_rpy_rad(&nav.q_body_to_d_hat);
    let py_deg = libm::hypot(rpy[1], rpy[2]) * RAD_TO_DEG;
    let roll_deg = (rpy[0] * RAD_TO_DEG).abs();
    let py_rate_deg = libm::hypot(nav.omega_rel_body_hat[1], nav.omega_rel_body_hat[2]) * RAD_TO_DEG;
    let roll_rate_deg = (nav.omega_rel_body_hat[0] * RAD_TO_DEG).abs();

    (IDSS_MIN_CLOSING_M_S..=IDSS_MAX_CLOSING_M_S).contains(&closing)
        && lat_off <= 0.095
        && lat_spd <= 0.038
        && py_deg <= 3.8
        && roll_deg <= 3.8
        && py_rate_deg <= 0.19
        && roll_rate_deg <= 0.19
}

/// Computes desired 6-DOF body wrench strictly from [`GncNavEstimate`] and nominal onboard
/// mass properties (ZERO access to dispersed plant truth).
///
/// Priority order:
/// 1. If `abort_latched` or close-range navigation health fails -> [`GncModeCommand::AbortRetreat`].
/// 2. Else if `range_hat <= free_drift_range_m`:
///    - If [`nav_within_estimated_idss_envelope`] -> [`GncModeCommand::EnterFreeDrift`] (zero wrench).
///    - Else -> [`GncModeCommand::AbortRetreat`] (never drift into an out-of-envelope contact!).
/// 3. Else -> [`GncModeCommand::Active`] smooth braking + lateral/attitude PD control.
pub fn compute_closed_loop_gnc_wrench(
    nav: &GncNavEstimate,
    onboard_mass_kg: f64,
    onboard_inertia_diag: &[f64; 3],
    free_drift_range_m: f64,
    max_closing_speed_m_s: f64,
    abort_latched: bool,
) -> (Wrench6, GncModeCommand) {
    let range_hat = -nav.d_ring_d_hat[0];

    // 1. Navigation-health abort ALWAYS outranks Free Drift entry:
    let nav_abort = abort_latched || nav_requires_close_range_abort(nav);
    let envelope_abort =
        !nav_abort && range_hat <= free_drift_range_m && !nav_within_estimated_idss_envelope(nav);
    let do_abort = nav_abort || envelope_abort;

    let (target_closing, mode) = if do_abort {
        (-0.08, GncModeCommand::AbortRetreat)
    } else if range_hat <= free_drift_range_m {
        return ([0.0; 6], GncModeCommand::EnterFreeDrift);
    } else {
        // Smooth braking profile: 0.075 m/s final contact target (IDSS midpoint),
        // ramping gently with range up to max_closing_speed_m_s while respecting braking envelope:
        let brake_profile = 0.075 + libm::sqrt(2.0 * 0.0012 * f64_max(range_hat - 1.5, 0.0));
        let near_profile = 0.075 + 0.008 * range_hat;
        let mut tc = if brake_profile < near_profile {
            brake_profile
        } else {
            near_profile
        };
        if tc > max_closing_speed_m_s {
            tc = max_closing_speed_m_s;
        }
        if tc < 0.075 {
            tc = 0.075;
        }
        // Long-range sensor-dropout caution: slow closing rate outside abort zone to give sensors time to recover:
        if nav.ticks_since_rel_update >= ABORT_REL_BLACKOUT_TICKS && range_hat < 12.0 && tc > 0.05 {
            tc = 0.05;
        }
        (tc, GncModeCommand::Active)
    };

    // Desired acceleration in D frame (lateral PD + axial P + CW Coriolis feedforward):
    let kp_lat = 0.065;
    let kd_lat = 0.54;
    let kd_ax = if do_abort { 0.85 } else { 0.42 };
    let n_orb = 0.001_13_f64;
    let a_d = [
        kd_ax * (target_closing - nav.u_ring_d_hat[0]),
        -kp_lat * nav.d_ring_d_hat[1] - kd_lat * nav.u_ring_d_hat[1],
        -kp_lat * nav.d_ring_d_hat[2] - kd_lat * nav.u_ring_d_hat[2]
            + 2.0 * n_orb * nav.u_ring_d_hat[0],
    ];
    let f_d = vec_scale(&a_d, onboard_mass_kg);
    let f_b = quat_rotate_inv(&nav.q_body_to_d_hat, &f_d);

    // Attitude PD driving estimated q_body_to_d_hat -> identity and omega_rel_body_hat -> 0:
    let theta_err = quat_log(&nav.q_body_to_d_hat);
    let kp_att = 0.13;
    let kd_att = 0.72;
    let tau_b = [
        onboard_inertia_diag[0] * (-kp_att * theta_err[0] - kd_att * nav.omega_rel_body_hat[0]),
        onboard_inertia_diag[1] * (-kp_att * theta_err[1] - kd_att * nav.omega_rel_body_hat[1]),
        onboard_inertia_diag[2] * (-kp_att * theta_err[2] - kd_att * nav.omega_rel_body_hat[2]),
    ];

    ([f_b[0], f_b[1], f_b[2], tau_b[0], tau_b[1], tau_b[2]], mode)
}

/// Runs a complete end-to-end closed-loop SpaceBench v2 docking mission:
/// ES-EKF-guided 16-Draco approach (truth-isolated onboard flight software) →
/// pre-contact Free Drift (estimated-IDSS gated, verified zero valves from first
/// leading-petal contact) → compliant 6-DOF Stewart-Gough hexapod soft-capture →
/// physical retraction → 12-hook Hard-Capture (or active Safe Abort Retreat on
/// close-range navigation loss or out-of-envelope approach).
pub fn run_closed_loop_mission(cfg: &ClosedLoopConfig) -> ClosedLoopOutcome {
    let sc = &cfg.scenario;

    // --- Plant (ground-truth physics) state ---
    let mut state = initial_state_from_scenario(sc);
    let mut plant_mass = sc.mass_state;
    let mut env_model = sc.env_model;
    let mut plant_valves = ValveBankState::new();
    let mut sensors = RelNavSensorSuite::new(cfg.sensor_config);

    // --- Flight software (strictly truth-isolated onboard nominal models) ---
    let onboard_thrusters = dragon2_draco_layout();
    let onboard_valve_params = ValveParams::DRACO_CALIBRATED_SYMMETRIC;
    let mut onboard_mass = MassPropertyState::dragon_nominal();
    let mut onboard_valves = ValveBankState::new();
    let base_known_failed_mask = cfg.onboard_known_failed_mask.unwrap_or(sc.failed_off_mask);

    let a_t0 = total_gravity_accel(&state.target_position, &env_model.gravity);
    let kin0 = compute_dock2_kinematics(&state, 0.0, &sc.iss_tea, &plant_mass.com_body_m(), &a_t0);
    let iss_att0 = evaluate_iss_tea_attitude_with_accel(
        &state.target_position,
        &state.target_velocity,
        &a_t0,
        0.0,
        &sc.iss_tea,
    );
    let mut prev_omega_d_in_d = iss_att0.omega_d_in_d;

    // Initialize ES-EKF either from explicit onboard prior or realistic seeded handoff error:
    let (d_init, u_init, q_init, omega_init, bg_init) = if let Some(prior) = cfg.onboard_initial_prior {
        (
            prior.d_ring_d_init,
            prior.u_ring_d_init,
            quat_normalize(&prior.q_body_to_d_init),
            prior.omega_rel_init,
            prior.b_g_init,
        )
    } else {
        let mut init_rng = sc.seed ^ 0xE5EF_5005_1212_0001;
        let (ep0, ep1) = rand_normal_pair(&mut init_rng);
        let (ep2, ev0) = rand_normal_pair(&mut init_rng);
        let (ev1, ev2) = rand_normal_pair(&mut init_rng);
        let (ea0, ea1) = rand_normal_pair(&mut init_rng);
        let (ea2, _) = rand_normal_pair(&mut init_rng);

        let d = [
            kin0.d_ring_d[0] + cfg.init_pos_err_sigma_m * ep0,
            kin0.d_ring_d[1] + cfg.init_pos_err_sigma_m * ep1,
            kin0.d_ring_d[2] + cfg.init_pos_err_sigma_m * ep2,
        ];
        let u = [
            kin0.u_ring_d[0] + cfg.init_vel_err_sigma_m_s * ev0,
            kin0.u_ring_d[1] + cfg.init_vel_err_sigma_m_s * ev1,
            kin0.u_ring_d[2] + cfg.init_vel_err_sigma_m_s * ev2,
        ];
        let dq = quat_exp(&[
            cfg.init_att_err_sigma_rad * ea0,
            cfg.init_att_err_sigma_rad * ea1,
            cfg.init_att_err_sigma_rad * ea2,
        ]);
        let q = quat_normalize(&quat_mul(&kin0.q_body_to_d, &dq));
        (d, u, q, [0.0; 3], [0.0; 3])
    };

    let mut ekf_cfg = cfg.esekf_config;
    ekf_cfg.ring_offset_body_m = vec_sub(&ESTIMATE_CHASER_RING_BODY_M, &onboard_mass.com_body_m());
    ekf_cfg.target_ring_in_d_m = ESTIMATE_TARGET_RING_IN_D_M;
    ekf_cfg.star_tracker_boresight_body = cfg.sensor_config.star_tracker_boresight_body;
    ekf_cfg.lidar_quantization_enabled = cfg.sensor_config.enable_lidar_quantization;

    let mut ekf = EsEkf12::from_ring_state(
        ekf_cfg,
        d_init,
        u_init,
        q_init,
        omega_init,
        bg_init,
        f64_max(cfg.init_pos_err_sigma_m, 0.02),
        f64_max(cfg.init_vel_err_sigma_m_s, 0.003),
        f64_max(cfg.init_att_err_sigma_rad, 0.05 * DEG_TO_RAD),
        0.02 * DEG_TO_RAD / 3600.0,
    );

    const CTRL_WINDOW_TICKS: u32 = 200; // 1 Hz GNC dispatch
    let min_pulse_ticks = {
        let raw = libm::round(onboard_valve_params.min_on_time_s / DT) as u32;
        if raw == 0 { 1 } else { raw }
    };
    let mut active_on_ticks = [0_u32; NUM_DRACO];
    let mut window_offset: u32 = 0;

    let mut free_drift_entered = false;
    let mut free_drift_before_first_contact = false;
    let mut abort_triggered = false;
    let mut corridor_ok = true;
    let mut total_prop_kg = 0.0_f64;
    let mut peak_ida = 0.0_f64;
    let mut peak_pos_err = 0.0_f64;
    let mut peak_att_err_deg = 0.0_f64;
    let mut peak_pos_sigma = 0.0_f64;
    let mut sunlit_ticks = 0_u64;
    let mut eclipse_ticks = 0_u64;
    let mut last_plant_wrench = Wrench {
        force: [0.0; 3],
        torque: [0.0; 3],
    };
    let mut last_plant_m_eff = plant_mass.total_mass_kg();

    let mut hash = hash_relative_state(FNV_OFFSET, &state);
    hash = hash_esekf_state(hash, &ekf);

    let mut contacted = false;
    let mut max_valve_fraction_at_contact = 0.0_f64;
    let mut approach_end_tick = cfg.max_approach_ticks;
    let mut end_kin = kin0;

    for tick in 0..cfg.max_approach_ticks {
        let t_s = (tick as f64) * DT;
        let plant_com = plant_mass.com_body_m();
        let a_t = total_gravity_accel(&state.target_position, &env_model.gravity);
        let kin = compute_dock2_kinematics(&state, t_s, &sc.iss_tea, &plant_com, &a_t);
        let iss_att = evaluate_iss_tea_attitude_with_accel(
            &state.target_position,
            &state.target_velocity,
            &a_t,
            t_s,
            &sc.iss_tea,
        );
        let omega_d_dot_in_d = if tick > 0 {
            vec_scale(&vec_sub(&iss_att.omega_d_in_d, &prev_omega_d_in_d), 1.0 / DT)
        } else {
            [0.0; 3]
        };
        prev_omega_d_in_d = iss_att.omega_d_in_d;

        // Compute true non-gravitational chaser specific force in body frame covering interval (t_{k-1}, t_k]:
        let r_chaser_eci = vec_add(&state.target_position, &state.rel_position);
        let v_chaser_eci = vec_add(&state.target_velocity, &state.rel_velocity);
        let a_drag_c = if env_model.enable_drag {
            drag_accel(
                &r_chaser_eci,
                &v_chaser_eci,
                &env_model.chaser_drag,
                env_model.solar_activity,
            )
        } else {
            [0.0; 3]
        };
        let a_srp_c = if env_model.enable_srp {
            srp_accel(
                &r_chaser_eci,
                &env_model.sun_dir_eci,
                &env_model.chaser_srp,
                env_model.eclipse_model,
            )
        } else {
            [0.0; 3]
        };
        let a_ng_env_b = quat_rotate_inv(&state.attitude, &vec_add(&a_drag_c, &a_srp_c));
        let a_thrust_b = vec_scale(&last_plant_wrench.force, 1.0 / last_plant_m_eff);
        let specific_force_body = vec_add(&a_thrust_b, &a_ng_env_b);

        // Uplinked ISS target non-gravitational acceleration in D (ephemeris broadcast, zero chaser truth):
        let a_drag_t = if env_model.enable_drag {
            drag_accel(
                &state.target_position,
                &state.target_velocity,
                &env_model.target_drag,
                env_model.solar_activity,
            )
        } else {
            [0.0; 3]
        };
        let a_srp_t = if env_model.enable_srp {
            srp_accel(
                &state.target_position,
                &env_model.sun_dir_eci,
                &env_model.target_srp,
                env_model.eclipse_model,
            )
        } else {
            [0.0; 3]
        };
        let a_ng_t_d = quat_rotate_inv(&iss_att.q_d_to_eci, &vec_add(&a_drag_t, &a_srp_t));

        // 1. Sample Phase 3 multi-sensor suite (LIDAR 5 Hz, Optical PDT 10 Hz, ST 5 Hz, IMU 200 Hz):
        let packet = sensors.sample(&state, &kin, &specific_force_body, &env_model.sun_dir_eci, tick);
        if packet.eclipse.regime == EclipseRegime::Sunlit {
            sunlit_ticks += 1;
        } else {
            eclipse_ticks += 1;
        }

        // ISS-only orbital context (zero chaser truth!) + onboard estimated ring lever arm:
        let ctx = TargetOrbitalContext {
            target_pos_eci_m: state.target_position,
            q_d_to_eci: iss_att.q_d_to_eci,
            omega_d_in_d: iss_att.omega_d_in_d,
            omega_d_dot_in_d,
            target_nongrav_accel_d_m_s2: a_ng_t_d,
        };
        let onboard_com = onboard_mass.com_body_m();
        ekf.config.ring_offset_body_m = vec_sub(&ESTIMATE_CHASER_RING_BODY_M, &onboard_com);

        // 2. Step Phase 5 12-state ES-EKF strictly from sensor measurements (zero thrust lag):
        ekf.step_packet(&packet, &ctx, DT);
        let nav = ekf.nav_estimate();

        // Track estimation error telemetry (diagnostic only — NEVER fed to controller!):
        let pos_err = vec_norm(&vec_sub(&kin.d_ring_d, &nav.d_ring_d_hat));
        let att_err_deg = vec_norm(&quat_log(&quat_mul(
            &quat_conj(&nav.q_body_to_d_hat),
            &kin.q_body_to_d,
        ))) * RAD_TO_DEG;
        if pos_err > peak_pos_err {
            peak_pos_err = pos_err;
        }
        if att_err_deg > peak_att_err_deg {
            peak_att_err_deg = att_err_deg;
        }
        if nav.pos_sigma_rss_m > peak_pos_sigma {
            peak_pos_sigma = nav.pos_sigma_rss_m;
        }

        // Single resolved physical first-contact event (leading petal OR ring center with radial overlap,
        // matching soft_capture.rs::evaluate_contact_entry identically):
        if leading_petal_contact(&kin, &cfg.hexapod_params) {
            contacted = true;
            approach_end_tick = tick;
            end_kin = kin;
            free_drift_before_first_contact = free_drift_entered;
            max_valve_fraction_at_contact = 0.0;
            for &vf in &plant_valves.fraction {
                if vf > max_valve_fraction_at_contact {
                    max_valve_fraction_at_contact = vf;
                }
            }
            hash = hash_sensor_packet(hash, &packet);
            hash = hash_esekf_state(hash, &ekf);
            break;
        }

        // If an active abort retreat has cleared safe standoff distance, terminate cleanly:
        if abort_triggered
            && -nav.d_ring_d_hat[0] >= ABORT_SAFE_CLEAR_RANGE_M
            && nav.u_ring_d_hat[0] < -0.02
        {
            approach_end_tick = tick;
            end_kin = kin;
            hash = hash_sensor_packet(hash, &packet);
            hash = hash_esekf_state(hash, &ekf);
            break;
        }

        if !kin.inside_corridor {
            corridor_ok = false;
        }

        // Physical vs onboard-detected thruster failure masks (supports mid-approach jet failure):
        let mut phys_failed_mask = sc.failed_off_mask;
        let mut gnc_known_failed_mask = base_known_failed_mask;
        if let Some(j_fail) = cfg.midflight_failed_jet
            && j_fail < NUM_DRACO
        {
            if t_s >= cfg.midflight_fail_time_s {
                phys_failed_mask |= 1_u32 << j_fail;
            }
            if t_s >= cfg.midflight_fail_time_s + cfg.fault_detect_delay_s {
                gnc_known_failed_mask |= 1_u32 << j_fail;
            }
        }

        // 3. Closed-loop GNC mode arbitration & 1 Hz dispatch (STRICTLY truth-isolated!):
        // Immediate check: close-range navigation loss OR out-of-envelope arrival at Free Drift
        // boundary latches AbortRetreat BEFORE Free Drift can trigger.
        if !free_drift_entered && !abort_triggered {
            if nav_requires_close_range_abort(&nav) {
                abort_triggered = true;
                window_offset = 0; // immediate retreat pulse dispatch
            } else if -nav.d_ring_d_hat[0] <= cfg.free_drift_range_m {
                if nav_within_estimated_idss_envelope(&nav) {
                    free_drift_entered = true;
                    active_on_ticks = [0_u32; NUM_DRACO];
                } else {
                    abort_triggered = true;
                    window_offset = 0; // immediate out-of-envelope abort retreat!
                }
            }
        }

        if !free_drift_entered && window_offset == 0 {
            let onboard_m = onboard_mass.total_mass_kg();
            let onboard_i = onboard_mass.inertia_about_com_kg_m2();
            let onboard_i_diag = [onboard_i[0][0], onboard_i[1][1], onboard_i[2][2]];
            let (desired, mode_cmd) = compute_closed_loop_gnc_wrench(
                &nav,
                onboard_m,
                &onboard_i_diag,
                cfg.free_drift_range_m,
                cfg.max_closing_speed_m_s,
                abort_triggered,
            );
            match mode_cmd {
                GncModeCommand::EnterFreeDrift => {
                    free_drift_entered = true;
                    active_on_ticks = [0_u32; NUM_DRACO];
                }
                GncModeCommand::AbortRetreat => {
                    abort_triggered = true;
                    let dispatch = dispatch_wrench_6dof(
                        &onboard_thrusters,
                        &onboard_com,
                        &desired,
                        gnc_known_failed_mask,
                        CTRL_WINDOW_TICKS,
                        min_pulse_ticks,
                    );
                    active_on_ticks = dispatch.on_ticks;
                }
                GncModeCommand::Active => {
                    let dispatch = dispatch_wrench_6dof(
                        &onboard_thrusters,
                        &onboard_com,
                        &desired,
                        gnc_known_failed_mask,
                        CTRL_WINDOW_TICKS,
                        min_pulse_ticks,
                    );
                    active_on_ticks = dispatch.on_ticks;
                }
            }
        }

        // Onboard commanded mask (known failures only) vs physical plant valve mask:
        let mut onboard_cmd_mask = 0_u32;
        if !free_drift_entered {
            for (j, &ticks_on) in active_on_ticks.iter().enumerate() {
                if window_offset < ticks_on {
                    onboard_cmd_mask |= 1_u32 << j;
                }
            }
        }
        let onboard_eff_mask = onboard_cmd_mask & !gnc_known_failed_mask;
        let phys_cmd_mask = onboard_cmd_mask & !phys_failed_mask;

        // Update onboard nominal propellant bookkeeper (strictly flight-software model):
        let (onb_throttles, _) = onboard_valves.step_tick(onboard_eff_mask, &onboard_valve_params, DT);
        let mut onb_impulse_n_s = 0.0_f64;
        for j in 0..NUM_DRACO {
            onb_impulse_n_s += onboard_thrusters[j].force * onb_throttles[j] * DT;
        }
        let (_, _, onb_scale) = onboard_mass.consume_impulse(onb_impulse_n_s);
        if onb_scale == 0.0 {
            onboard_valves = ValveBankState::new();
        }

        // Step physical plant solenoid valves & dispersed propellant depletion:
        let (raw_throttles, _) = plant_valves.step_tick(phys_cmd_mask, &sc.valve_params, DT);
        let mut req_impulse_n_s = 0.0_f64;
        for j in 0..NUM_DRACO {
            req_impulse_n_s += sc.thrusters[j].force * raw_throttles[j] * DT;
        }
        let (dm_kg, m_eff_kg, prop_scale) = plant_mass.consume_impulse(req_impulse_n_s);
        let mut eff_throttles = raw_throttles;
        if prop_scale < 1.0 {
            for th in &mut eff_throttles {
                *th *= prop_scale;
            }
            if prop_scale == 0.0 {
                plant_valves = ValveBankState::new();
            }
        }
        total_prop_kg += dm_kg;

        // Evaluate physical plume impingement:
        let plume: PlumeLoadSample = evaluate_plume_impingement(
            &sc.thrusters,
            &plant_com,
            &eff_throttles,
            &kin.chaser_com_d,
            &kin.q_body_to_d,
        );
        if plume.ida_harmony_force_n > peak_ida {
            peak_ida = plume.ida_harmony_force_n;
        }

        // Step true 6-DOF orbital + Encke + GG dynamics:
        let wrench: Wrench = wrench_from_throttles(&sc.thrusters, &plant_com, &eff_throttles);
        last_plant_wrench = wrench;
        last_plant_m_eff = m_eff_kg;
        env_model.chaser_drag.mass_kg = m_eff_kg;
        env_model.chaser_srp.mass_kg = m_eff_kg;

        let inertia_step = plant_mass.inertia_about_com_kg_m2();
        state = rk4_step_relative_6dof(
            &state,
            m_eff_kg,
            &inertia_step,
            &wrench,
            &env_model,
            DT,
        );

        // Chain FULL per-tick whole-state hash (orbital state, ES-EKF, full sensor packet,
        // plant & onboard mass/valves, pulse schedule, mode flags, plume loads):
        hash = hash_relative_state(hash, &state);
        hash = hash_esekf_state(hash, &ekf);
        hash = hash_sensor_packet(hash, &packet);
        hash = hash_f64(hash, plant_mass.prop_mass_kg);
        hash = hash_f64(hash, onboard_mass.prop_mass_kg);
        for j in 0..NUM_DRACO {
            hash = hash_f64(hash, plant_valves.fraction[j]);
            hash = hash_f64(hash, onboard_valves.fraction[j]);
            hash = hash_u64(hash, u64::from(active_on_ticks[j]));
        }
        hash = hash_u64(hash, u64::from(phys_cmd_mask));
        hash = hash_u64(hash, u64::from(onboard_eff_mask));
        hash = hash_u64(hash, u64::from(window_offset));
        hash = hash_byte(hash, u8::from(free_drift_entered));
        hash = hash_byte(hash, u8::from(abort_triggered));
        hash = hash_f64(hash, plume.ida_harmony_force_n);
        hash = hash_f64(hash, plume.solar_array_force_n);
        hash = hash_f64(hash, plume.peak_pressure_pa);
        hash = hash_f64(hash, plume.net_force_d_n[0]);
        hash = hash_f64(hash, plume.net_force_d_n[1]);
        hash = hash_f64(hash, plume.net_force_d_n[2]);

        window_offset += 1;
        if window_offset >= CTRL_WINDOW_TICKS {
            window_offset = 0;
        }
    }

    // Final leading-petal contact adjudication if loop ended at max_approach_ticks without break:
    if !contacted && approach_end_tick == cfg.max_approach_ticks {
        let t_end = (cfg.max_approach_ticks as f64) * DT;
        let a_end = total_gravity_accel(&state.target_position, &env_model.gravity);
        let kin_end =
            compute_dock2_kinematics(&state, t_end, &sc.iss_tea, &plant_mass.com_body_m(), &a_end);
        end_kin = kin_end;
        if leading_petal_contact(&kin_end, &cfg.hexapod_params) {
            contacted = true;
            free_drift_before_first_contact = free_drift_entered;
            max_valve_fraction_at_contact = 0.0;
            for &vf in &plant_valves.fraction {
                if vf > max_valve_fraction_at_contact {
                    max_valve_fraction_at_contact = vf;
                }
            }
        }
    }

    let free_drift_valid_at_contact = contacted && free_drift_before_first_contact;
    let all_valves_closed_at_contact = contacted && max_valve_fraction_at_contact == 0.0;
    let final_axial_separation_m = -end_kin.d_ring_d[0];
    let contact_pos_err = vec_norm(&vec_sub(&end_kin.d_ring_d, &ekf.d_ring_d_hat()));
    let rpy_c = quat_to_rpy_rad(&end_kin.q_body_to_d);
    let contact_closing = end_kin.u_ring_d[0];
    let contact_lat_off = libm::hypot(end_kin.d_ring_d[1], end_kin.d_ring_d[2]);
    let contact_py_deg = libm::hypot(rpy_c[1], rpy_c[2]) * RAD_TO_DEG;
    let contact_roll_deg = (rpy_c[0] * RAD_TO_DEG).abs();
    let idss_precontact_passed = contacted && evaluate_idss_precontact_referee(&end_kin);

    // 4. Phase 4 Handoff: strictly require passive Free Drift entered BEFORE first physical
    //    leading-petal contact with ALL 16 thruster valves exact 0.0!
    let mut capture_ticks = 0_u64;
    let mut final_capture_phase = CapturePhase::Approaching;
    let mut peak_hexapod_loads = InterfaceLoads::ZERO;
    let mut hexapod_idss_loads_ok = true;
    let mut hard_hooks_engaged = 0_u8;
    let mut seal_closure_load_n = 0.0_f64;

    if contacted && free_drift_valid_at_contact && all_valves_closed_at_contact {
        let m_c = plant_mass.total_mass_kg();
        let com_c = plant_mass.com_body_m();
        let mut hp = cfg.hexapod_params;
        hp.reduced_mass_kg = (m_c * ISS_REF_MASS_KG) / (m_c + ISS_REF_MASS_KG);
        hp.inertia_body_kg_m2 = plant_mass.inertia_about_com_kg_m2();
        hp.ring_offset_x_m = ESTIMATE_CHASER_RING_BODY_M[0] - com_c[0];

        let init = ContactInit {
            ring_pos_d: end_kin.d_ring_d,
            ring_vel_d: end_kin.u_ring_d,
            rpy_rad: rpy_c,
            omega_body_rad_s: end_kin.omega_rel_body,
        };
        let mut sc_state = SoftCaptureState::from_contact_init(&init, &hp);
        hash = hash_soft_capture_state(hash, &sc_state);

        for c_tick in 1..=cfg.max_capture_ticks {
            sc_state.step(&hp, DT);
            capture_ticks = c_tick;
            hash = hash_soft_capture_state(hash, &sc_state);
            if matches!(
                sc_state.phase,
                CapturePhase::HardCaptured | CapturePhase::FailedBounceRetreat
            ) {
                break;
            }
        }
        final_capture_phase = sc_state.phase;
        peak_hexapod_loads = sc_state.peak_loads;
        hexapod_idss_loads_ok = sc_state.idss_loads_ok;
        hard_hooks_engaged = sc_state.hard_hooks_engaged;
        seal_closure_load_n = sc_state.seal_closure_load_n;
    }

    let hard_captured = final_capture_phase == CapturePhase::HardCaptured;
    // Mission success strictly requires mechanical hard-capture AND true IDSS pre-contact compliance,
    // verified passive Free Drift before first petal contact, zero valves, and IDSS hexapod loads!
    let mission_phase = if hard_captured
        && idss_precontact_passed
        && hexapod_idss_loads_ok
        && free_drift_valid_at_contact
        && all_valves_closed_at_contact
    {
        ClosedLoopMissionPhase::HardMated
    } else {
        ClosedLoopMissionPhase::AbortedOrRetreated
    };

    // Hash EVERY receipt field of ClosedLoopOutcome for end-to-end Native <-> Wasm bit parity:
    hash = hash_byte(hash, mission_phase as u8);
    hash = hash_byte(hash, u8::from(contacted));
    hash = hash_byte(hash, u8::from(idss_precontact_passed));
    hash = hash_byte(hash, u8::from(corridor_ok));
    hash = hash_byte(hash, u8::from(free_drift_valid_at_contact));
    hash = hash_f64(hash, max_valve_fraction_at_contact);
    hash = hash_byte(hash, u8::from(all_valves_closed_at_contact));
    hash = hash_byte(hash, u8::from(abort_triggered));
    hash = hash_f64(hash, final_axial_separation_m);
    hash = hash_byte(hash, u8::from(hard_captured));
    hash = hash_byte(hash, final_capture_phase as u8);
    hash = hash_u64(hash, approach_end_tick);
    hash = hash_u64(hash, capture_ticks);
    hash = hash_f64(hash, contact_closing);
    hash = hash_f64(hash, contact_lat_off);
    hash = hash_f64(hash, contact_py_deg);
    hash = hash_f64(hash, contact_roll_deg);
    hash = hash_f64(hash, peak_pos_err);
    hash = hash_f64(hash, contact_pos_err);
    hash = hash_f64(hash, peak_att_err_deg);
    hash = hash_f64(hash, peak_pos_sigma);
    hash = hash_f64(hash, peak_hexapod_loads.compression_n);
    hash = hash_f64(hash, peak_hexapod_loads.tension_n);
    hash = hash_f64(hash, peak_hexapod_loads.shear_n);
    hash = hash_f64(hash, peak_hexapod_loads.bending_nm);
    hash = hash_f64(hash, peak_hexapod_loads.torsion_nm);
    hash = hash_byte(hash, u8::from(hexapod_idss_loads_ok));
    hash = hash_byte(hash, hard_hooks_engaged);
    hash = hash_f64(hash, seal_closure_load_n);
    hash = hash_f64(hash, total_prop_kg);
    hash = hash_f64(hash, peak_ida);
    hash = hash_u64(hash, ekf.lidar_updates);
    hash = hash_u64(hash, ekf.optical_updates);
    hash = hash_u64(hash, ekf.star_tracker_updates);
    hash = hash_u64(hash, sunlit_ticks);
    hash = hash_u64(hash, eclipse_ticks);

    ClosedLoopOutcome {
        mission_phase,
        contacted,
        idss_precontact_passed,
        corridor_ok,
        free_drift_entered: if contacted {
            free_drift_valid_at_contact
        } else {
            free_drift_entered
        },
        max_valve_fraction_at_contact,
        all_valves_closed_at_contact,
        abort_triggered,
        final_axial_separation_m,
        hard_captured,
        final_capture_phase,
        approach_ticks: approach_end_tick,
        capture_ticks,
        contact_closing_m_s: contact_closing,
        contact_lat_offset_m: contact_lat_off,
        contact_py_deg,
        contact_roll_deg,
        peak_pos_est_err_m: peak_pos_err,
        contact_pos_est_err_m: contact_pos_err,
        peak_att_est_err_deg: peak_att_err_deg,
        peak_pos_sigma_m: peak_pos_sigma,
        peak_hexapod_loads,
        hexapod_idss_loads_ok,
        hard_hooks_engaged,
        seal_closure_load_n,
        propellant_burned_kg: total_prop_kg,
        peak_ida_plume_force_n: peak_ida,
        lidar_updates: ekf.lidar_updates,
        optical_updates: ekf.optical_updates,
        star_tracker_updates: ekf.star_tracker_updates,
        sunlit_ticks,
        eclipse_ticks,
        state_hash: hash,
    }
}

/// Deterministic seeded Phase 5 end-to-end closed-loop flight returning the
/// chained whole-state FNV-1a hash for Native <-> `wasm32-unknown-unknown` parity.
///
/// - `seed == 101`: mid-approach single-jet failed-off Draco fault (`jet 4` @ `t = 15 s`).
/// - `seed == 202`: mid-approach 12 s DragonEye LIDAR blackout window (`[15 s, 27 s]`).
/// - `seed == 303`: close-range simultaneous LIDAR + Optical blackout (`[30 s, 120 s]`) triggering Safe Abort Retreat.
/// - All other seeds: nominal dispersed ES-EKF approach -> Free Drift -> Soft-Capture -> Hard-Mate.
pub fn scripted_closed_loop_run(seed: u64, max_approach_ticks: u64) -> u64 {
    let mut cfg = ClosedLoopConfig::nominal(seed, 8.0);
    cfg.max_approach_ticks = max_approach_ticks;
    if seed == 101 {
        cfg.midflight_failed_jet = Some(4);
        cfg.midflight_fail_time_s = 15.0;
    } else if seed == 202 {
        cfg.sensor_config.faults.lidar_dropout_window_s = Some((15.0, 27.0));
    } else if seed == 303 {
        cfg.sensor_config.faults.lidar_dropout_window_s = Some((30.0, 120.0));
        cfg.sensor_config.faults.optical_failed = true;
    }
    run_closed_loop_mission(&cfg).state_hash
}
