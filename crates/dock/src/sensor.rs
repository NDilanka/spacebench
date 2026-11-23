//! Fixed-cadence (`10 Hz`) cached, quantized pilot display and Madonna et al.
//! (2025, Tables 3 & 4) range-dependent navigation sensor model.
//!
//! Both the classical reference pilot and future LLM text pilots consume the
//! exact same quantized [`PilotDisplay`] fields.
//!
//! # Channel Provenance
//!
//! - **Lidar range & lateral offset (`range_m`, `lateral_offset_d_m`):**
//!   true relative ring coordinates on idealised Tiers 1–2; perturbed by
//!   Madonna et al. Tables 3 & 4 range-dependent Gaussian noise on Tiers 3–6,
//!   quantized to `pos_m_quantum`.
//! - **Relative velocity (`closing_speed_m_s`, `lateral_velocity_d_m_s`):**
//!   quantized true ring velocity on Tiers 1–2; causal alpha-beta navigation
//!   filter driven strictly by noisy lidar position samples on Tiers 3–6.
//!   At tick 0 on noisy tiers, the filter initializes position from the first
//!   noisy sample and velocity to `[0.0, 0.0, 0.0]`; finite-difference velocity
//!   updates begin at the second sensor sample (`tick = sensor_period_ticks`).
//! - **Relative attitude (`roll_deg`, `pitch_deg`, `yaw_deg`):**
//!   intrinsic 3-2-1 Euler angles from `R_rel`, noise-free on Tiers 1–2 and
//!   perturbed by `MADONNA_ATTITUDE_SIGMA_DEG` per axis on Tiers 3–6,
//!   quantized to `angle_deg_quantum`.
//! - **Relative angular rate (`rel_rate_body_deg_s`):**
//!   quantized true `omega_rel_body` on Tiers 1–2; causal nav filter estimate
//!   from noisy relative attitude samples on Tiers 3–6 (initialized to zero at
//!   tick 0, updated from `tick = sensor_period_ticks` onward).
//! - **Onboard gyro (`body_gyro_deg_s`):**
//!   chaser inertial angular rate `omega_B` in body frame; noise-free on
//!   Tiers 1–2 and perturbed by `PROVISIONAL_GYRO_SIGMA_DEG_S` per axis on
//!   Tiers 3–6, quantized to `rate_deg_s_quantum`.
//! - **Measured Hill basis (`hill_basis_in_body`):**
//!   `Some` when `orbital_dynamics` is active (Tier 6), `None` otherwise.
//!   Provides measured unit `e_R` and `e_N` in chaser body coordinates
//!   (perturbed by `MADONNA_ATTITUDE_SIGMA_DEG` small-angle rotation on noisy
//!   tiers, re-orthonormalized, and quantized to `unit_vec_quantum`), so
//!   `e_T = e_N x e_R` is recoverable and `gyro - rel_rate - n * e_N`
//!   estimates target tumble rate without revealing the true tumble axis.
//! - **Corridor margin (`measured_corridor_margin_m`):**
//!   computed strictly from measured range/lateral offset, never raw truth.
//! - **Observable actuator alarm (`actuator_alarm`):**
//!   computed strictly from measured gyro rate changes versus nominal expected
//!   angular impulse from the pilot's `requested_mask`, debounced across
//!   consecutive sensor ticks. Never reads `actual_mask`, `FaultState`, or
//!   `FaultSchedule`.
//! - **Public referee metadata:**
//!   `tick`, `remaining_impulse_n_s`, `holds_completed`, `zone`,
//!   `last_turn_ticks`, and `last_interrupt` are truth-derived public referee
//!   announcements, always current on [`PilotDisplay`] even when
//!   `measurement_tick < tick`.

use crate::events::{InterruptReason, Zone};
use crate::orbit::{HillFrame, TargetPose};
use crate::scenario::PublicBrief;
use spacebench_core::{State, Vec3};

/// Madonna et al. Table 3 lateral lidar noise intercept `a_perp` (m).
pub const MADONNA_LATERAL_A_M: f64 = 0.000_750_2;

/// Madonna et al. Table 3 lateral lidar noise slope `b_perp` (dimensionless).
pub const MADONNA_LATERAL_B: f64 = 0.000_509_5;

