//! Native side of the SpaceBench determinism and certification gate.
//!
//! Usage:
//! - `native_hash --probe`
//! - `native_hash <seed> <ticks>`
//! - `native_hash --dock <tier 1..6> <seed> [--dump-log <path>]`
//! - `native_hash --replay <tier 1..6> <seed> <log_path>`
//! - `native_hash --text <tier 1..6> <seed> [--dump-actions <path>]`
//! - `native_hash --certify`
//!
//! Bad arguments print a message to stderr and exit with code 2.

use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::{
    ClassicalPilot, Command, Episode, IdssRevFRule, Pilot, TerminalOutcome, Tier,
};
use spacebench_text::{
    ActionEncoding, parse_action, parse_display, render_action, render_brief, render_display,
};
use spacebench_wasm::{
    DockRunSummary, format_dock_summary, run_dock_closed_loop, run_dock_replay,
    summarize_episode, tier_from_u32,
};
use std::fs;
use std::process::ExitCode;

const USAGE: &str = "\
usage: native_hash --probe
       native_hash <seed> <ticks>
       native_hash --dock <tier 1..6> <seed> [--dump-log <path>]
       native_hash --replay <tier 1..6> <seed> <log_path>
       native_hash --text <tier 1..6> <seed> [--dump-actions <path>]
       native_hash --certify";

fn write_log(path: &str, commands: &[Command]) -> Result<(), String> {
    let mut out = String::new();
    for cmd in commands {
        for &on in &cmd.on_ticks {
            out.push_str(&format!("{on} "));
        }
        out.push_str(&format!("{}\n", cmd.coast_ticks));
    }
    fs::write(path, out).map_err(|e| format!("failed to write log {path}: {e}"))
}

fn read_log(path: &str) -> Result<Vec<Command>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("failed to read log {path}: {e}"))?;
    let mut commands = Vec::new();
    for (line_no, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() != 17 {
            return Err(format!(
                "log {path}:{}: expected 17 integers, found {}",
                line_no + 1,
                parts.len()
            ));
        }
        let mut cmd = Command::default();
        for (i, slot) in cmd.on_ticks.iter_mut().enumerate() {
            *slot = parts[i]
                .parse::<u32>()
                .map_err(|_| format!("log {path}:{}: invalid u32 '{}'", line_no + 1, parts[i]))?;
        }
        cmd.coast_ticks = parts[16]
            .parse::<u32>()
            .map_err(|_| format!("log {path}:{}: invalid u32 '{}'", line_no + 1, parts[16]))?;
        commands.push(cmd);
    }
    Ok(commands)
}

