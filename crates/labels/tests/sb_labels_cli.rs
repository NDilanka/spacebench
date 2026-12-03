//! Tests for the `sb_labels` binary: exit statuses, the flight CSV, the decision JSON lines, and
//! the independence of the output files from the thread count.
//!
//! The expected CSV header and decision keys are written here from the contract text, not
//! imported from the binary. The outputs go under `CARGO_TARGET_TMPDIR`, which Cargo places under
//! the worktree's `target/`. The slow runs are `#[ignore]` tests; run them with
//! `cargo test --release --locked -p spacebench-labels -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output};

use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::{Command, Episode, Tier};
use spacebench_labels::reference_flight;
use spacebench_text::{ActionEncoding, parse_action, parse_display};

/// The binary under test. Cargo builds it for the integration tests of this package.
const BIN: &str = env!("CARGO_BIN_EXE_sb_labels");

/// The CSV header row, as the contract lists its columns.
const HEADER: &str = "tier,seed,teacher,encoding,strict,outcome,turns,ticks,impulse_n_s,\
holds_completed,safety_violations,reference_turns,config_hash,truth_hash,display_hash,\
command_hash,outcome_hash";

/// The keys of a decision line, in the order the contract lists them.
const DECISION_KEYS: [&str; 6] = ["tier", "seed", "turn", "display", "action", "teacher"];

/// A fresh directory for one test's outputs, under `CARGO_TARGET_TMPDIR`.
fn out_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sb_labels_cli")
        .join(name);
    // reason: the directory is under Cargo's target tmp directory, which the test may write to.
    std::fs::create_dir_all(&dir).expect("cannot create the test output directory");
    dir
}

fn run_cli(args: &[String]) -> Output {
    // reason: the binary is built for this test target, so it can be started.
    Process::new(BIN)
        .args(args)
        .output()
        .expect("cannot start sb_labels")
}

/// Runs the binary with `args`, asserts that it exits 0 and prints nothing on standard output,
/// and returns its standard error.
fn run_ok(args: &[String]) -> String {
    let output = run_cli(args);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(0), "{args:?} failed:\n{stderr}");
    assert!(
        output.stdout.is_empty(),
        "{args:?} wrote to standard output"
    );
    stderr
}

/// The arguments of a flight run. The flight file is `out/flights.csv`, and the decision file,
/// when `decisions` is true, is `out/decisions.jsonl`. Seeds run from `seeds.0` for `seeds.1`.
fn run_args(
    out: &Path,
    teacher: &str,
    tiers: &str,
    seeds: (u64, u64),
    threads: usize,
    encoding: &str,
    decisions: bool,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--teacher".into(),
        teacher.into(),
        "--tiers".into(),
        tiers.into(),
        "--seed-start".into(),
        seeds.0.to_string(),
        "--seed-count".into(),
        seeds.1.to_string(),
        "--threads".into(),
        threads.to_string(),
        "--encoding".into(),
        encoding.into(),
        "--flights".into(),
        out.join("flights.csv").display().to_string(),
    ];
    if decisions {
        args.push("--decisions".into());
        args.push(out.join("decisions.jsonl").display().to_string());
    }
    args
}

fn read_file(path: &Path) -> Vec<u8> {
    // reason: the binary wrote this file earlier in the same test, so it exists when the test is run.
    std::fs::read(path).expect("cannot read an output file")
}

fn read_text(path: &Path) -> String {
    match String::from_utf8(read_file(path)) {
        Ok(text) => text,
        Err(_) => panic!("{} is not UTF-8", path.display()),
    }
}

/// The progress lines of a run: one per finished flight, numbered `done/total`.
fn progress_lines(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter(|line| line.starts_with("sb_labels: "))
        .collect()
}

/// Checks that there is exactly one progress line per flight and that the done counts are
/// `1..=total`, each once.
fn check_progress(stderr: &str, total: usize) {
    let lines = progress_lines(stderr);
    assert_eq!(
        lines.len(),
        stderr.lines().count(),
        "stderr has lines other than progress lines:\n{stderr}"
    );
    assert_eq!(
        lines.len(),
        total,
        "one progress line per flight:\n{stderr}"
    );
    let mut done: Vec<usize> = lines
        .iter()
        .filter_map(|line| {
            line.strip_prefix("sb_labels: ")?
                .split('/')
                .next()?
                .parse()
                .ok()
        })
        .collect();
    done.sort_unstable();
    assert_eq!(done, (1..=total).collect::<Vec<_>>(), "progress counts");
}

