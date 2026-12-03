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
    if encoding == ActionEncoding::Ladder16 {
        for (jet, &ticks) in (0u8..).zip(cmd.on_ticks.iter()) {
            if ticks != 0 && !ON_LADDER16.contains(&ticks) {
                return Err(ActionRenderError::NotOnLadder {
                    jet: Some(jet),
                    ticks,
                });
            }
        }
        if !COAST_LADDER16.contains(&cmd.coast_ticks) {
            return Err(ActionRenderError::NotOnLadder {
                jet: None,
                ticks: cmd.coast_ticks,
            });
        }
    }
    let coast_ticks = cmd.coast_ticks;
    let sink = |result: core::fmt::Result| result.map_err(|_| ActionRenderError::Fmt);
    if cmd.on_ticks.iter().all(|&ticks| ticks == 0) {
        sink(write!(out, "coast {coast_ticks}"))?;
    } else {
        sink(out.write_str("fire"))?;
        for (jet, &ticks) in (0u8..).zip(cmd.on_ticks.iter()) {
            if ticks != 0 {
                sink(write!(out, " {jet}:{ticks}"))?;
            }
        }
        sink(write!(out, " coast {coast_ticks}"))?;
    }
    Ok(())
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
    let mut tokens = text
        .trim_ascii()
        .split([' ', '\t'])
        .filter(|token| !token.is_empty())
        .peekable();
    let keyword = tokens.next().ok_or(ActionParseError::Empty)?;
    let mut pulses = [(0u8, 0u32); 16];
    let mut count = 0usize;
    if keyword == "fire" {
        let mut seen: u16 = 0;
        loop {
            match tokens.peek().copied() {
                None if count == 0 => return Err(ActionParseError::MissingPulse),
                None => return Err(ActionParseError::MissingCoast),
                Some("coast") if count == 0 => return Err(ActionParseError::MissingPulse),
                Some("coast") => break,
                Some(token) => {
                    tokens.next();
                    // count stays below 16: each pulse names a new jet, and there are 16 jets.
                    pulses[count] = parse_pulse(token, &mut seen)?;
                    count += 1;
                }
            }
        }
        tokens.next();
    } else if keyword != "coast" {
        return Err(ActionParseError::UnknownKeyword);
    }
    let coast_ticks = read_coast_ticks(&mut tokens)?;
    if encoding == ActionEncoding::Ladder16 {
        for &(jet, ticks) in &pulses[..count] {
            if !ON_LADDER16.contains(&ticks) {
                return Err(ActionParseError::PulseOffLadder { jet, ticks });
            }
        }
        if !COAST_LADDER16.contains(&coast_ticks) {
            return Err(ActionParseError::CoastOffLadder { ticks: coast_ticks });
        }
    }
    let mut cmd = Command {
        coast_ticks,
        ..Command::default()
    };
    for &(jet, ticks) in &pulses[..count] {
        cmd.on_ticks[usize::from(jet)] = ticks;
    }
    Ok(cmd)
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
    let mut projected = Command::default();
    let mut max_on = 0u32;
    for (slot, &ticks) in projected.on_ticks.iter_mut().zip(cmd.on_ticks.iter()) {
        if ticks != 0 {
            *slot = nearest_ladder_value(&ON_LADDER16, ticks);
            if *slot > max_on {
                max_on = *slot;
            }
        }
    }
    let mut coast = if cmd.coast_ticks == 0 {
        0
    } else {
        nearest_ladder_value(&COAST_LADDER16[1..], cmd.coast_ticks)
    };
    if max_on > max_turn_ticks {
        coast = 0;
    } else if coast > max_turn_ticks - max_on {
        coast = largest_coast_at_most(max_turn_ticks - max_on);
    }
    if max_on == 0 && coast == 0 {
        coast = COAST_LADDER16[1];
    }
    projected.coast_ticks = coast;
    projected
}

/// Writes a one-line English reason for a rejected action, for showing to the pilot.
///
/// The text contains no newline and names the jet or tick value that failed.
pub fn describe_action_parse_error(
    err: &ActionParseError,
    out: &mut dyn core::fmt::Write,
) -> core::fmt::Result {
    match err {
        ActionParseError::Empty => {
            out.write_str("the action is empty; write coast N or fire J:N ... coast N")
        }
        ActionParseError::UnknownKeyword => {
            out.write_str("the action must start with the keyword coast or fire")
        }
        ActionParseError::MissingPulse => {
            out.write_str("fire needs at least one pulse written jet:ticks before coast")
        }
        ActionParseError::BadPulse => out.write_str("a pulse must be written jet:ticks"),
        ActionParseError::BadJet => {
            out.write_str("a jet must be a decimal number from 0 to 15 with no sign or leading zero")
        }
        ActionParseError::DuplicateJet { jet } => {
            write!(out, "jet {jet} is named by more than one pulse")
        }
        ActionParseError::BadTicks => out.write_str(
            "a tick count must be an unsigned decimal with no sign or leading zero that fits in 32 bits",
        ),
        ActionParseError::ZeroPulse { jet } => {
            write!(out, "the pulse of jet {jet} has zero ticks")
        }
        ActionParseError::MissingCoast => {
            out.write_str("fire must end with coast and a tick count")
        }
        ActionParseError::TrailingText => {
            out.write_str("text follows the coast tick count")
        }
        ActionParseError::PulseOffLadder { jet, ticks } => write!(
            out,
            "the pulse of jet {jet} ({ticks} ticks) is not on the Ladder16 pulse set"
        ),
        ActionParseError::CoastOffLadder { ticks } => write!(
            out,
            "the coast ({ticks} ticks) is not on the Ladder16 coast set"
        ),
    }
}

