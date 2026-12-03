//! Action text, version 1: one line per turn, with its grammar, parser, renderer, and the nearest
//! legal `Ladder16` command.
//!
//! Grammar. `SP` is one or more spaces or tabs, and counts as one separator. Leading and trailing
//! ASCII whitespace is ignored. Anything else is an error, and an error is never read as a coast.
//!
//! ```text
//! action  := "coast" SP ticks
//!          | "fire" SP pulse (SP pulse)* SP "coast" SP ticks
//! pulse   := jet ":" ticks
//! jet     := "0" .. "15"
//! ticks   := unsigned decimal integer, no sign, no leading zeros, fits u32
//! ```
//!
//! A jet appears at most once in a command. A pulse has at least one tick. Pulses may come in any
//! order when parsed, and rendering writes them in ascending jet order.

use spacebench_dock::{Command, CommandError};

/// Which tick values an action may use. Both encodings share one grammar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionEncoding {
    /// Any tick count that the simulator's own checks accept.
    Ticks = 0,
    /// Pulse widths from [`ON_LADDER16`] and coasts from [`COAST_LADDER16`] only.
    Ladder16 = 1,
}

/// Legal non-zero pulse widths in ticks under [`ActionEncoding::Ladder16`], ascending.
pub const ON_LADDER16: [u32; 16] = [
    7, 9, 12, 16, 22, 29, 38, 50, 67, 88, 117, 155, 206, 273, 362, 480,
];

/// Legal coast lengths in ticks under [`ActionEncoding::Ladder16`], ascending. `0` is legal.
pub const COAST_LADDER16: [u32; 16] = [
    0, 3, 5, 8, 14, 23, 39, 66, 110, 183, 306, 512, 856, 1431, 2392, 4000,
];

/// Why action text was refused.
///
/// Precedence: the variant reported is the first one that applies while reading the text left to
/// right. A ladder error is reported only when the syntax is otherwise valid. The numbering that
/// `SB_ERR_ACTION_PARSE` uses in `crates/ffi` is this declaration order, starting at `1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionParseError {
    /// No token remains after trimming ASCII whitespace.
    Empty,
    /// The first token is neither `coast` nor `fire`.
    UnknownKeyword,
    /// `fire` with no pulse before the coast keyword, or with no pulse at all.
    MissingPulse,
    /// A pulse token is not of the form `jet:ticks`.
    BadPulse,
    /// A jet is not one of the canonical decimal strings `"0"` to `"15"`.
    BadJet,
    /// The same jet appears in two pulses.
    DuplicateJet {
        /// The jet that appears more than once.
        jet: u8,
    },
    /// A tick count is not an unsigned decimal integer in canonical form that fits `u32`. A
    /// missing tick count after `coast` is reported here too.
    BadTicks,
    /// A pulse has zero ticks.
    ZeroPulse {
        /// The jet whose pulse is zero.
        jet: u8,
    },
    /// `fire` has pulses but no `coast` keyword after them.
    MissingCoast,
    /// Text remains after the coast tick count.
    TrailingText,
    /// A pulse width is not in [`ON_LADDER16`]. Reported only under `Ladder16`.
    PulseOffLadder {
        /// The jet whose pulse is off the ladder.
        jet: u8,
        /// The off-ladder pulse width in ticks.
        ticks: u32,
    },
    /// The coast is not in [`COAST_LADDER16`]. Reported only under `Ladder16`.
    CoastOffLadder {
        /// The off-ladder coast in ticks.
        ticks: u32,
    },
}

/// Why a command cannot be written as action text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionRenderError {
    /// The output sink returned an error.
    Fmt,
    /// A pulse or the coast is not on the ladder of the chosen encoding.
    NotOnLadder {
        /// The jet whose pulse is off the ladder, or `None` when the coast is off the ladder.
        jet: Option<u8>,
        /// The off-ladder value in ticks.
        ticks: u32,
    },
}

/// Writes `cmd` as one line of action text in `encoding`, with no trailing newline.
///
/// The form is `coast N` when no jet fires. Otherwise it is `fire J:N ... coast N`, with the
/// firing jets in ascending order and only jets whose ticks are non-zero. The coast is always
/// written, as `coast 0` when it is zero. Under `Ticks` every command renders, because the
/// command is not validated here.
///
/// Under `Ladder16` each non-zero pulse must be in [`ON_LADDER16`] and the coast in
/// [`COAST_LADDER16`]. The ladder check runs before anything is written. The first off-ladder
/// pulse in jet order is reported, and the coast is checked after the pulses.
///
/// Round trip: `parse_action(render_action(cmd, Ticks), Ticks) == Ok(cmd)` for every `Command`.
pub fn render_action(
    cmd: &Command,
    encoding: ActionEncoding,
    out: &mut dyn core::fmt::Write,
) -> Result<(), ActionRenderError> {
    let _ = (cmd, encoding, out);
    todo!()
}

/// Parses one line of action text in `encoding` into a [`Command`].
///
/// Leading and trailing ASCII whitespace is ignored. Runs of spaces or tabs between tokens count
/// as one separator. Any other character between tokens is an error. The function checks the
/// syntax and, under `Ladder16`, the ladder. It does not check the minimum pulse width, zero
/// duration or the turn cap, so `coast 0` parses and the simulator then refuses it.
///
/// The error precedence is that of [`ActionParseError`]. An error never becomes a coast.
///
/// Round trip: for every `Command` `c`, `parse_action(render_action(c, Ticks), Ticks) == Ok(c)`.
pub fn parse_action(text: &str, encoding: ActionEncoding) -> Result<Command, ActionParseError> {
    let _ = (text, encoding);
    todo!()
}

/// Returns the nearest legal `Ladder16` command to `cmd`, for a turn capped at `max_turn_ticks`.
///
/// Rule. For each jet with `on_ticks > 0`, take the value in [`ON_LADDER16`] nearest in
/// `|ln(a) - ln(b)|`, the lowest value on a tie. A jet at `0` stays `0`. The coast `0` stays `0`.
/// Otherwise the coast is the non-zero value in [`COAST_LADDER16`] nearest in the same measure,
/// the lowest on a tie. If the projected coast exceeds `max_turn_ticks - max(on)` (projected
/// values), it becomes the largest ladder coast that fits, or `0` if none fits. If no jet fires
/// and the coast is `0`, the coast becomes `COAST_LADDER16[1]`.
///
/// The pulses are never shrunk. If `max(on)` alone exceeds `max_turn_ticks`, the coast is `0` and
/// the simulator refuses the result. Logarithms use `libm::log`.
pub fn project_to_ladder16(cmd: &Command, max_turn_ticks: u32) -> Command {
    let _ = (cmd, max_turn_ticks);
    todo!()
}

/// Writes a one-line English reason for a rejected action, for showing to the pilot.
///
/// The text contains no newline and names the jet or tick value that failed.
pub fn describe_action_parse_error(
    err: &ActionParseError,
    out: &mut dyn core::fmt::Write,
) -> core::fmt::Result {
    let _ = (err, out);
    todo!()
}

/// Writes a one-line English reason for a rejected command, for showing to the pilot.
///
/// The text contains no newline. It explains the simulator's refusal in the terms of the turn
/// (zero duration, pulse below the minimum, overflow, turn cap, or episode already ended).
pub fn describe_command_error(
    err: &CommandError,
    out: &mut dyn core::fmt::Write,
) -> core::fmt::Result {
    let _ = (err, out);
    todo!()
}
