//! `sb_labels`: flies labelled SpaceBench Dock flights and writes the flight and decision logs.
//!
//! Contract status: argument grammar and output columns only. `main` is `todo!()`.
//!
//! Usage:
//!
//! ```text
//! sb_labels --teacher <classical|rule:N|random|oracle> --tiers <list> --seed-start <u64>
//!           --seed-count <u64> --threads <n> --flights <csv path>
//!           [--decisions <jsonl path>] [--encoding ticks|ladder16]
//! ```
//!
//! Arguments. `--teacher classical` is `Teacher::Classical`. `--teacher rule:N` is
//! `Teacher::CoastRule` with `multiplier` `N`, where `N` is a `u32` of at least 1. `--teacher
//! random` is `Teacher::Random` with the flight seed as its seed. `--teacher oracle` is
//! `Teacher::BudgetOracle(DEFAULT_ORACLE_BUDGET)`.
//!
//! `--tiers` is a comma-separated list of tier numbers from 1 to 6, flown in the order given, with
//! no duplicates, for example `1,3,6`. `--seed-start` and `--seed-count` give the flights: for
//! each tier, the seeds `start` up to but not including `start + count`. `count` is at least 1,
//! and a range that overflows `u64` is an error. `--threads` is the number of worker threads, at
//! least 1. The output is identical for every thread count. `--flights` names the CSV file, which
//! is overwritten. `--decisions` is optional and names the JSON-lines file, which is overwritten.
//! `--encoding` is `ticks` (the default) or `ladder16`. It is passed to `fly`, so under `ladder16`
//! every executed command is on the ladder, and it sets the encoding of the `action` text.
//!
//! Output order: flights in `--tiers` order, then seed ascending. Decision lines follow the same
//! flight order, then turn ascending.
//!
//! Flight CSV. One header row, then one row per flight, with these columns in this order:
//!
//! ```text
//! tier,seed,teacher,encoding,strict,outcome,turns,ticks,impulse_n_s,holds_completed,
//! safety_violations,reference_turns,config_hash,truth_hash,display_hash,command_hash,outcome_hash
//! ```
//!
//! `teacher` is `classical`, `rule:N`, `random` or `oracle`. `strict` is `1` or `0`. `outcome` is
//! `docked`, `contact_out_of_limits`, `hull_collision`, `corridor_breach`, `fuel_exhausted`,
//! `timeout`, or `in_flight` when the flight reached `MAX_TURNS_PER_FLIGHT`. `holds_completed` is a
//! decimal bitmask in which bit `i` is set when hold `i` (250 m, 30 m, 10 m) completed.
//! `impulse_n_s` is written with `Display` for `f64`. Each hash is 16 lowercase hex digits.
//! `encoding` is `ticks` or `ladder16`. `reference_turns` is the `turns` of
//! `FlightSummary::reference`, and it is empty when that is `None`.
//!
//! Decision JSON lines. One object per decision, with these keys in this order: `tier` (number),
//! `seed` (decimal string), `turn` (number), `display` (the display text, with `\n` escapes),
//! `action` (`executed_cmd` in the chosen encoding, the command that was flown), and `teacher`
//! (`teacher_cmd`, always in the `Ticks` encoding, because it need not be on the ladder).
//!
//! Exit status: 0 on success, 2 for an argument error, and 1 for an I/O error.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::sensor::DisplayPrecision;
use spacebench_dock::{Episode, FailureReason, TerminalOutcome, Tier};
use spacebench_labels::{DEFAULT_ORACLE_BUDGET, DecisionRecord, FlightSummary, Teacher, fly};
use spacebench_text::{ActionEncoding, render_action, render_display};

/// Usage line printed after an argument error.
const USAGE: &str = "usage: sb_labels --teacher <classical|rule:N|random|oracle> --tiers <list> \
    --seed-start <u64> --seed-count <u64> --threads <n> --flights <csv path> \
    [--decisions <jsonl path>] [--encoding ticks|ladder16]";

/// Header row of the flight CSV, exactly as the contract lists the columns.
const CSV_HEADER: &str = "tier,seed,teacher,encoding,strict,outcome,turns,ticks,impulse_n_s,\
holds_completed,safety_violations,reference_turns,config_hash,truth_hash,display_hash,\
command_hash,outcome_hash";

/// The `--teacher` argument, before the flight seed is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TeacherKind {
    Classical,
    Rule(u32),
    Random,
    Oracle,
}

impl TeacherKind {
    /// The teacher of one flight. `Random` takes the flight seed as its pilot seed.
    fn for_flight(self, seed: u64) -> Teacher {
        match self {
            TeacherKind::Classical => Teacher::Classical,
            TeacherKind::Rule(multiplier) => Teacher::CoastRule { multiplier },
            TeacherKind::Random => Teacher::Random { seed },
            TeacherKind::Oracle => Teacher::BudgetOracle(DEFAULT_ORACLE_BUDGET),
        }
    }

