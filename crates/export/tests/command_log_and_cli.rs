//! Tests of `parse_command_log` (skipped lines, CRLF endings, error line numbers) and of the
//! `sb_export` command line (exit statuses 0, 1, 2 and 3 and what each leaves on disk).

use spacebench_dock::{Command, Tier};
use spacebench_export::{parse_command_log, write_replay, ExportError, ReplaySource};
use spacebench_text::{render_action, ActionEncoding, ActionParseError};
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output};

fn must<T, E: Debug>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{what}: {error:?}"),
    }
}

/// A command with no pulses and the given coast.
fn coast(coast_ticks: u32) -> Command {
    Command {
        on_ticks: [0; 16],
        coast_ticks,
    }
}

/// A command with the given `(jet, ticks)` pulses and coast.
fn fire(pulses: &[(usize, u32)], coast_ticks: u32) -> Command {
    let mut cmd = coast(coast_ticks);
    for &(jet, ticks) in pulses {
        cmd.on_ticks[jet] = ticks;
    }
    cmd
}

/// Parses a log that must fail, and returns its 1-based line number and parse error.
fn parse_error(text: &str) -> (u32, ActionParseError) {
    match parse_command_log(text) {
        Err(ExportError::CommandLog { line, error }) => (line, error),
        other => panic!("expected a command log error for {text:?}, got {other:?}"),
    }
}

#[test]
fn blank_and_comment_lines_are_skipped() {
    let text = "# flight one\n\n   \t\ncoast 10\n# between the turns\n\nfire 0:7 3:9 coast 3\n\n";
    let cmds = must(parse_command_log(text), "parse_command_log");
    assert_eq!(cmds, vec![coast(10), fire(&[(0, 7), (3, 9)], 3)]);
}

#[test]
fn crlf_line_endings_are_accepted() {
    let text = "coast 10\r\n# note\r\n\r\nfire 1:9 coast 0\r\n";
    let cmds = must(parse_command_log(text), "parse_command_log");
    assert_eq!(cmds, vec![coast(10), fire(&[(1, 9)], 0)]);
}

#[test]
fn the_last_line_may_lack_its_newline() {
    assert_eq!(must(parse_command_log("coast 10"), "no newline"), vec![coast(10)]);
    assert_eq!(must(parse_command_log("coast 10\r"), "bare CR"), vec![coast(10)]);
}

#[test]
fn coast_zero_is_a_legal_action_in_a_log() {
    // Ticks encoding accepts a zero coast. The simulator refuses an all-zero command later.
    assert_eq!(must(parse_command_log("coast 0\n"), "coast 0"), vec![coast(0)]);
}

#[test]
fn empty_logs_give_no_commands() {
    assert!(must(parse_command_log(""), "empty log").is_empty());
    assert!(must(parse_command_log("# only a comment\n\n  \n"), "comments only").is_empty());
}

#[test]
fn line_numbers_count_the_skipped_lines() {
    // Lines 1, 2 and 4 are skipped. Line 5 is the first bad line, so line 6 is never read.
    let text = "# header\n\ncoast 10\n  \nfire 0 coast 1\ncoast 5\nbogus\n";
    assert_eq!(parse_error(text), (5, ActionParseError::BadPulse));
}

#[test]
fn the_first_bad_line_stops_the_read() {
    let text = "coast 1\nbogus\nfire 0 coast 1\n";
    assert_eq!(parse_error(text), (2, ActionParseError::UnknownKeyword));
}

#[test]
fn an_indented_hash_is_not_a_comment() {
    // Only a `#` in the first column is a comment. Here the `#` is the first token and fails.
    assert_eq!(parse_error("coast 1\n  # not skipped\n"), (2, ActionParseError::UnknownKeyword));
}