/// Writes a one-line English reason for a rejected command, for showing to the pilot.
///
/// The text contains no newline. It explains the simulator's refusal in the terms of the turn
/// (zero duration, pulse below the minimum, overflow, turn cap, or episode already ended).
pub fn describe_command_error(
    err: &CommandError,
    out: &mut dyn core::fmt::Write,
) -> core::fmt::Result {
    match err {
        CommandError::ZeroDuration => out.write_str(
            "the command lasts zero ticks: no jet fires and the coast is zero",
        ),
        CommandError::PulseBelowMinimum { jet, ticks } => write!(
            out,
            "the pulse of jet {jet} ({ticks} ticks) is shorter than the minimum pulse width"
        ),
        CommandError::DurationOverflow => out.write_str(
            "the longest pulse plus the coast does not fit in 32 bits",
        ),
        CommandError::ExceedsTurnCap {
            total_ticks,
            cap_ticks,
        } => write!(
            out,
            "the turn lasts {total_ticks} ticks, more than the turn cap of {cap_ticks} ticks"
        ),
        CommandError::EpisodeAlreadyEnded => {
            out.write_str("the episode has already ended, so no turn can be taken")
        }
    }
}

/// Returns the entry of `ladder` nearest to `value` by the log metric. Ties go to the earlier
/// entry, because a later entry replaces the best one only when it is strictly nearer.
fn nearest_ladder_value(ladder: &[u32], value: u32) -> u32 {
    let target = libm::log(f64::from(value));
    let mut best = ladder[0];
    let mut best_distance = libm::fabs(libm::log(f64::from(best)) - target);
    for &candidate in &ladder[1..] {
        let distance = libm::fabs(libm::log(f64::from(candidate)) - target);
        if distance < best_distance {
            best = candidate;
            best_distance = distance;
        }
    }
    best
}

/// Returns the largest entry of `COAST_LADDER16` that does not exceed `cap`. Zero is always a
/// candidate, so the result exists for every `cap`.
fn largest_coast_at_most(cap: u32) -> u32 {
    let mut best = 0;
    for &value in &COAST_LADDER16 {
        if value <= cap {
            best = value;
        }
    }
    best
}

/// Reads the tick count that follows the `coast` keyword, and refuses any token after it.
fn read_coast_ticks<'a, I>(tokens: &mut I) -> Result<u32, ActionParseError>
where
    I: Iterator<Item = &'a str>,
{
    let token = tokens.next().ok_or(ActionParseError::BadTicks)?;
    let ticks = parse_canonical_u32(token).ok_or(ActionParseError::BadTicks)?;
    if tokens.next().is_some() {
        return Err(ActionParseError::TrailingText);
    }
    Ok(ticks)
}

/// Reads one `jet:ticks` token. The checks run in the order of the [`ActionParseError`] rules.
fn parse_pulse(token: &str, seen: &mut u16) -> Result<(u8, u32), ActionParseError> {
    let (jet_text, tick_text) = token.split_once(':').ok_or(ActionParseError::BadPulse)?;
    let jet = parse_jet(jet_text).ok_or(ActionParseError::BadJet)?;
    let bit = 1u16 << jet;
    if *seen & bit != 0 {
        return Err(ActionParseError::DuplicateJet { jet });
    }
    *seen |= bit;
    let ticks = parse_canonical_u32(tick_text).ok_or(ActionParseError::BadTicks)?;
    if ticks == 0 {
        return Err(ActionParseError::ZeroPulse { jet });
    }
    Ok((jet, ticks))
}

/// Reads a jet written as a canonical decimal in `0..=15`.
fn parse_jet(text: &str) -> Option<u8> {
    let value = parse_canonical_u32(text)?;
    u8::try_from(value).ok().filter(|&jet| jet <= 15)
}

/// Reads an unsigned decimal in canonical form: one or more ASCII digits, no sign, no leading
/// zero unless the whole text is `0`, and a value that fits `u32`.
fn parse_canonical_u32(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || (bytes.len() > 1 && bytes[0] == b'0') {
        return None;
    }
    let mut value: u32 = 0;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value
            .checked_mul(10)?
            .checked_add(u32::from(byte - b'0'))?;
    }
    Some(value)
}
