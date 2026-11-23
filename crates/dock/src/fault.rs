//! Actuator fault schedules and constructive 6-DOF controllability certificate
//! for the 16-thruster placeholder layout (`PLACEHOLDER_THRUSTERS`).

use crate::actuation::NUM_THRUSTERS;
use crate::scenario::Tier;
use spacebench_core::Thruster;

/// Maximum number of discrete fault events in one episode.
pub const MAX_SCHEDULED_FAULTS: usize = 4;

/// Validation error for an explicit [`FaultSchedule`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultScheduleError {
    /// `count > MAX_SCHEDULED_FAULTS`.
    CountOutOfRange,
    /// An entry inside `entries[..count]` was `None`, or outside was `Some`.
    MalformedSlots,
    /// A scheduled fault referenced a thruster index `>= 16`.
    JetOutOfRange { index: usize, jet: u8 },
    /// Entries were not ordered by non-decreasing `trigger_tick`.
    UnsortedTicks { index: usize },
    /// Two entries targeted the same thruster (duplicate or conflicting mode).
    DuplicateJet { jet: u8 },
    /// A schedule prefix violated the 6-DOF controllability certificate.
    UncontrollablePrefix { prefix_len: usize },
}

/// Physical thruster fault mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    /// Thruster fires continuously on every tick, including during coasts.
    StuckOn { jet: u8 },
    /// Thruster produces zero thrust regardless of pilot command.
    FailedOff { jet: u8 },
}

/// One fault event taking effect from `trigger_tick` onward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduledFault {
    /// First simulation tick at which the fault is active.
    pub trigger_tick: u64,
    /// Fault mode and thruster index `0..16`.
    pub kind: FaultKind,
}

/// Fixed-size schedule of actuator faults owned by the referee.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaultSchedule {
    /// Number of populated entries in `entries[..count]`.
    pub count: usize,
    /// Fault entries ordered by non-decreasing `trigger_tick`.
    pub entries: [Option<ScheduledFault>; MAX_SCHEDULED_FAULTS],
}

/// Active physical fault bitmasks at a given tick.
///
/// Invariant: `failed_off_mask & stuck_on_mask == 0`, and only bits `0..16`
/// may be set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaultState {
    /// Bit `i` set means thruster `i` cannot fire.
    pub failed_off_mask: u32,
    /// Bit `i` set means thruster `i` fires continuously every tick.
    pub stuck_on_mask: u32,
}

/// Generates a certified fault schedule for `tier` using the fault RNG domain.
///
/// - Tiers 1, 2, 3, 6: empty schedule.
/// - Tier 4: one persistent `StuckOn` jet active from tick 0.
/// - Tier 5: 2 or 3 `FailedOff` jets triggered at tick-scheduled times
///   calibrated to reference-flight mid-approach timing (not phase-triggered),
///   confined to at most one axial opposite-pair and one tangential
///   opposite-pair so full signed 6-DOF steering authority is preserved.
pub fn generate_faults(tier: Tier, rng: &mut u64) -> FaultSchedule {
    let _ = (tier, rng);
    todo!("order 2.3: implement generate_faults")
}

/// Evaluates the active physical [`FaultState`] at `tick` over a validated
/// [`FaultSchedule`].
pub fn active_faults_at(schedule: &FaultSchedule, tick: u64) -> FaultState {
    let _ = (schedule, tick);
    todo!("order 2.3: implement active_faults_at")
}

/// Verifies the structural validity of `schedule` and checks that every
/// schedule prefix satisfies [`is_realized_controllable`] on `thrusters`.
pub fn validate_fault_schedule(
    schedule: &FaultSchedule,
    thrusters: &[Thruster; NUM_THRUSTERS],
) -> Result<(), FaultScheduleError> {
    let _ = (schedule, thrusters);
    todo!("order 2.3: implement validate_fault_schedule")
}

/// Verifies the constructive nominal topology certificate for `state` on
/// `PLACEHOLDER_THRUSTERS`:
///
/// - `failed_off_mask` and `stuck_on_mask` are disjoint and within bits `0..16`.
/// - For every stuck-on jet, its co-located pod opposite is healthy (not failed-off).
/// - After reserving any stuck-on opposite pairs for nominal cancellation, at
///   least three axial opposite-pairs and three tangential opposite-pairs
///   remain intact, guaranteeing signed authority on all six wrench axes.
pub fn is_certified_controllable(state: &FaultState) -> bool {
    let _ = state;
    todo!("order 2.3: implement is_certified_controllable")
}

/// Verifies that the **realized** (possibly perturbed) thruster layout retains
/// a jointly reachable 6-dimensional neighborhood around zero wrench after
/// accounting for any active stuck-on jet(s):
///
/// - [`is_certified_controllable(state)`] holds, selecting 3 intact unreserved
///   axial opposite-pairs and 3 intact unreserved tangential opposite-pairs
///   (6 opposite-pairs `(p_i, q_i)`).
/// - Let `w_0` be the realized wrench of all active stuck-on jets plus their
///   co-located opposites (duty `1.0`), `w_mid = w_0 + sum_i 0.5 * (w_{p_i} + w_{q_i})`,
///   and `A` be the `6 x 6` matrix with columns `0.5 * (w_{p_i} - w_{q_i})`.
/// - The `6 x 6` system `A * delta = target - w_mid` is non-singular and
///   satisfies `||delta||_inf <= 1.0` (so `u_{p_i} = 0.5 + 0.5 * delta_i` and
///   `u_{q_i} = 0.5 - 0.5 * delta_i` lie in `[0, 1]`) for all 12 canonical
///   pure-axis targets `+/- REALIZED_FORCE_MARGIN_N * e_k` (`k = 0..3`) and
///   `+/- REALIZED_TORQUE_MARGIN_N_M * e_k` (`k = 3..6`). By convexity this
///   certifies the entire 6-DOF cross-polytope around `0` is jointly reachable.
pub fn is_realized_controllable(
    thrusters: &[Thruster; NUM_THRUSTERS],
    state: &FaultState,
) -> bool {
    let _ = (thrusters, state);
    todo!("order 2.3: implement is_realized_controllable")
}

/// Minimum required net positive and negative force authority per body axis
/// (N) on realized perturbed thrusters after cancelling any stuck-on jet.
pub const REALIZED_FORCE_MARGIN_N: f64 = 100.0;

/// Minimum required net positive and negative torque authority per body axis
/// (N m) on realized perturbed thrusters after cancelling any stuck-on jet.
pub const REALIZED_TORQUE_MARGIN_N_M: f64 = 100.0;