/// A value of the flat JSON objects the binary writes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum JsonValue {
    Number(String),
    Text(String),
}

fn expect_char(chars: &[char], pos: &mut usize, want: char) -> Result<(), String> {
    if chars.get(*pos) == Some(&want) {
        *pos += 1;
        Ok(())
    } else {
        Err(format!("expected {want:?} at position {}", *pos))
    }
}

/// Reads a JSON string starting at `pos`, undoing the escapes the contract allows.
fn read_json_string(chars: &[char], pos: &mut usize) -> Result<String, String> {
    expect_char(chars, pos, '"')?;
    let mut out = String::new();
    loop {
        let Some(&ch) = chars.get(*pos) else {
            return Err("unterminated string".to_string());
        };
        *pos += 1;
        match ch {
            '"' => return Ok(out),
            '\\' => {
                let Some(&escape) = chars.get(*pos) else {
                    return Err("backslash at the end of the line".to_string());
                };
                *pos += 1;
                match escape {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let digits: String = chars
                            .get(*pos..*pos + 4)
                            .ok_or("short \\u escape")?
                            .iter()
                            .collect();
                        *pos += 4;
                        let code = u32::from_str_radix(&digits, 16)
                            .map_err(|err| format!("bad \\u escape {digits:?}: {err}"))?;
                        out.push(char::from_u32(code).ok_or("\\u escape is not a character")?);
                    }
                    other => return Err(format!("unknown escape \\{other}")),
                }
            }
            ch if (ch as u32) < 0x20 => {
                return Err("raw control character inside a string".to_string());
            }
            ch => out.push(ch),
        }
    }
}

/// Parses one flat JSON object, returning its fields in the order they appear.
fn parse_flat_object(line: &str) -> Result<Vec<(String, JsonValue)>, String> {
    let chars: Vec<char> = line.chars().collect();
    let mut pos = 0usize;
    expect_char(&chars, &mut pos, '{')?;
    let mut fields = Vec::new();
    loop {
        let key = read_json_string(&chars, &mut pos)?;
        expect_char(&chars, &mut pos, ':')?;
        let value = if chars.get(pos) == Some(&'"') {
            JsonValue::Text(read_json_string(&chars, &mut pos)?)
        } else {
            let start = pos;
            while chars.get(pos).is_some_and(|ch| ch.is_ascii_digit()) {
                pos += 1;
            }
            if start == pos {
                return Err(format!("expected a number at position {pos}"));
            }
            JsonValue::Number(chars[start..pos].iter().collect())
        };
        fields.push((key, value));
        match chars.get(pos) {
            Some(',') => pos += 1,
            Some('}') => {
                pos += 1;
                break;
            }
            _ => return Err(format!("expected ',' or '}}' at position {pos}")),
        }
    }
    if pos != chars.len() {
        return Err(format!("text after the object at position {pos}"));
    }
    Ok(fields)
}

fn number_of(value: &JsonValue) -> &str {
    match value {
        JsonValue::Number(digits) => digits,
        JsonValue::Text(text) => panic!("expected a number, found the string {text:?}"),
    }
}

fn text_of(value: &JsonValue) -> &str {
    match value {
        JsonValue::Text(text) => text,
        JsonValue::Number(digits) => panic!("expected a string, found the number {digits}"),
    }
}

/// One decision line, parsed back.
struct Decision {
    tier: Tier,
    seed: u64,
    turn: u32,
    action: Command,
    teacher: Command,
}

