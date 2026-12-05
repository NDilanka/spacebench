//! Numbers of the C ABI for the crate's own types: tiers, encodings, teachers, outcomes,
//! interrupts and error details.

use spacebench_dock::{CommandError, FailureReason, InterruptReason, TerminalOutcome, Tier, Zone};
use spacebench_labels::OracleBudget;
use spacebench_text::{ActionEncoding, ActionParseError};

use crate::session::TeacherKind;
use crate::{
    SB_ENCODING_LADDER16, SB_ENCODING_TICKS, SB_ERR_PANIC, SB_TEACHER_BUDGET_ORACLE,
    SB_TEACHER_CLASSICAL, SB_TEACHER_COAST_RULE,
};

/// Status for an internal failure of a text renderer. The flights this library builds cannot
/// reach it, so the panic status stands in for it, and the report says so.
pub(crate) const INTERNAL: i32 = SB_ERR_PANIC;

/// Maps the C tier number `1` to `6` to a tier. Other numbers have no tier.
pub(crate) fn tier_from_code(code: u32) -> Option<Tier> {
    match code {
        1 => Some(Tier::Tier1),
        2 => Some(Tier::Tier2),
        3 => Some(Tier::Tier3),
        4 => Some(Tier::Tier4),
        5 => Some(Tier::Tier5),
        6 => Some(Tier::Tier6),
        _ => None,
    }
}

/// Maps `SB_ENCODING_TICKS` and `SB_ENCODING_LADDER16` to their encodings.
pub(crate) fn encoding_from_code(code: u32) -> Option<ActionEncoding> {
    match code {
        SB_ENCODING_TICKS => Some(ActionEncoding::Ticks),
        SB_ENCODING_LADDER16 => Some(ActionEncoding::Ladder16),
        _ => None,
    }
}

/// Maps a teacher number and its parameter to a checked teacher query.
///
/// The coast rule needs a multiplier of at least 1. The budget oracle needs a budget of at least
/// 100 percent, and both of its factors are `param / 100`, so `110` gives `1.10` exactly as the
/// default budget does.
pub(crate) fn teacher_from_code(teacher: u32, param: u32) -> Option<TeacherKind> {
    match teacher {
        SB_TEACHER_CLASSICAL => Some(TeacherKind::Classical),
        SB_TEACHER_COAST_RULE if param >= 1 => Some(TeacherKind::CoastRule { multiplier: param }),
        SB_TEACHER_BUDGET_ORACLE if param >= 100 => {
            let factor = f64::from(param) / 100.0;
            Some(TeacherKind::BudgetOracle(OracleBudget {
                impulse_factor: factor,
                time_factor: factor,
            }))
        }
        _ => None,
    }
}

/// The terminal outcome code of `SbMetrics.outcome`: 0 in flight, then the outcomes in order.
pub(crate) fn outcome_code(outcome: Option<TerminalOutcome>) -> i32 {
    match outcome {
        None => 0,
        Some(TerminalOutcome::Docked) => 1,
        Some(TerminalOutcome::Failed(FailureReason::ContactOutOfLimits)) => 2,
        Some(TerminalOutcome::Failed(FailureReason::HullCollision)) => 3,
        Some(TerminalOutcome::Failed(FailureReason::CorridorBreach)) => 4,
        Some(TerminalOutcome::Failed(FailureReason::FuelExhausted)) => 5,
        Some(TerminalOutcome::Failed(FailureReason::Timeout)) => 6,
    }
}

/// The zone index of `SbTurn.interrupt_arg`: 0 outer approach to 3 terminal.
fn zone_code(zone: Zone) -> i32 {
    match zone {
        Zone::OuterApproach => 0,
        Zone::KeepOutCorridor => 1,
        Zone::NearField => 2,
        Zone::Terminal => 3,
    }
}

/// The interrupt code and its argument of `SbTurn`.
pub(crate) fn interrupt_code(reason: InterruptReason) -> (i32, i32) {
    match reason {
        InterruptReason::Completed => (0, 0),
        InterruptReason::Terminal(outcome) => (1, outcome_code(Some(outcome))),
        InterruptReason::HoldAcquired(hold) => (2, i32::from(hold)),
        InterruptReason::ZoneChanged(zone) => (3, zone_code(zone)),
        InterruptReason::ActuatorAlarm => (4, 0),
        InterruptReason::LowImpulse => (5, 0),
    }
}

/// The `SbTurn.detail` number of a parse error, in declaration order from 1.
pub(crate) fn parse_detail(err: &ActionParseError) -> i32 {
    match err {
        ActionParseError::Empty => 1,
        ActionParseError::UnknownKeyword => 2,
        ActionParseError::MissingPulse => 3,
        ActionParseError::BadPulse => 4,
        ActionParseError::BadJet => 5,
        ActionParseError::DuplicateJet { .. } => 6,
        ActionParseError::BadTicks => 7,
        ActionParseError::ZeroPulse { .. } => 8,
        ActionParseError::MissingCoast => 9,
        ActionParseError::TrailingText => 10,
        ActionParseError::PulseOffLadder { .. } => 11,
        ActionParseError::CoastOffLadder { .. } => 12,
    }
}

/// The `SbTurn.detail` number of a command error, in declaration order from 1.
pub(crate) fn command_detail(err: &CommandError) -> i32 {
    match err {
        CommandError::ZeroDuration => 1,
        CommandError::PulseBelowMinimum { .. } => 2,
        CommandError::DurationOverflow => 3,
        CommandError::ExceedsTurnCap { .. } => 4,
        CommandError::EpisodeAlreadyEnded => 5,
    }
}
