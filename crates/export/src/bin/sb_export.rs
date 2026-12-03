//! `sb_export`: writes one versioned replay artifact for a flight (see the `spacebench_export`
//! crate documentation for the record layout).
//!
//! Contract status: argument grammar only. `main` is `todo!()`.
//!
//! Usage:
//!
//! ```text
//! sb_export --tier <1..6> --seed <u64> (--pilot classical|random | --commands <path>) --out <path>
//! ```
//!
//! `--tier` is the tier number from 1 to 6. `--seed` is the scenario seed. Give exactly one of
//! `--pilot classical`, `--pilot random` (the random pilot is seeded with the flight seed), or
//! `--commands <path>`, which names a command log read with `parse_command_log`. `--out` names the
//! JSON-lines file, which is overwritten.
//!
//! Exit status: 0 on success, 2 for an argument error, 1 for an I/O error, and 3 for a refused
//! command or a bad command log.

use spacebench_dock::{Command, Tier};
use spacebench_export::{parse_command_log, write_replay, ExportError, ReplaySource};
use std::ffi::OsString;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: sb_export --tier <1..6> --seed <u64> (--pilot classical|random | --commands <path>) --out <path>";

/// Where the commands come from, as named on the command line.
enum Source {
    Classical,
    Random,
    Commands(PathBuf),
}

/// The parsed command line.
struct Args {
    tier: Tier,
    seed: u64,
    source: Source,
    out: PathBuf,
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match parse_args(&args) {
        Ok(parsed) => run(&parsed),
        Err(message) => {
            eprintln!("sb_export: {message}");
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn parse_args(args: &[OsString]) -> Result<Args, String> {
    let mut tier: Option<Tier> = None;
    let mut seed: Option<u64> = None;
    let mut source: Option<Source> = None;
    let mut out: Option<PathBuf> = None;
    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        let flag = flag.to_str().ok_or("arguments must be valid UTF-8")?;
        let value = iter
            .next()
            .ok_or_else(|| format!("{flag} needs a value"))?;
        match flag {
            "--tier" => set_once(&mut tier, flag, parse_tier(value)?)?,
            "--seed" => set_once(&mut seed, flag, parse_seed(value)?)?,
            "--pilot" => set_source(&mut source, parse_pilot(value)?)?,
            "--commands" => set_source(&mut source, Source::Commands(PathBuf::from(value)))?,
            "--out" => set_once(&mut out, flag, PathBuf::from(value))?,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Args {
        tier: tier.ok_or("--tier is required")?,
        seed: seed.ok_or("--seed is required")?,
        source: source.ok_or("one of --pilot or --commands is required")?,
        out: out.ok_or("--out is required")?,
    })
}

fn set_once<T>(slot: &mut Option<T>, flag: &str, value: T) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("{flag} given twice"));
    }
    *slot = Some(value);
    Ok(())
}

fn set_source(slot: &mut Option<Source>, value: Source) -> Result<(), String> {
    if slot.is_some() {
        return Err("give exactly one of --pilot and --commands".to_string());
    }
    *slot = Some(value);
    Ok(())
}

fn parse_tier(value: &OsString) -> Result<Tier, String> {
    let text = value
        .to_str()
        .ok_or("--tier must be a number from 1 to 6")?;
    match text.parse::<u8>() {
        Ok(1) => Ok(Tier::Tier1),
        Ok(2) => Ok(Tier::Tier2),
        Ok(3) => Ok(Tier::Tier3),
        Ok(4) => Ok(Tier::Tier4),
        Ok(5) => Ok(Tier::Tier5),
        Ok(6) => Ok(Tier::Tier6),
        _ => Err("--tier must be a number from 1 to 6".to_string()),
    }
}

fn parse_seed(value: &OsString) -> Result<u64, String> {
    value
        .to_str()
        .and_then(|text| text.parse::<u64>().ok())
        .ok_or_else(|| "--seed must be an unsigned 64-bit decimal integer".to_string())
}

fn parse_pilot(value: &OsString) -> Result<Source, String> {
    match value.to_str() {
        Some("classical") => Ok(Source::Classical),
        Some("random") => Ok(Source::Random),
        _ => Err("--pilot must be classical or random".to_string()),
    }
}

fn run(args: &Args) -> ExitCode {
    match &args.source {
        Source::Classical => write_file(args, ReplaySource::Classical),
        Source::Random => write_file(args, ReplaySource::Random { seed: args.seed }),
        Source::Commands(path) => match load_commands(path) {
            Ok(commands) => write_file(args, ReplaySource::Commands(&commands)),
            Err(code) => code,
        },
    }
}

/// Reads and parses a command log. A read failure is an I/O error (1); a bad log is 3.
fn load_commands(path: &Path) -> Result<Vec<Command>, ExitCode> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        eprintln!("sb_export: cannot read {}: {error}", path.display());
        ExitCode::from(1)
    })?;
    parse_command_log(&text).map_err(|error| {
        eprintln!("sb_export: bad command log {}: {error:?}", path.display());
        ExitCode::from(3)
    })
}

/// Creates the output file, writes the replay and maps the result to an exit status.
fn write_file(args: &Args, source: ReplaySource<'_>) -> ExitCode {
    let file = match File::create(&args.out) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("sb_export: cannot create {}: {error}", args.out.display());
            return ExitCode::from(1);
        }
    };
    let mut writer = BufWriter::new(file);
    let result = write_replay(args.tier, args.seed, source, &mut writer);
    let flushed = writer.flush();
    match result {
        Ok(_) => match flushed {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("sb_export: cannot write {}: {error}", args.out.display());
                ExitCode::from(1)
            }
        },
        Err(ExportError::Io) => {
            eprintln!("sb_export: cannot write {}", args.out.display());
            ExitCode::from(1)
        }
        Err(ExportError::Command { turn, error }) => {
            eprintln!("sb_export: command for turn {turn} refused: {error:?}");
            ExitCode::from(3)
        }
        Err(ExportError::CommandLog { line, error }) => {
            eprintln!("sb_export: command log line {line}: {error:?}");
            ExitCode::from(3)
        }
    }
}
