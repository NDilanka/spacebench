//! Discrete pulse-and-coast command validation, per-tick physical fault
//! application, and actual impulse accounting (`N s`).

use crate::fault::FaultState;
use spacebench_core::Thruster;

/// Number of physical thrusters in the placeholder Dragon-class layout.
pub const NUM_THRUSTERS: usize = 16;

/// Minimum non-zero pulse width in ticks (`0.035 s` at `DT = 0.005 s`, `DESIGN.md` section 4.4).
pub const MIN_PULSE_TICKS: u32 = 7;

/// PROVISIONAL maximum turn duration in ticks (`20 s` at `DT = 0.005 s`).
/// Stays tunable for the Build Step 3 pilot.
pub const PROVISIONAL_MAX_TURN_TICKS: u32 = 4_000;

/// One discrete pilot turn: simultaneous onset with independent per-thruster
/// pulse widths followed by an optional coast.
///
/// For each jet `i`: `on_ticks[i]` must be `0` (off) or `>= min_pulse_ticks`.
/// `coast_ticks == 0` is explicitly legal so a pilot can sustain a counterburn
/// against a persistent stuck-on thruster while steering in the same turn.
/// Total turn duration is `max(on_ticks) + coast_ticks`, which must be
/// strictly positive and at most `max_turn_ticks`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Command {
    /// Pulse duration in ticks for each thruster `0..16` (starting at turn offset 0).
    pub on_ticks: [u32; NUM_THRUSTERS],
    /// Coast ticks executed after `max(on_ticks)` completes.
    pub coast_ticks: u32,
}

/// Reason a [`Command`] was rejected without advancing simulation time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// `max(on_ticks) + coast_ticks == 0`.
    ZeroDuration,
    /// A thruster pulse width was strictly between `0` and `min_pulse_ticks`.
    PulseBelowMinimum { jet: u8, ticks: u32 },
    /// `max(on_ticks) + coast_ticks` overflowed `u32`.
    DurationOverflow,
    /// Total turn ticks exceeded `max_turn_ticks`.
    ExceedsTurnCap { total_ticks: u32, cap_ticks: u32 },
    /// Episode already reached a [`crate::events::TerminalOutcome`].
    EpisodeAlreadyEnded,
}

/// Validates `cmd` against minimum pulse width, overflow, non-zero duration,
/// and turn cap, returning the total commanded turn duration in ticks.
///
/// Frozen error precedence when multiple checks fail:
/// 1. [`CommandError::PulseBelowMinimum`] for the lowest thruster index `jet`
///    in `0..16` with `0 < on_ticks[jet] < min_pulse_ticks`.
/// 2. [`CommandError::DurationOverflow`] if `max(on_ticks).checked_add(coast_ticks)`
///    overflows `u32`.
/// 3. [`CommandError::ZeroDuration`] if `total_ticks == 0`.
/// 4. [`CommandError::ExceedsTurnCap`] if `total_ticks > max_turn_ticks`.
///
/// Note: [`CommandError::EpisodeAlreadyEnded`] is checked first by
/// [`crate::episode::Episode::step_turn`] before calling `validate_command`.
pub fn validate_command(
    cmd: &Command,
    min_pulse_ticks: u32,
    max_turn_ticks: u32,
) -> Result<u32, CommandError> {
    let _ = (cmd, min_pulse_ticks, max_turn_ticks);
    todo!("order 2.4: implement validate_command")
}

/// Returns the 16-bit requested firing mask at tick offset `offset_tick`
/// within the current turn (`bit i = 1` iff `offset_tick < cmd.on_ticks[i]`).
pub fn requested_mask_at(cmd: &Command, offset_tick: u32) -> u32 {
    let _ = (cmd, offset_tick);
    todo!("order 2.4: implement requested_mask_at")
}

/// Applies physical actuator faults to a requested mask:
/// `(requested_mask & !faults.failed_off_mask) | faults.stuck_on_mask`.
/// A stuck-on thruster fires on every tick, including during coasts.
pub fn apply_faults(requested_mask: u32, faults: &FaultState) -> u32 {
    let _ = (requested_mask, faults);
    todo!("order 2.4: implement apply_faults")
}

/// Computes actual delivered impulse (N s) over one tick of duration `dt` for
/// all thrusters active in `actual_mask`, charging both steering and any
/// stuck-on / counterburn jets.
pub fn tick_impulse_n_s(thrusters: &[Thruster; NUM_THRUSTERS], actual_mask: u32, dt: f64) -> f64 {
    let _ = (thrusters, actual_mask, dt);
    todo!("order 2.4: implement tick_impulse_n_s")
}