/// Parses one decision line and checks its keys, its display, its action in `encoding`, and its
/// teacher in `Ticks`.
fn parse_decision(index: usize, line: &str, encoding: ActionEncoding) -> Decision {
    assert!(
        line.chars().all(|ch| ch as u32 >= 0x20),
        "decision line {index} has a raw control character"
    );
    let fields = match parse_flat_object(line) {
        Ok(fields) => fields,
        Err(err) => panic!("decision line {index} is not a flat JSON object: {err}\n{line}"),
    };
    let keys: Vec<&str> = fields.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        keys, DECISION_KEYS,
        "decision line {index}: keys and their order"
    );

    let tier_number = number_of(&fields[0].1).parse::<usize>().unwrap_or(0);
    assert!(
        (1..=6).contains(&tier_number),
        "decision line {index}: tier {tier_number} is not in 1 to 6"
    );
    let tier = ALL_TIERS[tier_number - 1];

    let seed_text = text_of(&fields[1].1);
    assert!(
        !seed_text.is_empty() && seed_text.bytes().all(|byte| byte.is_ascii_digit()),
        "decision line {index}: seed {seed_text:?} is not a decimal string"
    );
    let seed = match seed_text.parse::<u64>() {
        Ok(seed) => seed,
        Err(err) => panic!("decision line {index}: seed {seed_text:?}: {err}"),
    };
    let turn = match number_of(&fields[2].1).parse::<u32>() {
        Ok(turn) => turn,
        Err(err) => panic!("decision line {index}: turn: {err}"),
    };

    // The display is parsed with the precision of the flight's own brief.
    let precision = Episode::new(tier, seed).brief().display_precision;
    if let Err(err) = parse_display(text_of(&fields[3].1), &precision) {
        panic!("decision line {index}: display does not parse: {err:?}");
    }
    let action = match parse_action(text_of(&fields[4].1), encoding) {
        Ok(action) => action,
        Err(err) => panic!("decision line {index}: action does not parse: {err:?}"),
    };
    let teacher = match parse_action(text_of(&fields[5].1), ActionEncoding::Ticks) {
        Ok(teacher) => teacher,
        Err(err) => panic!("decision line {index}: teacher does not parse under Ticks: {err:?}"),
    };
    Decision {
        tier,
        seed,
        turn,
        action,
        teacher,
    }
}

/// The rows of a flight CSV, after the header, each split into its 17 fields.
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    assert!(
        text.ends_with('\n'),
        "the flight file must end with a line break"
    );
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some(HEADER), "the CSV header");
    lines
        .map(|line| {
            let fields: Vec<String> = line.split(',').map(str::to_string).collect();
            assert_eq!(
                fields.len(),
                17,
                "CSV row {line:?} has the wrong number of columns"
            );
            fields
        })
        .collect()
}

/// Parses every decision line of a run and checks that they match the flight rows: each flight
/// has as many decision lines as its `turns` column, and they run turn 0, 1, ... in flight order.
fn check_decisions(
    decision_text: &str,
    flight_text: &str,
    encoding: ActionEncoding,
) -> Vec<Decision> {
    assert!(
        decision_text.is_empty() || decision_text.ends_with('\n'),
        "the decision file must end with a line break"
    );
    let decisions: Vec<Decision> = decision_text
        .lines()
        .enumerate()
        .map(|(index, line)| parse_decision(index, line, encoding))
        .collect();
    let mut cursor = 0usize;
    for row in csv_rows(flight_text) {
        let turns: usize = row[6].parse().unwrap_or(usize::MAX);
        for turn in 0..turns {
            let decision = match decisions.get(cursor) {
                Some(decision) => decision,
                None => panic!("the decision file ends before flight {row:?}"),
            };
            assert_eq!(decision.tier as u32, row[0].parse::<u32>().unwrap_or(0));
            assert_eq!(decision.seed.to_string(), row[1], "flight order");
            assert_eq!(
                decision.turn as usize, turn,
                "turn numbers of flight {row:?}"
            );
            cursor += 1;
        }
    }
    assert_eq!(
        cursor,
        decisions.len(),
        "decision lines beyond the last flight"
    );
    decisions
}