    /// The `teacher` column text.
    fn label(self) -> String {
        match self {
            TeacherKind::Classical => "classical".to_string(),
            TeacherKind::Rule(multiplier) => format!("rule:{multiplier}"),
            TeacherKind::Random => "random".to_string(),
            TeacherKind::Oracle => "oracle".to_string(),
        }
    }
}

/// Parsed command line.
struct Options {
    kind: TeacherKind,
    tiers: Vec<Tier>,
    seed_start: u64,
    seed_count: u64,
    threads: usize,
    encoding: ActionEncoding,
    flights_path: PathBuf,
    decisions_path: Option<PathBuf>,
    /// Number of flights: `tiers.len() * seed_count`.
    total: usize,
}

/// Everything one flight contributes to the output files.
struct FlightRows {
    csv: String,
    decisions: String,
    strict: bool,
    turns: u32,
}

/// An output file that reports its path in every error.
struct Sink {
    path: PathBuf,
    file: BufWriter<File>,
}

impl Sink {
    fn create(path: &Path) -> Result<Sink, String> {
        let file =
            File::create(path).map_err(|err| format!("cannot create {}: {err}", path.display()))?;
        Ok(Sink {
            path: path.to_path_buf(),
            file: BufWriter::new(file),
        })
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        self.file
            .write_all(text.as_bytes())
            .map_err(|err| format!("cannot write {}: {err}", self.path.display()))
    }

    fn finish(mut self) -> Result<(), String> {
        self.file
            .flush()
            .map_err(|err| format!("cannot write {}: {err}", self.path.display()))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let options = match parse_args(&args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("sb_labels: {message}");
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("sb_labels: {message}");
            ExitCode::from(1)
        }
    }
}

/// Reads the flags. Every argument error is returned before any file is created.
fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut teacher = None;
    let mut tiers = None;
    let mut seed_start = None;
    let mut seed_count = None;
    let mut threads = None;
    let mut flights = None;
    let mut decisions = None;
    let mut encoding = None;
    let mut rest = args.iter();
    while let Some(flag) = rest.next() {
        match flag.as_str() {
            "--teacher" => {
                let value = next_value(&mut rest, flag)?;
                set_once(&mut teacher, flag, parse_teacher(value)?)?;
            }
            "--tiers" => {
                let value = next_value(&mut rest, flag)?;
                set_once(&mut tiers, flag, parse_tiers(value)?)?;
            }
            "--seed-start" => {
                let value = next_value(&mut rest, flag)?;
                set_once(&mut seed_start, flag, parse_decimal::<u64>(flag, value)?)?;
            }
            "--seed-count" => {
                let value = next_value(&mut rest, flag)?;
                set_once(&mut seed_count, flag, parse_decimal::<u64>(flag, value)?)?;
            }
            "--threads" => {
                let value = next_value(&mut rest, flag)?;
                set_once(&mut threads, flag, parse_decimal::<usize>(flag, value)?)?;
            }
            "--flights" => {
                let value = next_value(&mut rest, flag)?;
                set_once(&mut flights, flag, PathBuf::from(value))?;
            }
            "--decisions" => {
                let value = next_value(&mut rest, flag)?;
                set_once(&mut decisions, flag, PathBuf::from(value))?;
            }
            "--encoding" => {
                let value = next_value(&mut rest, flag)?;
                set_once(&mut encoding, flag, parse_encoding(value)?)?;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let kind = require(teacher, "--teacher")?;
    let tiers = require(tiers, "--tiers")?;
    let seed_start = require(seed_start, "--seed-start")?;
    let seed_count = require(seed_count, "--seed-count")?;
    let threads = require(threads, "--threads")?;
    let flights_path = require(flights, "--flights")?;
    if seed_count == 0 {
        return Err("--seed-count must be at least 1".to_string());
    }
    if threads == 0 {
        return Err("--threads must be at least 1".to_string());
    }
    if seed_start.checked_add(seed_count).is_none() {
        return Err("--seed-start plus --seed-count overflows u64".to_string());
    }
    let total = (tiers.len() as u64)
        .checked_mul(seed_count)
        .and_then(|count| usize::try_from(count).ok())
        .ok_or_else(|| "too many flights".to_string())?;
    Ok(Options {
        kind,
        tiers,
        seed_start,
        seed_count,
        threads,
        encoding: encoding.unwrap_or(ActionEncoding::Ticks),
        flights_path,
        decisions_path: decisions,
        total,
    })
}

/// Takes the value that follows `flag`.
fn next_value<'a>(rest: &mut std::slice::Iter<'a, String>, flag: &str) -> Result<&'a str, String> {
    rest.next()
        .map(String::as_str)
        .ok_or_else(|| format!("{flag} needs a value"))
}

