//! Versioned replay artifact: one JSON-lines file per flight, written by hand with no serde.
//!
//! Contract status: signatures, types and the record layout only. Every function body is
//! `todo!()`, so nothing in this crate is working yet.
//!
//! # Encoding
//!
//! Every line is one JSON object and ends in `\n`. The output is ASCII. Floats are written with
//! `core::fmt` `Display` for `f64`, which gives the shortest decimal that reads back to the same
//! bits. No exponent form is used, and `-0.0` is written as `-0`. Reading the text back with
//! `str::parse::<f64>` gives the same bits. No NaN or infinity is written, because no state holds
//! one. Seeds are written as decimal strings, and each hash is written as a string of 16
//! lowercase hexadecimal digits. Strings are needed because JSON numbers cannot hold a `u64`.
//! Ticks, turn counts and tier numbers are JSON integers, since they are far below 2^53.
//!
//! # Records
//!
//! The first line is the header, `{"record":"header", ...}`. It has the keys `export_version`,
//! `contract_version`, `replay_version`, `text_version`, `tier`, `seed`, `config_hash`, `source`
//! (`"classical"`, `"random"` or `"commands"`), `random_seed` (the random pilot's seed as a decimal
//! string, present only when `source` is `"random"`), and `brief` (the brief text, JSON-escaped).
//!
//! Then come turn records, `{"record":"turn", ...}`, one for turn 0 (the reset state) and one for
//! each accepted turn in order. Their keys are:
//!
//! - `turn`: `0` for the reset record, then `1, 2, ...` as turns are accepted.
//! - `tick`: the simulation tick after the turn.
//! - `action`: the action text in the `Ticks` encoding. Absent on turn 0.
//! - `elapsed_turn_ticks`: ticks executed in the turn. `0` on turn 0.
//! - `interrupt`: `none` on turn 0, otherwise the interrupt name of the display layout.
//! - `display`: the display text, JSON-escaped.
//! - `chaser`: the true chaser state, an object with `pos_i` (m), `quat_i` (body to inertial,
//!   scalar first), `vel_i` (m/s) and `ang_vel_b` (rad/s, body axes).
//! - `ring_range_m`: the true ring-to-ring range (m).
//! - `ring_lateral_m`: the true ring-to-ring lateral offset `[d_y, d_z]` in docking frame `D` (m).
//! - `target`: the target pose at that tick, an object with `pos_i` (m), `quat_d_to_i` and
//!   `omega_d_in_d` (rad/s).
//! - `on_ticks`: the 16 commanded on-ticks of the turn. All zero on turn 0.
//! - `remaining_impulse_n_s` and `total_impulse_n_s` (N s).
//! - `hashes`: an object with `config`, `truth`, `display`, `command` and `outcome`, the five
//!   chained hashes after this turn.
//!
//! The last line is the footer, `{"record":"footer", ...}`. It has the keys `outcome`
//! (`"in_flight"`, `"docked"`, `"contact_out_of_limits"`, `"hull_collision"`, `"corridor_breach"`,
//! `"fuel_exhausted"` or `"timeout"`), `holds_completed` (three booleans), `safety_violations`,
//! `turns`, `ticks`, `total_impulse_n_s`, and `hashes` (the five final hashes).

use spacebench_dock::{Command, CommandError, EpisodeHashes, Tier};
use spacebench_text::ActionParseError;

/// Version of the replay artifact layout written by this crate.
pub const EXPORT_VERSION: u32 = 1;

/// Where the commands of a replay come from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReplaySource<'a> {
    /// `ClassicalPilot` decides every turn until the episode ends.
    Classical,
    /// `RandomPilot::new(seed)` decides every turn until the episode ends.
    Random {
        /// Seed of the random pilot.
        seed: u64,
    },
    /// The given commands, applied in order.
    Commands(&'a [Command]),
}

/// Why a replay could not be read or written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportError {
    /// The output sink returned an error.
    Io,
    /// The simulator refused the command of turn `turn` (1-based, counting attempted turns).
    Command {
        /// The attempted turn that was refused.
        turn: u32,
        /// The simulator's reason.
        error: CommandError,
    },
    /// Line `line` of a command log did not parse.
    CommandLog {
        /// 1-based physical line number in the command log, counting skipped lines.
        line: u32,
        /// The parse error of that line.
        error: ActionParseError,
    },
}

/// Parses a command log: one action line per turn in the `Ticks` encoding.
///
/// Blank lines are skipped. A blank line is one that is empty after trimming ASCII whitespace.
/// A line whose first character is `#` is skipped too. Every other line is parsed with
/// `spacebench_text::parse_action` in `Ticks`. The first bad line stops the read with
/// [`ExportError::CommandLog`]. Both `\n` and `\r\n` line endings are accepted.
pub fn parse_command_log(text: &str) -> Result<std::vec::Vec<Command>, ExportError> {
    let _ = text;
    todo!()
}

/// Flies the source on `(tier, seed)` and writes the replay to `out`. Returns the final hashes.
///
/// The header, the reset record, one turn record per accepted turn, and the footer are written in
/// that order (see the crate documentation). For `Classical` and `Random` the flight runs until
/// the episode ends. For `Commands` the commands are applied in order. The flight ends early,
/// with footer outcome `in_flight`, when the commands run out before the episode ends. A command
/// after the episode has ended is refused with `ExportError::Command` and `EpisodeAlreadyEnded`.
///
/// On an error, the records written so far stay in `out` and no footer is written.
pub fn write_replay(
    tier: Tier,
    seed: u64,
    source: ReplaySource<'_>,
    out: &mut dyn std::io::Write,
) -> Result<EpisodeHashes, ExportError> {
    let _ = (tier, seed, source, out);
    todo!()
}
