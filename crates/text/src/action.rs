//! Action text, version 1: one line per turn, with its grammar, parser, renderer, and the nearest
//! legal `Ladder16` command.
//!
//! Grammar. `SP` is one or more spaces or tabs, and counts as one separator. Leading and trailing
//! ASCII whitespace is ignored. Anything else is an error, and an error is never read as a coast.
//!
//! Tokens. The text is first trimmed of the bytes that `u8::is_ascii_whitespace` accepts (space,
//! tab, `\n`, form feed and `\r`). What remains is split into tokens at every run of spaces and
//! tabs. Any other byte, a line break inside the text included, belongs to the token it stands
//! in, and that token then fails by the rules of [`ActionParseError`].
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
/// The text is read token by token, left to right, and the first failure is reported:
///
/// 1. No token: `Empty`.
/// 2. The first token is neither `coast` nor `fire`: `UnknownKeyword`.
/// 3. After the token `coast`, in either form: no next token, or a next token that is not a
///    canonical `u32`, is `BadTicks`. Any token after the tick count is `TrailingText`.
/// 4. After `fire`: when no pulse has been read yet and the text ends or the next token is
///    `coast`, the error is `MissingPulse`. When the text ends after at least one pulse, it is
///    `MissingCoast`. Every other token that is not exactly `coast` is read as a pulse.
/// 5. A pulse token is split at its first `:`. A token with no `:` is `BadPulse`. The part before
///    the `:` must be one of the strings `0` to `15`, else `BadJet`. A jet that an earlier pulse
///    named is `DuplicateJet`. The part after the first `:`, to the end of the token, must be a
///    canonical `u32`, else `BadTicks`. A tick count of zero is `ZeroPulse`. These checks run in
///    this order for each pulse, so `0:7:1` is `BadTicks` and `:7` is `BadJet`.
/// 6. Only when the whole line has passed: under `Ladder16` the pulses are checked in the order
///    they appear in the text, and the first one off the ladder is `PulseOffLadder`. The coast is
///    checked last, as `CoastOffLadder`.
///
/// A canonical `u32` is one or more ASCII digits with no sign and no leading zero (a lone `0` is
/// allowed) whose value fits `u32`. The numbering that `SB_ERR_ACTION_PARSE` uses in `crates/ffi`
/// is this declaration order, starting at `1`.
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
    /// `fire` has pulses, but the text ends before a `coast` keyword.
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
/// Rule, applied in this order:
///
/// 1. Each jet with `on_ticks > 0` takes the value of [`ON_LADDER16`] nearest to it. A jet at `0`
///    stays `0`.
/// 2. A coast of `0` stays `0`. Any other coast takes the nearest non-zero value of
///    [`COAST_LADDER16`].
/// 3. If the coast from step 2 exceeds `max_turn_ticks - max(on)`, with `max(on)` taken from
///    step 1, it becomes the largest value of [`COAST_LADDER16`] that does not, `0` included. If
///    `max(on)` exceeds `max_turn_ticks`, the coast is `0`.
/// 4. If no jet fires and the coast is now `0`, the coast becomes `COAST_LADDER16[1]`, whatever
///    `max_turn_ticks` is.
///
/// "Nearest" means the smallest `libm::fabs(libm::log(a as f64) - libm::log(b as f64))`. The
/// ladder is searched in ascending order, and a later value replaces the best one so far only
/// when it is strictly nearer, so the lower value wins a tie.
///
/// The pulses are never shrunk, so the simulator refuses the result when `max(on)` exceeds
/// `max_turn_ticks`. For a brief with `min_pulse_ticks <= 7` and `max_turn_ticks >= 480`, the
/// result always passes `validate_command`.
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