/// Madonna et al. Table 3 line-of-sight lidar noise intercept `a_los` (m).
pub const MADONNA_LOS_A_M: f64 = -0.033_52;

/// Madonna et al. Table 3 line-of-sight lidar noise coefficient `b_los` (m).
pub const MADONNA_LOS_B_M: f64 = 0.038_58;

/// Madonna et al. Table 3 line-of-sight power exponent.
pub const MADONNA_LOS_EXP: f64 = 0.24;

/// Explicit benchmark range floor `R_eff = max(R, 1.0 m)` because Madonna's
/// LOS power fit becomes negative below `0.557 m`. Gives near-contact floors
/// of `1.260 mm` lateral and `5.060 mm` LOS.
pub const MADONNA_MIN_RANGE_FLOOR_M: f64 = 1.0;

/// Madonna et al. Table 3/4 per-axis 3-2-1 attitude noise `1 sigma` (deg).
pub const MADONNA_ATTITUDE_SIGMA_DEG: f64 = 0.17;

/// PROVISIONAL onboard gyro per-axis noise `1 sigma` on noisy tiers (deg/s).
pub const PROVISIONAL_GYRO_SIGMA_DEG_S: f64 = 0.01;

/// Fixed sensor sampling period in simulation ticks (`20 * 0.005 s = 0.1 s`, 10 Hz).
pub const SENSOR_PERIOD_TICKS: u32 = 20;

/// Quantization step sizes applied to [`PilotDisplay`] values so the classical
/// pilot and textual LLM display see identical rounded numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayPrecision {
    /// Position / range / corridor margin quantum (m).
    pub pos_m_quantum: f64,
    /// Velocity quantum (m/s).
    pub vel_m_s_quantum: f64,
    /// Angle quantum (deg).
    pub angle_deg_quantum: f64,
    /// Angular rate quantum (deg/s).
    pub rate_deg_s_quantum: f64,
    /// Unit direction component quantum (dimensionless).
    pub unit_vec_quantum: f64,
    /// Remaining impulse quantum (N s).
    pub impulse_n_s_quantum: f64,
}

/// Default quantized display precision shared by all pilots.
pub const DEFAULT_DISPLAY_PRECISION: DisplayPrecision = DisplayPrecision {
    pos_m_quantum: 1e-4,
    vel_m_s_quantum: 1e-4,
    angle_deg_quantum: 1e-3,
    rate_deg_s_quantum: 1e-3,
    unit_vec_quantum: 1e-4,
    impulse_n_s_quantum: 1.0,
};

/// Measured circular-orbit Hill frame basis expressed in chaser body
/// coordinates (`e_T = e_N x e_R`). Present on Tier 6 (`orbital_dynamics == true`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HillBasisBody {
    /// Measured radial-out unit vector `e_R` in chaser body frame.
    pub e_r_body: Vec3,
    /// Measured orbit-normal unit vector `e_N` in chaser body frame.
    pub e_n_body: Vec3,
}

/// Cached navigation measurements captured on the fixed [`SENSOR_PERIOD_TICKS`]
/// cadence (including tick 0), separate from live public turn metadata.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CachedNavMeasurement {
    /// Tick at which these sensor measurements were captured.
    pub measurement_tick: u64,
    /// Whether navigation measurements are valid.
    pub valid: bool,
    /// Measured axial ring range `-d_ring_d[0]` (m).
    pub range_m: f64,
    /// Measured lateral ring offset `[d_y, d_z]` in docking frame `D` (m).
    pub lateral_offset_d_m: [f64; 2],
    /// Measured closing speed `+u_ring_d[0]` (m/s).
    pub closing_speed_m_s: f64,
    /// Measured lateral ring velocity `[u_y, u_z]` in `D` (m/s).
    pub lateral_velocity_d_m_s: [f64; 2],
    /// Measured relative 3-2-1 roll angle (deg).
    pub roll_deg: f64,
    /// Measured relative 3-2-1 pitch angle (deg).
    pub pitch_deg: f64,
    /// Measured relative 3-2-1 yaw angle (deg).
    pub yaw_deg: f64,
    /// Measured relative angular rate in body frame (deg/s).
    pub rel_rate_body_deg_s: Vec3,
    /// Measured chaser body angular rate relative to `I` from onboard gyro (deg/s).
    pub body_gyro_deg_s: Vec3,
    /// Measured Hill basis `(e_R, e_N)` in chaser body frame when orbital dynamics are active.
    pub hill_basis_in_body: Option<HillBasisBody>,
    /// Corridor margin (m) computed strictly from measured position.
    pub measured_corridor_margin_m: f64,
    /// Debounced observable actuator-response mismatch alarm (never leaks jet ID).
    pub actuator_alarm: bool,
}