#[test]
fn argument_errors_exit_with_status_2_and_create_no_output() {
    let out = out_dir("argument_errors");
    let flights = out.join("flights.csv");
    let decisions = out.join("decisions.jsonl");
    let flights_arg = flights.display().to_string();
    let tail = "--tiers 1 --seed-start 0 --seed-count 1 --threads 1";
    let with_flights = |line: &str| -> Vec<String> {
        let mut args: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        args.push("--flights".into());
        args.push(flights_arg.clone());
        args
    };
    let cases: Vec<(&str, Vec<String>)> = vec![
        ("no arguments", Vec::new()),
        (
            "no --flights",
            format!("--teacher classical {tail}")
                .split_whitespace()
                .map(str::to_string)
                .collect(),
        ),
        (
            "unknown teacher",
            with_flights(&format!("--teacher bogus {tail}")),
        ),
        ("rule:0", with_flights(&format!("--teacher rule:0 {tail}"))),
        (
            "rule with no digits",
            with_flights(&format!("--teacher rule: {tail}")),
        ),
        (
            "rule multiplier out of u32 range",
            with_flights(&format!("--teacher rule:4294967296 {tail}")),
        ),
        (
            "tier 0",
            with_flights("--teacher classical --tiers 0 --seed-start 0 --seed-count 1 --threads 1"),
        ),
        (
            "tier 7",
            with_flights("--teacher classical --tiers 7 --seed-start 0 --seed-count 1 --threads 1"),
        ),
        (
            "repeated tier",
            with_flights(
                "--teacher classical --tiers 1,1 --seed-start 0 --seed-count 1 --threads 1",
            ),
        ),
        (
            "empty tier entry",
            with_flights(
                "--teacher classical --tiers 1, --seed-start 0 --seed-count 1 --threads 1",
            ),
        ),
        (
            "tier not a number",
            with_flights(
                "--teacher classical --tiers 1,x --seed-start 0 --seed-count 1 --threads 1",
            ),
        ),
        (
            "seed-count 0",
            with_flights("--teacher classical --tiers 1 --seed-start 0 --seed-count 0 --threads 1"),
        ),
        (
            "negative seed-start",
            with_flights(
                "--teacher classical --tiers 1 --seed-start -1 --seed-count 1 --threads 1",
            ),
        ),
        (
            "seed range overflows u64",
            with_flights(
                "--teacher classical --tiers 1 --seed-start 18446744073709551615 --seed-count 2 --threads 1",
            ),
        ),
        (
            "threads 0",
            with_flights("--teacher classical --tiers 1 --seed-start 0 --seed-count 1 --threads 0"),
        ),
        (
            "threads not a number",
            with_flights(
                "--teacher classical --tiers 1 --seed-start 0 --seed-count 1 --threads four",
            ),
        ),
        (
            "unknown encoding",
            with_flights(&format!("--teacher classical {tail} --encoding bogus")),
        ),
        (
            "unknown flag",
            with_flights(&format!("--teacher classical {tail} --frobnicate 1")),
        ),
        (
            "flag with no value",
            vec![
                "--teacher".into(),
                "classical".into(),
                "--flights".into(),
                flights_arg.clone(),
                "--threads".into(),
            ],
        ),
        (
            "repeated flag",
            with_flights(&format!("--teacher classical {tail} --threads 1")),
        ),
    ];
    for (case, args) in cases {
        // reason: removing an output left by an earlier run is only a precaution; a missing file is fine.
        let _ = std::fs::remove_file(&flights);
        // reason: as above, for the decision file.
        let _ = std::fs::remove_file(&decisions);
        let output = run_cli(&args);
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{case}: exit status\n{stderr}"
        );
        assert!(
            stderr.contains("usage:"),
            "{case}: the usage line is printed\n{stderr}"
        );
        assert!(!flights.exists(), "{case}: the flight file was created");
        assert!(!decisions.exists(), "{case}: the decision file was created");
    }
}

#[test]
fn an_unwritable_flight_file_exits_with_status_1() {
    let out = out_dir("io_error");
    let missing_dir = out.join("no-such-directory").join("flights.csv");
    let args: Vec<String> = vec![
        "--teacher".into(),
        "classical".into(),
        "--tiers".into(),
        "1".into(),
        "--seed-start".into(),
        "0".into(),
        "--seed-count".into(),
        "1".into(),
        "--threads".into(),
        "1".into(),
        "--flights".into(),
        missing_dir.display().to_string(),
    ];
    let output = run_cli(&args);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "exit status\n{stderr}");
    assert!(
        stderr.contains("cannot create"),
        "the error names the file\n{stderr}"
    );
}