#[test]
fn each_bad_line_reports_its_parse_error() {
    let cases: [(&str, ActionParseError); 16] = [
        ("bogus", ActionParseError::UnknownKeyword),
        ("coast", ActionParseError::BadTicks),
        ("coast 01", ActionParseError::BadTicks),
        ("coast -1", ActionParseError::BadTicks),
        ("coast 4294967296", ActionParseError::BadTicks),
        ("coast 1 2", ActionParseError::TrailingText),
        ("fire coast 1", ActionParseError::MissingPulse),
        ("fire 0:7", ActionParseError::MissingCoast),
        ("fire 0 coast 1", ActionParseError::BadPulse),
        ("fire 16:5 coast 0", ActionParseError::BadJet),
        ("fire :7 coast 0", ActionParseError::BadJet),
        ("fire 0:0 coast 1", ActionParseError::ZeroPulse { jet: 0 }),
        ("fire 0:5 0:6 coast 0", ActionParseError::DuplicateJet { jet: 0 }),
        ("fire 0:7:1 coast 0", ActionParseError::BadTicks),
        ("fire 0:7 coast", ActionParseError::BadTicks),
        ("fire 0:7 coast 3 9", ActionParseError::TrailingText),
    ];
    for (text, error) in cases {
        assert_eq!(parse_error(text), (1, error), "line {text:?}");
    }
}

#[test]
fn rendered_commands_read_back_as_the_same_commands() {
    let cmds = [
        coast(0),
        coast(10),
        fire(&[(0, 7)], 0),
        fire(&[(15, 1), (2, 4000)], 4000),
    ];
    let mut log = String::new();
    for cmd in &cmds {
        must(render_action(cmd, ActionEncoding::Ticks, &mut log), "render_action");
        log.push('\n');
    }
    assert_eq!(must(parse_command_log(&log), "parse rendered log"), cmds.to_vec());
}

// ---------------------------------------------------------------------------------------------
// The sb_export command line.
// ---------------------------------------------------------------------------------------------

const BIN: &str = env!("CARGO_BIN_EXE_sb_export");

fn scratch_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("sb_export_test_{}_{name}", std::process::id()))
}

fn as_arg(path: &Path) -> &str {
    match path.to_str() {
        Some(text) => text,
        None => panic!("the path is not UTF-8: {path:?}"),
    }
}

/// A file in the temporary directory, unique to this process. It is removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let path = scratch_path(name);
        let _ = std::fs::remove_file(&path);
        Scratch(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn arg(&self) -> &str {
        as_arg(&self.0)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn cli(args: &[&str]) -> Output {
    must(Process::new(BIN).args(args).output(), "run sb_export")
}

fn assert_exit(output: &Output, expected: i32) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(expected), "stderr: {stderr}");
}

#[test]
fn exit_0_writes_the_same_bytes_as_write_replay() {
    let out = Scratch::new("classical.jsonl");
    let output = cli(&["--tier", "1", "--seed", "0", "--pilot", "classical", "--out", out.arg()]);
    assert_exit(&output, 0);
    let written = must(std::fs::read(out.path()), "read the output");
    let mut expected: Vec<u8> = Vec::new();
    must(
        write_replay(Tier::Tier1, 0, ReplaySource::Classical, &mut expected),
        "write_replay",
    );
    assert!(written == expected, "the file differs from write_replay ({} bytes)", written.len());
}

#[test]
fn exit_0_with_the_random_pilot_records_its_seed() {
    let out = Scratch::new("random.jsonl");
    let output = cli(&["--tier", "1", "--seed", "5", "--pilot", "random", "--out", out.arg()]);
    assert_exit(&output, 0);
    let text = must(std::fs::read_to_string(out.path()), "read the output");
    let header = must(text.lines().next().ok_or("no header line"), "header");
    assert!(header.contains("\"source\":\"random\""), "{header}");
    assert!(header.contains("\"random_seed\":\"5\""), "{header}");
    let mut expected: Vec<u8> = Vec::new();
    must(
        write_replay(Tier::Tier1, 5, ReplaySource::Random { seed: 5 }, &mut expected),
        "write_replay",
    );
    let written = must(std::fs::read(out.path()), "read the output");
    assert!(written == expected, "the file differs from write_replay");
}