/// Live public referee metadata combined with [`CachedNavMeasurement`] to form
/// a [`PilotDisplay`]. Always reflects the current tick and previous turn even
/// when `measurement_tick < tick`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayMetadata {
    /// Current simulation tick.
    pub tick: u64,
    /// Remaining impulse budget (N s), quantized in [`build_display`].
    pub remaining_impulse_n_s: f64,
    /// Public hold-point settled flags for `[250 m, 30 m, 10 m]`.
    pub holds_completed: [bool; 3],
    /// Current public approach zone classification.
    pub zone: Zone,
    /// Elapsed simulation ticks executed during the previous turn.
    pub last_turn_ticks: u32,
    /// Reason the previous turn ended.
    pub last_interrupt: InterruptReason,
}

/// The sole observation given to any pilot (classical or LLM).
///
/// Every floating-point field is quantized to [`DisplayPrecision`]. Navigation
/// channels update strictly on the fixed [`SENSOR_PERIOD_TICKS`] cadence
/// (including tick 0) regardless of how many times `Episode::observe(&self)` is
/// called, while `tick` and public turn metadata are always current.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PilotDisplay {
    /// Current simulation tick.
    pub tick: u64,
    /// Tick at which the navigation measurements were captured (`<= tick`).
    pub measurement_tick: u64,
    /// `true` on noise-free Tiers 1 and 2, explicitly labelled idealised.
    pub idealised: bool,
    /// Whether navigation measurements are valid.
    pub valid: bool,
    /// Measured axial ring range `-d_ring_d[0]` (m).
    pub range_m: f64,
    /// Measured lateral ring offset `[d_y, d_z]` in docking frame `D` (m).
    pub lateral_offset_d_m: [f64; 2],
    /// Measured closing speed `+u_ring_d[0]` (m/s), from causal nav filter on noisy tiers.
    pub closing_speed_m_s: f64,
    /// Measured lateral ring velocity `[u_y, u_z]` in `D` (m/s).
    pub lateral_velocity_d_m_s: [f64; 2],
    /// Measured relative 3-2-1 roll angle (deg).
    pub roll_deg: f64,
    /// Measured relative 3-2-1 pitch angle (deg).
    pub pitch_deg: f64,
    /// Measured relative 3-2-1 yaw angle (deg).
    pub yaw_deg: f64,
    /// Measured relative angular rate in body frame (deg/s).
    pub rel_rate_body_deg_s: Vec3,
    /// Measured chaser body angular rate relative to `I` from onboard gyro (deg/s).
    pub body_gyro_deg_s: Vec3,
    /// Measured Hill basis `(e_R, e_N)` in chaser body frame when orbital
    /// dynamics are active (`Some` on Tier 6, `None` otherwise).
    pub hill_basis_in_body: Option<HillBasisBody>,
    /// Indicated remaining impulse budget (N s) [public referee metadata].
    pub remaining_impulse_n_s: f64,
    /// Hold-point settled flags for `[250 m, 30 m, 10 m]` [public referee metadata].
    pub holds_completed: [bool; 3],
    /// Current approach zone classification [public referee metadata].
    pub zone: Zone,
    /// Corridor margin (m) computed from measured position (never raw truth).
    pub measured_corridor_margin_m: f64,
    /// Elapsed simulation ticks executed during the previous turn [public referee metadata].
    pub last_turn_ticks: u32,
    /// Reason the previous turn ended [public referee metadata].
    pub last_interrupt: InterruptReason,
    /// Debounced observable actuator-response mismatch alarm (never leaks jet ID).
    pub actuator_alarm: bool,
}

