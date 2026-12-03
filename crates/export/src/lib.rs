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

use spacebench_dock::frames::relative_ring_kinematics;
use spacebench_dock::orbit::target_pose;
use spacebench_dock::{
    ClassicalPilot, Command, CommandError, Episode, EpisodeHashes, FailureReason, InterruptReason,
    Pilot, RandomPilot, TerminalOutcome, Tier, TurnReport, Zone, CONTRACT_VERSION, REPLAY_VERSION,
};
use spacebench_text::{
    parse_action, render_action, render_brief, render_display, ActionEncoding, ActionParseError,
    TEXT_VERSION,
};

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
    let mut commands = std::vec::Vec::new();
    for (line, raw) in (1u32..).zip(text.split('\n')) {
        // Read literally: a line is a comment when its first character is `#`. An indented `#`
        // is therefore not skipped, and it fails to parse.
        if raw.trim_ascii().is_empty() || raw.starts_with('#') {
            continue;
        }
        let command = parse_action(raw, ActionEncoding::Ticks)
            .map_err(|error| ExportError::CommandLog { line, error })?;
        commands.push(command);
    }
    Ok(commands)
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
    let mut ep = Episode::new(tier, seed);
    let brief = *ep.brief();
    write_line(out, &header_line(tier, seed, source, &ep))?;
    write_line(out, &turn_line(&ep, None))?;
    let mut attempted: u32 = 0;
    match source {
        ReplaySource::Classical => {
            let mut pilot = ClassicalPilot::new(&brief);
            while ep.outcome().is_none() {
                let obs = ep.observe();
                let cmd = pilot.decide(&brief, &obs);
                apply_turn(&mut ep, cmd, &mut attempted, out)?;
            }
        }
        ReplaySource::Random { seed: pilot_seed } => {
            let mut pilot = RandomPilot::new(pilot_seed);
            while ep.outcome().is_none() {
                let obs = ep.observe();
                let cmd = pilot.decide(&brief, &obs);
                apply_turn(&mut ep, cmd, &mut attempted, out)?;
            }
        }
        ReplaySource::Commands(commands) => {
            for &cmd in commands {
                apply_turn(&mut ep, cmd, &mut attempted, out)?;
            }
        }
    }
    write_line(out, &footer_line(&ep))?;
    Ok(ep.hashes())
}

/// Writes one complete line. A failing sink gives `Io`.
fn write_line(out: &mut dyn std::io::Write, line: &str) -> Result<(), ExportError> {
    out.write_all(line.as_bytes()).map_err(|_| ExportError::Io)
}

/// Applies one command and writes its turn record. `attempted` counts the commands tried so far,
/// so a refused command reports its 1-based attempted turn.
fn apply_turn(
    ep: &mut Episode,
    cmd: Command,
    attempted: &mut u32,
    out: &mut dyn std::io::Write,
) -> Result<(), ExportError> {
    *attempted = attempted.saturating_add(1);
    let report = ep.step_turn(cmd).map_err(|error| ExportError::Command {
        turn: *attempted,
        error,
    })?;
    write_line(out, &turn_line(ep, Some((&cmd, &report))))
}

/// Builds the header line. The keys are those of the crate documentation, in that order.
fn header_line(tier: Tier, seed: u64, source: ReplaySource<'_>, ep: &Episode) -> String {
    let mut brief_text = String::new();
    // reason: render_brief fails only when its sink fails, and a String sink does not fail.
    render_brief(ep.brief(), ActionEncoding::Ticks, &mut brief_text)
        .expect("writing to a String cannot fail");
    let (source_name, random_seed) = match source {
        ReplaySource::Classical => ("classical", None),
        ReplaySource::Random { seed } => ("random", Some(seed)),
        ReplaySource::Commands(_) => ("commands", None),
    };
    let mut s = String::from("{\"record\":\"header\"");
    key(&mut s, "export_version");
    push_u64(&mut s, u64::from(EXPORT_VERSION));
    key(&mut s, "contract_version");
    push_u64(&mut s, u64::from(CONTRACT_VERSION));
    key(&mut s, "replay_version");
    push_u64(&mut s, u64::from(REPLAY_VERSION));
    key(&mut s, "text_version");
    push_u64(&mut s, u64::from(TEXT_VERSION));
    key(&mut s, "tier");
    push_u64(&mut s, u64::from(tier as u8));
    key(&mut s, "seed");
    push_seed(&mut s, seed);
    key(&mut s, "config_hash");
    push_hash(&mut s, ep.hashes().config_hash);
    key(&mut s, "source");
    push_json_string(&mut s, source_name);
    if let Some(pilot_seed) = random_seed {
        key(&mut s, "random_seed");
        push_seed(&mut s, pilot_seed);
    }
    key(&mut s, "brief");
    push_json_string(&mut s, &brief_text);
    s.push_str("}\n");
    s
}

