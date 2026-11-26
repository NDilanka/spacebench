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
    let mut max_on: u32 = 0;
    for (jet, &ticks) in cmd.on_ticks.iter().enumerate() {
        if ticks > 0 && ticks < min_pulse_ticks {
            return Err(CommandError::PulseBelowMinimum {
                jet: jet as u8,
                ticks,
            });
        }
        if ticks > max_on {
            max_on = ticks;
        }
    }
    let Some(total_ticks) = max_on.checked_add(cmd.coast_ticks) else {
        return Err(CommandError::DurationOverflow);
    };
    if total_ticks == 0 {
        return Err(CommandError::ZeroDuration);
    }
    if total_ticks > max_turn_ticks {
        return Err(CommandError::ExceedsTurnCap {
            total_ticks,
            cap_ticks: max_turn_ticks,
        });
    }
    Ok(total_ticks)
}

/// Returns the 16-bit requested firing mask at tick offset `offset_tick`
/// within the current turn (`bit i = 1` iff `offset_tick < cmd.on_ticks[i]`).
pub fn requested_mask_at(cmd: &Command, offset_tick: u32) -> u32 {
    let mut mask: u32 = 0;
    for (i, &ticks) in cmd.on_ticks.iter().enumerate() {
        if offset_tick < ticks {
            mask |= 1_u32 << i;
        }
    }
    mask
}

/// Applies physical actuator faults to a requested mask:
/// `(requested_mask & !faults.failed_off_mask) | faults.stuck_on_mask`.
/// A stuck-on thruster fires on every tick, including during coasts.
pub fn apply_faults(requested_mask: u32, faults: &FaultState) -> u32 {
    let valid_bits = (1_u32 << NUM_THRUSTERS) - 1;
    ((requested_mask & !faults.failed_off_mask) | faults.stuck_on_mask) & valid_bits
}

/// Computes actual delivered impulse (N s) over one tick of duration `dt` for
/// all thrusters active in `actual_mask`, charging both steering and any
/// stuck-on / counterburn jets.
pub fn tick_impulse_n_s(thrusters: &[Thruster; NUM_THRUSTERS], actual_mask: u32, dt: f64) -> f64 {
    let mut total = 0.0_f64;
    for (i, t) in thrusters.iter().enumerate() {
        if ((actual_mask >> i) & 1) != 0 {
            total += t.force * dt;
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacebench_core::{DT, PLACEHOLDER_THRUSTERS};

    #[test]
    fn validate_command_respects_frozen_error_precedence() {
        // PulseBelowMinimum beats DurationOverflow and ExceedsTurnCap.
        let mut cmd = Command {
            on_ticks: [0; NUM_THRUSTERS],
            coast_ticks: u32::MAX,
        };
        cmd.on_ticks[3] = 2;
        cmd.on_ticks[5] = 1;
        assert_eq!(
            validate_command(&cmd, MIN_PULSE_TICKS, PROVISIONAL_MAX_TURN_TICKS),
            Err(CommandError::PulseBelowMinimum { jet: 3, ticks: 2 })
        );

        let cmd_zero = Command::default();
        assert_eq!(
            validate_command(&cmd_zero, MIN_PULSE_TICKS, PROVISIONAL_MAX_TURN_TICKS),
            Err(CommandError::ZeroDuration)
        );
    }

    #[test]
    fn apply_faults_fires_stuck_on_during_coast_and_blocks_failed_off() {
        let faults = FaultState {
            failed_off_mask: 1 << 2,
            stuck_on_mask: 1 << 9,
        };
        assert_eq!(apply_faults((1 << 2) | (1 << 0), &faults), (1 << 0) | (1 << 9));
        assert_eq!(apply_faults(0, &faults), 1 << 9);
        assert!((tick_impulse_n_s(&PLACEHOLDER_THRUSTERS, 1 << 9, DT) - 2.0).abs() < 1e-12);
    }
}