/// Referee-owned sensor RNG, cached navigation measurements, and causal
/// navigation filter state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SensorState {
    /// Deterministic SplitMix64 state for the sensor domain.
    pub rng: u64,
    /// Cached navigation measurements from the latest scheduled sensor sample.
    pub cached_nav: CachedNavMeasurement,
    /// Causal nav filter estimated ring displacement `d` in `D` (m).
    pub nav_d_m: Vec3,
    /// Causal nav filter estimated ring velocity `u` in `D` (m/s).
    pub nav_u_m_s: Vec3,
    /// Causal nav filter estimated 3-2-1 Euler angles `[roll, pitch, yaw]` (deg).
    pub nav_euler_deg: [f64; 3],
    /// Causal nav filter estimated relative body rates (deg/s).
    pub nav_rel_rate_deg_s: Vec3,
    /// Whether the causal nav filter has received its initial tick-0 sample.
    pub nav_initialized: bool,
    /// Previous measured body gyro vector (rad/s) for observable mismatch detection.
    pub prev_gyro_rad_s: Vec3,
    /// Nominal expected body angular-rate change (rad/s) accumulated strictly
    /// from the pilot's `requested_mask` and nominal inertia since the last sensor sample.
    pub expected_delta_omega_rad_s: Vec3,
    /// Consecutive mismatch sensor updates for debouncing `actuator_alarm`.
    pub actuator_mismatch_streak: u32,
}

impl SensorState {
    /// Creates an uninitialized [`SensorState`] seeded with `sensor_seed`.
    pub fn new(sensor_seed: u64) -> Self {
        let _ = sensor_seed;
        todo!("order 2.3: implement SensorState::new")
    }
}

/// Bundled inputs passed by the referee into [`update_sensors`] on each
/// scheduled sensor cadence tick (including tick 0).
#[derive(Clone, Copy, Debug)]
pub struct SensorSampleInput<'a> {
    pub brief: &'a PublicBrief,
    pub truth_state: &'a State,
    pub target_pose: &'a TargetPose,
    /// Instantaneous Hill frame when `brief.orbital_dynamics` is true.
    pub hill_frame: Option<&'a HillFrame>,
}

/// Computes Madonna et al. Tables 3 & 4 `(sigma_perp_m, sigma_parallel_m)` at
/// `range_m` with `R_eff = max(range_m, MADONNA_MIN_RANGE_FLOOR_M)` via `libm::pow`.
pub fn lidar_sigmas_m(range_m: f64) -> (f64, f64) {
    let _ = range_m;
    todo!("order 2.3: implement lidar_sigmas_m")
}

/// Quantizes `value` to the nearest integer multiple of positive `quantum`
/// using `libm::round`, turning `-0.0` into `+0.0`.
pub fn quantize(value: f64, quantum: f64) -> f64 {
    let _ = (value, quantum);
    todo!("order 2.3: implement quantize")
}

/// Accumulates one tick's nominal expected body angular-rate change (rad/s)
/// strictly from the pilot's `requested_mask`, nominal thrusters, and nominal
/// inertia (never from realized faults or `actual_mask`) so the debounced
/// observable actuator alarm stays strictly measurement-driven.
pub fn accumulate_expected_rate_change(
    sensor: &mut SensorState,
    brief: &PublicBrief,
    requested_mask: u32,
    dt: f64,
) {
    let _ = (sensor, brief, requested_mask, dt);
    todo!("order 2.3: implement accumulate_expected_rate_change")
}

/// Updates `sensor.cached_nav`, causal navigation filter, and observable
/// actuator alarm at a scheduled sensor cadence tick (`truth_state.tick == 0`
/// or `truth_state.tick % brief.sensor_period_ticks as u64 == 0`).
///
/// Resets `sensor.expected_delta_omega_rad_s` to `[0.0; 3]` after updating the
/// mismatch detector.
pub fn update_sensors(sensor: &mut SensorState, input: &SensorSampleInput<'_>) {
    let _ = (sensor, input);
    todo!("order 2.3: implement update_sensors")
}

/// Pure read assembling a [`PilotDisplay`] from cached navigation measurements
/// and live public turn metadata without touching sensor RNG or filter state.
pub fn build_display(
    sensor: &SensorState,
    brief: &PublicBrief,
    meta: &DisplayMetadata,
) -> PilotDisplay {
    let _ = (sensor, brief, meta);
    todo!("order 2.3: implement build_display")
}