/// Stores a flag's value, refusing a second occurrence of the same flag.
fn set_once<T>(slot: &mut Option<T>, flag: &str, value: T) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("{flag} given more than once"));
    }
    *slot = Some(value);
    Ok(())
}

fn require<T>(value: Option<T>, flag: &str) -> Result<T, String> {
    value.ok_or_else(|| format!("{flag} is required"))
}

/// Parses an unsigned decimal integer written with ASCII digits only.
fn parse_decimal<T: FromStr>(what: &str, text: &str) -> Result<T, String> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!(
            "{what} must be an unsigned decimal integer, got {text:?}"
        ));
    }
    text.parse::<T>()
        .map_err(|_| format!("{what} is out of range: {text}"))
}

fn parse_teacher(text: &str) -> Result<TeacherKind, String> {
    match text {
        "classical" => Ok(TeacherKind::Classical),
        "random" => Ok(TeacherKind::Random),
        "oracle" => Ok(TeacherKind::Oracle),
        _ => match text.strip_prefix("rule:") {
            Some(digits) => {
                let multiplier: u32 = parse_decimal("rule:N", digits)?;
                if multiplier == 0 {
                    Err("rule:N needs N of at least 1".to_string())
                } else {
                    Ok(TeacherKind::Rule(multiplier))
                }
            }
            None => Err(format!("unknown teacher {text:?}")),
        },
    }
}

/// Parses `1,3,6` into tiers, in the order given, rejecting numbers outside 1 to 6 and repeats.
fn parse_tiers(text: &str) -> Result<Vec<Tier>, String> {
    let mut tiers = Vec::new();
    for token in text.split(',') {
        let number: u32 = parse_decimal("--tiers entry", token)?;
        if !(1..=6).contains(&number) {
            return Err(format!("tier {number} is not in 1 to 6"));
        }
        let tier = ALL_TIERS[(number - 1) as usize];
        if tiers.contains(&tier) {
            return Err(format!("tier {number} is given more than once"));
        }
        tiers.push(tier);
    }
    Ok(tiers)
}

fn parse_encoding(text: &str) -> Result<ActionEncoding, String> {
    match text {
        "ticks" => Ok(ActionEncoding::Ticks),
        "ladder16" => Ok(ActionEncoding::Ladder16),
        _ => Err(format!(
            "unknown encoding {text:?}, expected ticks or ladder16"
        )),
    }
}

/// The tier and seed of flight `index`. Flights run tier by tier in the order given, and seeds
/// ascend within each tier.
fn flight_of(index: usize, options: &Options) -> (Tier, u64) {
    let index = index as u64;
    let tier = options.tiers[(index / options.seed_count) as usize];
    let seed = options.seed_start + index % options.seed_count;
    (tier, seed)
}