#[test]
fn tier1_seed0_classical_row_matches_the_pinned_values_and_the_decision_contract() {
    let out = out_dir("tier1_seed0_classical");
    let stderr = run_ok(&run_args(&out, "classical", "1", (0, 1), 1, "ticks", true));
    check_progress(&stderr, 1);

    let flight_text = read_text(&out.join("flights.csv"));
    let rows = csv_rows(&flight_text);
    assert_eq!(rows.len(), 1, "one flight row");
    // reason: the tests use seed 0 of Tier 1, which the classical pilot docks with all holds.
    let reference =
        reference_flight(Tier::Tier1, 0).expect("classical Tier 1 seed 0 is a strict success");
    let impulse = format!("{}", reference.impulse_n_s);
    let expected: Vec<String> = [
        "1",
        "0",
        "classical",
        "ticks",
        "1",
        "docked",
        "332",
        "85529",
        impulse.as_str(),
        "7",
        "0",
        "",
        "7f3a9208632078b5",
        "f8b75dc385d9d9e0",
        "99a1ad9c44fed90e",
        "c0c4d7890b4dc09a",
        "7998f479f37da269",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    assert_eq!(
        rows[0], expected,
        "the row against the pinned Tier 1 seed 0 values"
    );

    let decision_text = read_text(&out.join("decisions.jsonl"));
    let decisions = check_decisions(&decision_text, &flight_text, ActionEncoding::Ticks);
    assert_eq!(decisions.len(), 332, "one decision line per accepted turn");
    for decision in &decisions {
        assert_eq!(
            decision.action, decision.teacher,
            "turn {}: the classical teacher changes nothing",
            decision.turn
        );
    }
}

#[test]
fn ladder16_run_writes_ladder_actions_and_teacher_in_ticks() {
    let out = out_dir("tier1_seed0_rule4_ladder16");
    let stderr = run_ok(&run_args(&out, "rule:4", "1", (0, 1), 1, "ladder16", true));
    check_progress(&stderr, 1);

    let flight_text = read_text(&out.join("flights.csv"));
    let rows = csv_rows(&flight_text);
    assert_eq!(rows[0][2], "rule:4", "teacher column");
    assert_eq!(rows[0][3], "ladder16", "encoding column");

    let decision_text = read_text(&out.join("decisions.jsonl"));
    let decisions = check_decisions(&decision_text, &flight_text, ActionEncoding::Ladder16);
    assert!(!decisions.is_empty(), "the flight wrote no decisions");
}

/// Runs the same flights on one thread and on four, and checks that both output files are
/// byte-identical and that each run printed one progress line per flight.
fn assert_identical_across_threads(
    name: &str,
    teacher: &str,
    tiers: &str,
    seed_count: u64,
    encoding: &str,
) {
    let one = out_dir(&format!("{name}_threads1"));
    let four = out_dir(&format!("{name}_threads4"));
    let total = tiers.split(',').count() * seed_count as usize;
    let stderr_one = run_ok(&run_args(
        &one,
        teacher,
        tiers,
        (2000, seed_count),
        1,
        encoding,
        true,
    ));
    let stderr_four = run_ok(&run_args(
        &four,
        teacher,
        tiers,
        (2000, seed_count),
        4,
        encoding,
        true,
    ));
    check_progress(&stderr_one, total);
    check_progress(&stderr_four, total);
    for file in ["flights.csv", "decisions.jsonl"] {
        let single = read_file(&one.join(file));
        let quad = read_file(&four.join(file));
        assert!(!single.is_empty(), "{name}: {file} is empty");
        assert!(
            single == quad,
            "{name}: {file} differs between --threads 1 and --threads 4"
        );
    }
    let flight_text = read_text(&one.join("flights.csv"));
    let rows = csv_rows(&flight_text);
    assert_eq!(rows.len(), total, "{name}: one CSV row per flight");
    let encoding_of = if encoding == "ladder16" {
        ActionEncoding::Ladder16
    } else {
        ActionEncoding::Ticks
    };
    let decision_text = read_text(&one.join("decisions.jsonl"));
    check_decisions(&decision_text, &flight_text, encoding_of);
}

#[test]
fn one_and_four_threads_write_identical_files() {
    assert_identical_across_threads("tier12_classical", "classical", "1,2", 2, "ticks");
}

#[test]
#[ignore = "flies 24 flights twice; run with `cargo test --release --locked -p spacebench-labels -- --ignored`"]
fn one_and_four_threads_write_identical_files_for_all_tiers_with_rule4_on_ladder16() {
    assert_identical_across_threads(
        "all_tiers_rule4_ladder16",
        "rule:4",
        "1,2,3,4,5,6",
        2,
        "ladder16",
    );
}

#[test]
#[ignore = "runs the budget oracle on two flights twice; run with `cargo test --release --locked -p spacebench-labels -- --ignored`"]
fn one_and_four_threads_write_identical_files_for_the_oracle() {
    assert_identical_across_threads("oracle_tier1", "oracle", "1", 2, "ticks");
}