fn run_certify() -> ExitCode {
    let mut total_pass = 0_u32;
    let mut total_runs = 0_u32;
    let mut all_ok = true;

    for tier in ALL_TIERS {
        let mut tier_pass = 0_u32;
        let mut max_turns = 0_u32;
        let mut max_ticks = 0_u64;
        let mut max_impulse = 0.0_f64;

        for seed in 0_u64..30 {
            total_runs += 1;
            let mut ep = Episode::new(tier, seed);
            let brief = *ep.brief();
            let mut pilot = ClassicalPilot::new(&brief);
            while ep.outcome().is_none() {
                let obs = ep.observe();
                let cmd = pilot.decide(&brief, &obs);
                // reason: ClassicalPilot must emit valid commands.
                let _ = ep.step_turn(cmd).expect("pilot command valid");
            }
            let m = ep.metrics();
            let ok = m.outcome == Some(TerminalOutcome::Docked)
                && m.holds_completed == [true, true, true]
                && m.safety_violations == 0;
            if ok {
                tier_pass += 1;
                total_pass += 1;
                if m.turns_taken > max_turns {
                    max_turns = m.turns_taken;
                }
                if m.elapsed_ticks > max_ticks {
                    max_ticks = m.elapsed_ticks;
                }
                if m.total_impulse_n_s > max_impulse {
                    max_impulse = m.total_impulse_n_s;
                }
            } else {
                all_ok = false;
                eprintln!(
                    "FAIL tier={tier:?} seed={seed} outcome={:?} holds={:?} violations={}",
                    m.outcome, m.holds_completed, m.safety_violations
                );
            }
        }
        println!(
            "certify tier={tier:?} docked={tier_pass}/30 max_turns={max_turns} max_ticks={max_ticks} max_impulse_ns={max_impulse:.1}"
        );
    }

    println!("certify total={total_pass}/{total_runs}");
    if all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// FNV-1a 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Folds `bytes` into the running FNV-1a 64-bit hash `hash`.
fn fnv1a_extend(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Renders the current display of `ep` at the brief's display precision.
fn render_display_text(ep: &Episode<IdssRevFRule>) -> Result<String, String> {
    let display = ep.observe();
    let mut text = String::new();
    render_display(&display, &ep.brief().display_precision, &mut text)
        .map_err(|err| format!("display render failed: {err:?}"))?;
    Ok(text)
}

/// Result of one text-driven closed-loop flight.
struct TextRun {
    /// Canonical summary, built from the same `Episode` the Wasm text path drives.
    summary: DockRunSummary,
    /// Rendered `Ticks` action line for each accepted turn, in order.
    actions: Vec<String>,
    /// FNV-1a 64 over the brief text, the display before the first turn, and the display after each accepted turn.
    text_fnv: u64,
}

/// Flies `(tier, seed)` with [`ClassicalPilot`] using text only: each display is rendered and
/// parsed back, and each command is rendered as `Ticks` text and parsed back before it is stepped.
fn run_text_closed_loop(tier: Tier, seed: u64) -> Result<TextRun, String> {
    let mut ep = Episode::<IdssRevFRule>::new(tier, seed);
    let brief = *ep.brief();
    let mut pilot = ClassicalPilot::new(&brief);

    let mut brief_text = String::new();
    render_brief(&brief, ActionEncoding::Ticks, &mut brief_text)
        .map_err(|err| format!("brief render failed: {err}"))?;
    let mut text_fnv = fnv1a_extend(FNV_OFFSET, brief_text.as_bytes());

    let mut display_text = render_display_text(&ep)?;
    text_fnv = fnv1a_extend(text_fnv, display_text.as_bytes());

    let mut log = Vec::new();
    let mut actions = Vec::new();
    while ep.outcome().is_none() {
        let parsed = parse_display(&display_text, &brief.display_precision)
            .map_err(|err| format!("display parse failed: {err:?}"))?;
        let cmd = pilot.decide(&brief, &parsed);

        let mut action = String::new();
        render_action(&cmd, ActionEncoding::Ticks, &mut action)
            .map_err(|err| format!("action render failed: {err:?}"))?;
        let typed = parse_action(&action, ActionEncoding::Ticks)
            .map_err(|err| format!("action parse failed for `{action}`: {err:?}"))?;
        ep.step_turn(typed)
            .map_err(|err| format!("step rejected `{action}`: {err:?}"))?;
        log.push(typed);
        actions.push(action);

        display_text = render_display_text(&ep)?;
        text_fnv = fnv1a_extend(text_fnv, display_text.as_bytes());
    }
    Ok(TextRun {
        summary: summarize_episode(&ep, log),
        actions,
        text_fnv,
    })
}

/// Runs the text-driven flight for `tier` and `seed`, optionally writes its action lines to
/// `dump_path`, and prints the canonical summary followed by the text hash.
fn run_text(tier: Tier, seed: u64, dump_path: Option<&str>) -> ExitCode {
    let run = match run_text_closed_loop(tier, seed) {
        Ok(run) => run,
        Err(err) => {
            eprintln!("native_hash: text run failed: {err}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(path) = dump_path {
        let mut out = String::new();
        for line in &run.actions {
            out.push_str(line);
            out.push('\n');
        }
        if let Err(err) = fs::write(path, out) {
            eprintln!("native_hash: failed to write action log {path}: {err}");
            return ExitCode::FAILURE;
        }
    }
    println!("{} text_fnv={:016x}", format_dock_summary(&run.summary), run.text_fnv);
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    match args.as_slice() {
        [flag] if flag == "--probe" => {
            println!("{:016x}", spacebench_wasm::ABI_PROBE);
            ExitCode::SUCCESS
        }
        [flag] if flag == "--certify" => run_certify(),
        [flag, tier_s, seed_s] if flag == "--dock" => {
            match (tier_s.parse::<u32>().ok().and_then(tier_from_u32), seed_s.parse::<u64>()) {
                (Some(tier), Ok(seed)) => {
                    let summary = run_dock_closed_loop(tier, seed);
                    println!("{}", format_dock_summary(&summary));
                    ExitCode::SUCCESS
                }
                _ => {
                    eprintln!("native_hash: tier must be 1..6 and seed must be a u64");
                    eprintln!("{USAGE}");
                    ExitCode::from(2)
                }
            }
        }
        [flag, tier_s, seed_s, dump_flag, log_path]
            if flag == "--dock" && dump_flag == "--dump-log" =>
        {
            match (tier_s.parse::<u32>().ok().and_then(tier_from_u32), seed_s.parse::<u64>()) {
                (Some(tier), Ok(seed)) => {
                    let summary = run_dock_closed_loop(tier, seed);
                    if let Err(err) = write_log(log_path, &summary.log) {
                        eprintln!("native_hash: {err}");
                        return ExitCode::FAILURE;
                    }
                    println!("{}", format_dock_summary(&summary));
                    ExitCode::SUCCESS
                }
                _ => {
                    eprintln!("native_hash: tier must be 1..6 and seed must be a u64");
                    eprintln!("{USAGE}");
                    ExitCode::from(2)
                }
            }
        }
        [flag, tier_s, seed_s, log_path] if flag == "--replay" => {
            match (tier_s.parse::<u32>().ok().and_then(tier_from_u32), seed_s.parse::<u64>()) {
                (Some(tier), Ok(seed)) => match read_log(log_path) {
                    Ok(cmds) => match run_dock_replay(tier, seed, &cmds) {
                        Ok(summary) => {
                            println!("{}", format_dock_summary(&summary));
                            ExitCode::SUCCESS
                        }
                        Err(err) => {
                            eprintln!("native_hash: replay rejected a command in {log_path}: {err:?}");
                            ExitCode::FAILURE
                        }
                    },
                    Err(err) => {
                        eprintln!("native_hash: {err}");
                        ExitCode::FAILURE
                    }
                },
                _ => {
                    eprintln!("native_hash: tier must be 1..6 and seed must be a u64");
                    eprintln!("{USAGE}");
                    ExitCode::from(2)
                }
            }
        }
        [flag, tier_s, seed_s] if flag == "--text" => {
            match (tier_s.parse::<u32>().ok().and_then(tier_from_u32), seed_s.parse::<u64>()) {
                (Some(tier), Ok(seed)) => run_text(tier, seed, None),
                _ => {
                    eprintln!("native_hash: tier must be 1..6 and seed must be a u64");
                    eprintln!("{USAGE}");
                    ExitCode::from(2)
                }
            }
        }
        [flag, tier_s, seed_s, dump_flag, path]
            if flag == "--text" && dump_flag == "--dump-actions" =>
        {
            match (tier_s.parse::<u32>().ok().and_then(tier_from_u32), seed_s.parse::<u64>()) {
                (Some(tier), Ok(seed)) => run_text(tier, seed, Some(path.as_str())),
                _ => {
                    eprintln!("native_hash: tier must be 1..6 and seed must be a u64");
                    eprintln!("{USAGE}");
                    ExitCode::from(2)
                }
            }
        }
        [seed, ticks] => match (seed.parse::<u32>(), ticks.parse::<u32>()) {
            (Ok(seed), Ok(ticks)) => {
                println!("{:016x}", spacebench_core::scripted_run(seed, ticks));
                ExitCode::SUCCESS
            }
            _ => {
                eprintln!("native_hash: seed and ticks must be whole numbers that fit in 32 bits");
                eprintln!("{USAGE}");
                ExitCode::from(2)
            }
        },
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