/// Builds a turn record. `applied` is `None` for the reset record (turn 0) and the accepted
/// command with its report otherwise. The true quantities come from the referee's own functions:
/// `frames::relative_ring_kinematics` on `truth().state` with `orbit::target_pose` at the same tick.
fn turn_line(ep: &Episode, applied: Option<(&Command, &TurnReport)>) -> String {
    let truth = ep.truth();
    let brief = ep.brief();
    let state = &truth.state;
    let target = target_pose(&ep.scenario().target_motion, state.tick, 0.0, brief.dt_s);
    let kin = relative_ring_kinematics(
        state,
        &brief.geometry.chaser_ring_body_m,
        &target,
        &brief.geometry.target_ring_in_d_m,
    );
    let (action, elapsed, interrupt, display, on_ticks) = match applied {
        Some((cmd, report)) => (
            Some(action_text(cmd)),
            report.elapsed_turn_ticks,
            interrupt_name(report.interrupt),
            report.display,
            cmd.on_ticks,
        ),
        None => (None, 0, "none", ep.observe(), [0; 16]),
    };
    let mut display_text = String::new();
    // reason: generated briefs carry a valid display precision and every flight value is representable.
    render_display(&display, &brief.display_precision, &mut display_text)
        .expect("display renders for generated flights");

    let mut s = String::from("{\"record\":\"turn\"");
    key(&mut s, "turn");
    push_u64(&mut s, u64::from(truth.turns_taken));
    key(&mut s, "tick");
    push_u64(&mut s, state.tick);
    if let Some(action) = action {
        key(&mut s, "action");
        push_json_string(&mut s, &action);
    }
    key(&mut s, "elapsed_turn_ticks");
    push_u64(&mut s, u64::from(elapsed));
    key(&mut s, "interrupt");
    push_json_string(&mut s, interrupt);
    key(&mut s, "display");
    push_json_string(&mut s, &display_text);
    s.push_str(",\"chaser\":{\"pos_i\":");
    push_f64_list(&mut s, &state.position);
    s.push_str(",\"quat_i\":");
    push_f64_list(&mut s, &state.attitude);
    s.push_str(",\"vel_i\":");
    push_f64_list(&mut s, &state.velocity);
    s.push_str(",\"ang_vel_b\":");
    push_f64_list(&mut s, &state.angular_velocity);
    s.push('}');
    key(&mut s, "ring_range_m");
    push_f64(&mut s, -kin.d_ring_d[0]);
    key(&mut s, "ring_lateral_m");
    push_f64_list(&mut s, &[kin.d_ring_d[1], kin.d_ring_d[2]]);
    s.push_str(",\"target\":{\"pos_i\":");
    push_f64_list(&mut s, &target.position_i);
    s.push_str(",\"quat_d_to_i\":");
    push_f64_list(&mut s, &target.attitude_d_to_i);
    s.push_str(",\"omega_d_in_d\":");
    push_f64_list(&mut s, &target.omega_d_in_d);
    s.push('}');
    key(&mut s, "on_ticks");
    push_u32_list(&mut s, &on_ticks);
    key(&mut s, "remaining_impulse_n_s");
    push_f64(&mut s, truth.remaining_impulse_n_s);
    key(&mut s, "total_impulse_n_s");
    push_f64(&mut s, truth.total_impulse_n_s);
    key(&mut s, "hashes");
    push_hashes(&mut s, &ep.hashes());
    s.push_str("}\n");
    s
}

/// Builds the footer line from the episode metrics and the final hashes.
fn footer_line(ep: &Episode) -> String {
    let m = ep.metrics();
    let mut s = String::from("{\"record\":\"footer\"");
    key(&mut s, "outcome");
    push_json_string(&mut s, footer_outcome(m.outcome));
    key(&mut s, "holds_completed");
    push_bool_list(&mut s, &m.holds_completed);
    key(&mut s, "safety_violations");
    push_u64(&mut s, u64::from(m.safety_violations));
    key(&mut s, "turns");
    push_u64(&mut s, u64::from(m.turns_taken));
    key(&mut s, "ticks");
    push_u64(&mut s, m.elapsed_ticks);
    key(&mut s, "total_impulse_n_s");
    push_f64(&mut s, m.total_impulse_n_s);
    key(&mut s, "hashes");
    push_hashes(&mut s, &ep.hashes());
    s.push_str("}\n");
    s
}