/// Flies every flight on `--threads` workers and writes the rows in flight order.
fn run(options: &Options) -> Result<(), String> {
    let mut flights = Sink::create(&options.flights_path)?;
    flights.write(&format!("{CSV_HEADER}\n"))?;
    let mut decisions = options
        .decisions_path
        .as_deref()
        .map(Sink::create)
        .transpose()?;

    let total = options.total;
    let next = AtomicUsize::new(0);
    let finished = AtomicUsize::new(0);
    let (sender, receiver) = mpsc::channel::<(usize, Result<FlightRows, String>)>();
    std::thread::scope(|scope| -> Result<(), String> {
        for _ in 0..options.threads {
            let sender = sender.clone();
            let next = &next;
            let finished = &finished;
            scope.spawn(move || {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= total {
                        break;
                    }
                    let (tier, seed) = flight_of(index, options);
                    let result = compute_flight(
                        tier,
                        seed,
                        options.kind,
                        options.encoding,
                        options.decisions_path.is_some(),
                    );
                    let done = finished.fetch_add(1, Ordering::Relaxed) + 1;
                    report_progress(done, total, tier, seed, &result);
                    if sender.send((index, result)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(sender);

        // Rows arrive in completion order and are written in flight order, so the files do not
        // depend on the thread count.
        let mut pending = BTreeMap::new();
        let mut next_to_write = 0usize;
        for (index, result) in receiver {
            pending.insert(index, result);
            while let Some(result) = pending.remove(&next_to_write) {
                let rows = result?;
                flights.write(&rows.csv)?;
                if let Some(sink) = decisions.as_mut() {
                    sink.write(&rows.decisions)?;
                }
                next_to_write += 1;
            }
        }
        if next_to_write != total {
            return Err(format!(
                "internal error: wrote {next_to_write} of {total} flights"
            ));
        }
        Ok(())
    })?;

    flights.finish()?;
    if let Some(sink) = decisions {
        sink.finish()?;
    }
    Ok(())
}

fn report_progress(
    done: usize,
    total: usize,
    tier: Tier,
    seed: u64,
    result: &Result<FlightRows, String>,
) {
    match result {
        Ok(rows) => eprintln!(
            "sb_labels: {done}/{total} tier={} seed={seed} strict={} turns={}",
            tier as u32,
            u8::from(rows.strict),
            rows.turns
        ),
        Err(err) => eprintln!(
            "sb_labels: {done}/{total} tier={} seed={seed} error: {err}",
            tier as u32
        ),
    }
}

/// Flies one flight and renders its CSV row and, when asked, its decision lines.
fn compute_flight(
    tier: Tier,
    seed: u64,
    kind: TeacherKind,
    encoding: ActionEncoding,
    want_decisions: bool,
) -> Result<FlightRows, String> {
    let precision = Episode::new(tier, seed).brief().display_precision;
    let mut decisions = String::new();
    let mut failure: Option<String> = None;
    let summary = {
        let mut on_decision = |record: &DecisionRecord<'_>| {
            if !want_decisions || failure.is_some() {
                return;
            }
            match decision_line(tier, seed, record, &precision, encoding) {
                Ok(line) => decisions.push_str(&line),
                Err(err) => failure = Some(err),
            }
        };
        fly(
            tier,
            seed,
            kind.for_flight(seed),
            encoding,
            &mut on_decision,
        )
    };
    if let Some(err) = failure {
        return Err(err);
    }
    Ok(FlightRows {
        csv: csv_row(&summary, encoding, kind),
        decisions,
        strict: summary.strict,
        turns: summary.turns,
    })
}

fn csv_row(summary: &FlightSummary, encoding: ActionEncoding, kind: TeacherKind) -> String {
    let holds = summary
        .holds_completed
        .iter()
        .enumerate()
        .fold(
            0u32,
            |mask, (hold, &held)| {
                if held { mask | (1u32 << hold) } else { mask }
            },
        );
    let reference_turns = summary
        .reference
        .map(|reference| reference.turns.to_string())
        .unwrap_or_default();
    let hashes = summary.hashes;
    format!(
        "{},{},{},{},{},{},{},{},{},{},{},{},{:016x},{:016x},{:016x},{:016x},{:016x}\n",
        summary.tier as u32,
        summary.seed,
        kind.label(),
        encoding_label(encoding),
        u8::from(summary.strict),
        outcome_label(summary.outcome),
        summary.turns,
        summary.ticks,
        summary.impulse_n_s,
        holds,
        summary.safety_violations,
        reference_turns,
        hashes.config_hash,
        hashes.truth_hash,
        hashes.display_hash,
        hashes.command_hash,
        hashes.outcome_hash,
    )
}

/// One decision as a JSON object. The keys come in the contract order.
fn decision_line(
    tier: Tier,
    seed: u64,
    record: &DecisionRecord<'_>,
    precision: &DisplayPrecision,
    encoding: ActionEncoding,
) -> Result<String, String> {
    let mut display = String::new();
    render_display(record.display, precision, &mut display)
        .map_err(|err| format!("cannot render display of seed {seed}: {err:?}"))?;
    let mut action = String::new();
    render_action(&record.executed_cmd, encoding, &mut action)
        .map_err(|err| format!("cannot render action of seed {seed}: {err:?}"))?;
    let mut teacher = String::new();
    render_action(&record.teacher_cmd, ActionEncoding::Ticks, &mut teacher)
        .map_err(|err| format!("cannot render teacher action of seed {seed}: {err:?}"))?;
    let mut line = format!(
        "{{\"tier\":{},\"seed\":\"{seed}\",\"turn\":{},\"display\":\"",
        tier as u32, record.turn
    );
    push_json_text(&mut line, &display);
    line.push_str("\",\"action\":\"");
    push_json_text(&mut line, &action);
    line.push_str("\",\"teacher\":\"");
    push_json_text(&mut line, &teacher);
    line.push_str("\"}\n");
    Ok(line)
}

/// Appends `text` as the body of a JSON string: `"` and `\` are escaped, a line break is written
/// as `\n`, and other control characters use `\u00XX`.
fn push_json_text(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if u32::from(ch) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
            ch => out.push(ch),
        }
    }
}

fn outcome_label(outcome: Option<TerminalOutcome>) -> &'static str {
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

fn encoding_label(encoding: ActionEncoding) -> &'static str {
    match encoding {
        ActionEncoding::Ticks => "ticks",
        ActionEncoding::Ladder16 => "ladder16",
    }
}