#[test]
fn exit_0_replays_a_command_log_with_crlf_and_comments() {
    let log = Scratch::new("two_turns.txt");
    must(
        std::fs::write(log.path(), "# two turns\r\ncoast 10\r\n\r\nfire 0:7 coast 3\r\n"),
        "write the log",
    );
    let out = Scratch::new("commands.jsonl");
    let output = cli(&[
        "--tier",
        "1",
        "--seed",
        "0",
        "--commands",
        log.arg(),
        "--out",
        out.arg(),
    ]);
    assert_exit(&output, 0);
    let cmds = [coast(10), fire(&[(0, 7)], 3)];
    let mut expected: Vec<u8> = Vec::new();
    must(
        write_replay(Tier::Tier1, 0, ReplaySource::Commands(&cmds), &mut expected),
        "write_replay",
    );
    let written = must(std::fs::read(out.path()), "read the output");
    assert!(written == expected, "the file differs from write_replay");
    let text = must(String::from_utf8(written), "utf-8 output");
    let footer = must(text.lines().last().ok_or("no footer line"), "footer");
    assert!(footer.contains("\"outcome\":\"in_flight\""), "{footer}");
    assert!(footer.contains("\"turns\":2"), "{footer}");
}

#[test]
fn bad_arguments_exit_2_and_create_no_output() {
    let out = Scratch::new("args.jsonl");
    let o = out.arg();
    let cases: Vec<Vec<&str>> = vec![
        vec![],
        vec!["--tier", "1", "--seed", "0", "--pilot", "classical"],
        vec!["--tier", "7", "--seed", "0", "--pilot", "classical", "--out", o],
        vec!["--tier", "0", "--seed", "0", "--pilot", "classical", "--out", o],
        vec!["--tier", "1", "--tier", "2", "--seed", "0", "--pilot", "classical", "--out", o],
        vec!["--tier", "1", "--seed", "-1", "--pilot", "classical", "--out", o],
        vec!["--tier", "1", "--seed", "18446744073709551616", "--pilot", "classical", "--out", o],
        vec!["--tier", "1", "--seed", "0", "--pilot", "classical", "--commands", "x.txt", "--out", o],
        vec!["--tier", "1", "--seed", "0", "--pilot", "sideways", "--out", o],
        vec!["--tier", "1", "--seed", "0", "--pilot", "classical", "--bogus", "x", "--out", o],
        vec!["--tier"],
    ];
    for args in &cases {
        let output = cli(args);
        assert_exit(&output, 2);
        assert!(!out.path().exists(), "an argument error created the output: {args:?}");
    }
}

#[test]
fn unwritable_output_and_missing_log_exit_1() {
    let missing_dir = scratch_path("no_such_dir").join("out.jsonl");
    let output = cli(&[
        "--tier",
        "1",
        "--seed",
        "0",
        "--pilot",
        "classical",
        "--out",
        as_arg(&missing_dir),
    ]);
    assert_exit(&output, 1);

    let absent_log = Scratch::new("absent_log.txt");
    let out = Scratch::new("never.jsonl");
    let output = cli(&[
        "--tier",
        "1",
        "--seed",
        "0",
        "--commands",
        absent_log.arg(),
        "--out",
        out.arg(),
    ]);
    assert_exit(&output, 1);
    assert!(!out.path().exists(), "a missing log must not create the output");
}

#[test]
fn refused_commands_and_bad_logs_exit_3() {
    // The seed is the largest u64, so the run also shows that the seed was accepted. A zero
    // command is refused on turn 1, so the output keeps the header and the reset record only.
    let zero = Scratch::new("zero.txt");
    must(std::fs::write(zero.path(), "coast 0\n"), "write the log");
    let out = Scratch::new("refused.jsonl");
    let output = cli(&[
        "--tier",
        "1",
        "--seed",
        "18446744073709551615",
        "--commands",
        zero.arg(),
        "--out",
        out.arg(),
    ]);
    assert_exit(&output, 3);
    let text = must(std::fs::read_to_string(out.path()), "read the partial output");
    assert_eq!(text.lines().count(), 2, "header and reset only:\n{text}");
    assert!(text.lines().all(|line| !line.contains("\"record\":\"footer\"")), "no footer");

    // A bad log is read before the output file is created, so no file appears.
    let bad = Scratch::new("bad.txt");
    must(std::fs::write(bad.path(), "coast 1\nbogus\n"), "write the log");
    let never = Scratch::new("bad_out.jsonl");
    let output = cli(&[
        "--tier",
        "1",
        "--seed",
        "0",
        "--commands",
        bad.arg(),
        "--out",
        never.arg(),
    ]);
    assert_exit(&output, 3);
    assert!(!never.path().exists(), "a bad log must not create the output");
}