/// Footer outcome names. `in_flight` stands for no terminal outcome yet.
fn footer_outcome(outcome: Option<TerminalOutcome>) -> &'static str {
    match outcome {
        None => "in_flight",
        Some(TerminalOutcome::Docked) => "docked",
        Some(TerminalOutcome::Failed(reason)) => match reason {
            FailureReason::ContactOutOfLimits => "contact_out_of_limits",
            FailureReason::HullCollision => "hull_collision",
            FailureReason::CorridorBreach => "corridor_breach",
            FailureReason::FuelExhausted => "fuel_exhausted",
            FailureReason::Timeout => "timeout",
        },
    }
}

/// Interrupt names, spelled as in the display layout of `spacebench_text`.
fn interrupt_name(reason: InterruptReason) -> &'static str {
    match reason {
        InterruptReason::Completed => "completed",
        InterruptReason::Terminal(TerminalOutcome::Docked) => "docked",
        InterruptReason::Terminal(TerminalOutcome::Failed(failure)) => match failure {
            FailureReason::ContactOutOfLimits => "failed_contact_out_of_limits",
            FailureReason::HullCollision => "failed_hull_collision",
            FailureReason::CorridorBreach => "failed_corridor_breach",
            FailureReason::FuelExhausted => "failed_fuel_exhausted",
            FailureReason::Timeout => "failed_timeout",
        },
        InterruptReason::HoldAcquired(0) => "hold_acquired_250m",
        InterruptReason::HoldAcquired(1) => "hold_acquired_30m",
        InterruptReason::HoldAcquired(2) => "hold_acquired_10m",
        InterruptReason::HoldAcquired(_) => {
            // reason: the referee reports only the three holds, so no index above 2 occurs.
            unreachable!("hold index above 2")
        }
        InterruptReason::ZoneChanged(zone) => match zone {
            Zone::OuterApproach => "zone_changed_outer_approach",
            Zone::KeepOutCorridor => "zone_changed_keep_out_corridor",
            Zone::NearField => "zone_changed_near_field",
            Zone::Terminal => "zone_changed_terminal",
        },
        InterruptReason::ActuatorAlarm => "actuator_alarm",
        InterruptReason::LowImpulse => "low_impulse",
    }
}

/// Writes a command as Ticks-encoded action text, with no trailing newline.
fn action_text(cmd: &Command) -> String {
    let mut text = String::new();
    // reason: Ticks rendering checks no ladder, so the only failure is a String sink, which cannot fail.
    render_action(cmd, ActionEncoding::Ticks, &mut text)
        .expect("Ticks rendering cannot fail on a String");
    text
}

/// Appends `,"name":` to a JSON object being built. Names are fixed ASCII identifiers.
fn key(out: &mut String, name: &str) {
    out.push_str(",\"");
    out.push_str(name);
    out.push_str("\":");
}

fn push_u64(out: &mut String, value: u64) {
    out.push_str(&value.to_string());
}

/// Writes a `u64` as a JSON string of its decimal digits.
fn push_seed(out: &mut String, value: u64) {
    out.push('"');
    out.push_str(&value.to_string());
    out.push('"');
}

/// Writes a hash as a JSON string of 16 lowercase hexadecimal digits.
fn push_hash(out: &mut String, hash: u64) {
    out.push_str(&format!("\"{hash:016x}\""));
}

/// Writes a float with `Display`, which is the shortest decimal that reads back to the same bits.
fn push_f64(out: &mut String, value: f64) {
    // reason: no state holds NaN or infinity, so a non-finite value is a broken invariant.
    assert!(value.is_finite(), "non-finite value in the replay state");
    out.push_str(&value.to_string());
}

fn push_f64_list(out: &mut String, values: &[f64]) {
    out.push('[');
    for (index, &value) in values.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_f64(out, value);
    }
    out.push(']');
}

fn push_u32_list(out: &mut String, values: &[u32]) {
    out.push('[');
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&value.to_string());
    }
    out.push(']');
}

fn push_bool_list(out: &mut String, values: &[bool]) {
    out.push('[');
    for (index, &value) in values.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(if value { "true" } else { "false" });
    }
    out.push(']');
}

fn push_hashes(out: &mut String, hashes: &EpisodeHashes) {
    out.push_str("{\"config\":");
    push_hash(out, hashes.config_hash);
    out.push_str(",\"truth\":");
    push_hash(out, hashes.truth_hash);
    out.push_str(",\"display\":");
    push_hash(out, hashes.display_hash);
    out.push_str(",\"command\":");
    push_hash(out, hashes.command_hash);
    out.push_str(",\"outcome\":");
    push_hash(out, hashes.outcome_hash);
    out.push('}');
}

/// Writes `text` as a JSON string. Printable ASCII passes through; other characters are escaped,
/// so the output is ASCII.
fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units).iter() {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
        }
    }
    out.push('"');
}
