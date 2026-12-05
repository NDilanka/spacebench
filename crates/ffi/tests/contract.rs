//! Contract tests for the C ABI of `spacebench-dock-ffi`, called the way C calls it: raw pointers,
//! the same exports, the `rlib` build of this crate.
//!
//! Every `unsafe` call sits in one of the private `raw_*` wrappers below, with its reason beside
//! it. Expected values come from the contract in `crates/ffi/src/lib.rs`, from the pinned hashes of
//! the order, and from the label tools of `spacebench-labels`.

use std::mem::{offset_of, size_of};
use std::ptr;
use std::sync::Barrier;
use std::thread;

use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::{ClassicalPilot, Command, Episode, EpisodeHashes, Pilot, PublicBrief, Tier};
use spacebench_dock_ffi::{
    SB_ENCODING_LADDER16, SB_ENCODING_TICKS, SB_ERR_ACTION_PARSE, SB_ERR_BAD_ARGUMENT,
    SB_ERR_BAD_HANDLE, SB_ERR_BUFFER_TOO_SMALL, SB_ERR_COMMAND, SB_ERR_EPISODE_ENDED,
    SB_ERR_NO_REFERENCE, SB_ERR_NO_TEACHER, SB_ERR_NOT_UTF8, SB_ERR_NULL_POINTER, SB_ERR_PANIC,
    SB_ERR_TABLE_FULL, SB_FLAG_TEACHER, SB_MAX_HANDLES, SB_OK, SB_TEACHER_BUDGET_ORACLE,
    SB_TEACHER_CLASSICAL, SB_TEACHER_COAST_RULE, SbHashes, SbMetrics, SbTurn, sb_abi_version,
    sb_brief_text, sb_clone, sb_display_text, sb_free, sb_hashes, sb_metrics, sb_new,
    sb_status_text, sb_step_text, sb_teacher_action_text,
};
use spacebench_labels::{
    DEFAULT_ORACLE_BUDGET, DecisionRecord, MAX_TURNS_PER_FLIGHT, Teacher, fly, reference_flight,
};
use spacebench_text::{ActionEncoding, parse_display, render_action};

const ENC_T: u32 = SB_ENCODING_TICKS;
const ENC_L: u32 = SB_ENCODING_LADDER16;
const CLASSICAL: u32 = SB_TEACHER_CLASSICAL;
const COAST: u32 = SB_TEACHER_COAST_RULE;
const BUDGET: u32 = SB_TEACHER_BUDGET_ORACLE;
const FLAG: u32 = SB_FLAG_TEACHER;

/// The value of an out turn that no export wrote, so an untouched `*out` shows as this value.
const SENTINEL: SbTurn = SbTurn {
    elapsed_turn_ticks: u32::MAX,
    interrupt: -99,
    interrupt_arg: -99,
    outcome: -99,
    detail: -99,
};

const BLANK_METRICS: SbMetrics = SbMetrics {
    elapsed_ticks: 0,
    total_impulse_n_s: 0.0,
    remaining_impulse_n_s: 0.0,
    turns_taken: 0,
    safety_violations: 0,
    outcome: -99,
    holds_completed: [0; 3],
    strict_success: 0,
};

const BLANK_HASHES: SbHashes = SbHashes {
    config: 0,
    truth: 0,
    display: 0,
    command: 0,
    outcome: 0,
};

/// The pinned flights: classical teacher, seed 0, each tier docks with three holds and no violation.
struct Pin {
    ticks: u64,
    turns: u32,
    config: &'static str,
    truth: &'static str,
    display: &'static str,
    command: &'static str,
    outcome: &'static str,
}

const PINS: [Pin; 6] = [
    Pin {
        ticks: 85529,
        turns: 332,
        config: "7f3a9208632078b5",
        truth: "f8b75dc385d9d9e0",
        display: "99a1ad9c44fed90e",
        command: "c0c4d7890b4dc09a",
        outcome: "7998f479f37da269",
    },
    Pin {
        ticks: 88764,
        turns: 347,
        config: "14543565e542a8df",
        truth: "bbd5555ee3aee67f",
        display: "283f4adc73773783",
        command: "bf0b55def95b7d12",
        outcome: "cac6759d411314e4",
    },
    Pin {
        ticks: 89276,
        turns: 349,
        config: "85121f646b69a479",
        truth: "ed1d715a8dbbb40b",
        display: "fe9ca6c15401ee03",
        command: "763a5a6f01b91a56",
        outcome: "d83e19c13ae3d0cb",
    },
    Pin {
        ticks: 87930,
        turns: 360,
        config: "2e39aa2bafbcb172",
        truth: "ccc1e44a26d068d8",
        display: "1b77036fb0013ca0",
        command: "fb16e91521c6c500",
        outcome: "bcd8f340537da331",
    },
    Pin {
        ticks: 90876,
        turns: 358,
        config: "eb5479a1c641c89c",
        truth: "98be11f7ad49e4f8",
        display: "c52e09485a1e5207",
        command: "1b9560ac17d36613",
        outcome: "84db01d8ffed216f",
    },
    Pin {
        ticks: 95373,
        turns: 415,
        config: "a0609fb41265648d",
        truth: "fef658d54898e6b3",
        display: "17abe8b625560741",
        command: "150595d26c2569e9",
        outcome: "0116e82ef7078dbd",
    },
];

/// Action texts that fail to parse, with the encoding and the `SbTurn.detail` of each.
const PARSE_CASES: &[(&str, u32, i32)] = &[
    ("", ENC_T, 1),
    ("hold 5", ENC_T, 2),
    ("fire coast 5", ENC_T, 3),
    ("fire 0 coast 5", ENC_T, 4),
    ("fire 16:7 coast 5", ENC_T, 5),
    ("fire 0:7 0:9 coast 5", ENC_T, 6),
    ("coast 05", ENC_T, 7),
    ("coast", ENC_T, 7),
    ("fire 0:0 coast 5", ENC_T, 8),
    ("fire 0:7", ENC_T, 9),
    ("coast 5 extra", ENC_T, 10),
    ("fire 0:8 coast 0", ENC_L, 11),
    ("fire 0:7 coast 1", ENC_L, 12),
];

/// Commands the simulator refuses, with the `SbTurn.detail` of each. Ticks encoding.
const COMMAND_CASES: &[(&str, i32)] = &[
    ("coast 0", 1),
    ("fire 0:3 coast 5", 2),
    ("fire 0:4294967295 coast 1", 3),
    ("coast 4001", 4),
];

/// The statuses that take no detail, `SB_OK` included.
const PLAIN_STATUSES: [i32; 11] = [
    SB_OK,
    SB_ERR_BAD_HANDLE,
    SB_ERR_NULL_POINTER,
    SB_ERR_BUFFER_TOO_SMALL,
    SB_ERR_BAD_ARGUMENT,
    SB_ERR_NOT_UTF8,
    SB_ERR_PANIC,
    SB_ERR_TABLE_FULL,
    SB_ERR_NO_TEACHER,
    SB_ERR_NO_REFERENCE,
    SB_ERR_EPISODE_ENDED,
];

// ---- raw wrappers: each `unsafe` call is here, with its reason ----

fn raw_new(tier: u32, seed: u64, flags: u32, out: *mut u64) -> i32 {
    // reason: `out` is null or valid for one u64 write, as sb_new requires.
    unsafe { sb_new(tier, seed, flags, out) }
}

fn raw_clone(handle: u64, out: *mut u64) -> i32 {
    // reason: `out` is null or valid for one u64 write, as sb_clone requires.
    unsafe { sb_clone(handle, out) }
}

fn raw_free(handle: u64) -> i32 {
    sb_free(handle)
}

fn raw_brief(handle: u64, encoding: u32, buf: *mut u8, cap: usize, out_len: *mut usize) -> i32 {
    // reason: `buf` is null or valid for `cap` writes, and `out_len` is null or valid for one write.
    unsafe { sb_brief_text(handle, encoding, buf, cap, out_len) }
}

fn raw_display(handle: u64, buf: *mut u8, cap: usize, out_len: *mut usize) -> i32 {
    // reason: `buf` is null or valid for `cap` writes, and `out_len` is null or valid for one write.
    unsafe { sb_display_text(handle, buf, cap, out_len) }
}

fn raw_teacher(
    handle: u64,
    teacher: u32,
    param: u32,
    encoding: u32,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    // reason: `buf` is null or valid for `cap` writes, and `out_len` is null or valid for one write.
    unsafe { sb_teacher_action_text(handle, teacher, param, encoding, buf, cap, out_len) }
}

fn raw_status(status: i32, detail: i32, buf: *mut u8, cap: usize, out_len: *mut usize) -> i32 {
    // reason: `buf` is null or valid for `cap` writes, and `out_len` is null or valid for one write.
    unsafe { sb_status_text(status, detail, buf, cap, out_len) }
}

fn raw_step(handle: u64, encoding: u32, action: *const u8, len: usize, out: *mut SbTurn) -> i32 {
    // reason: `action` is null or valid for `len` reads, and `out` is null or valid for one write.
    unsafe { sb_step_text(handle, encoding, action, len, out) }
}

fn raw_metrics(handle: u64, out: *mut SbMetrics) -> i32 {
    // reason: `out` is null or valid for one SbMetrics write, as sb_metrics requires.
    unsafe { sb_metrics(handle, out) }
}

fn raw_hashes(handle: u64, out: *mut SbHashes) -> i32 {
    // reason: `out` is null or valid for one SbHashes write, as sb_hashes requires.
    unsafe { sb_hashes(handle, out) }
}

// ---- helpers ----

fn expect_ok<T>(result: Result<T, i32>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(status) => panic!("{what} failed with status {status}"),
    }
}

fn tier_of(code: u32) -> Tier {
    ALL_TIERS[(code - 1) as usize]
}

fn new_handle(tier: u32, seed: u64, flags: u32) -> u64 {
    let mut handle = 0u64;
    let status = raw_new(tier, seed, flags, &mut handle);
    assert_eq!(status, SB_OK, "sb_new({tier}, {seed}, {flags})");
    handle
}

fn clone_handle(handle: u64) -> u64 {
    let mut copy = 0u64;
    let status = raw_clone(handle, &mut copy);
    assert_eq!(status, SB_OK, "sb_clone");
    copy
}

fn metrics(handle: u64) -> SbMetrics {
    let mut out = BLANK_METRICS;
    let status = raw_metrics(handle, &mut out);
    assert_eq!(status, SB_OK, "sb_metrics");
    out
}

fn hashes(handle: u64) -> SbHashes {
    let mut out = BLANK_HASHES;
    let status = raw_hashes(handle, &mut out);
    assert_eq!(status, SB_OK, "sb_hashes");
    out
}

/// Steps `handle` and returns the status with the turn written to `*out`, which is `SENTINEL`
/// when the call left it untouched.
fn step_with(handle: u64, encoding: u32, action: &[u8]) -> (i32, SbTurn) {
    let mut out = SENTINEL;
    let status = raw_step(handle, encoding, action.as_ptr(), action.len(), &mut out);
    (status, out)
}

fn step_ok(handle: u64, action: &str) {
    let (status, _) = step_with(handle, ENC_T, action.as_bytes());
    assert_eq!(status, SB_OK, "step {action:?}");
}

/// Two-call buffer read: the first call with a null buffer of capacity 0 reports the length,
/// then a buffer of that length receives the text.
fn read_text(call: impl Fn(*mut u8, usize, *mut usize) -> i32) -> Result<String, i32> {
    let mut needed = 0usize;
    let status = call(ptr::null_mut(), 0, &mut needed);
    if status != SB_ERR_BUFFER_TOO_SMALL {
        return Err(status);
    }
    let mut buf = vec![0u8; needed];
    let mut len = 0usize;
    let status = call(buf.as_mut_ptr(), buf.len(), &mut len);
    if status != SB_OK {
        return Err(status);
    }
    assert_eq!(len, needed, "the two calls agree on the length");
    match String::from_utf8(buf) {
        Ok(text) => Ok(text),
        Err(_) => panic!("text is not UTF-8"),
    }
}

fn brief_text(handle: u64, encoding: u32) -> Result<String, i32> {
    read_text(|buf, cap, out_len| raw_brief(handle, encoding, buf, cap, out_len))
}

fn display_text(handle: u64) -> String {
    expect_ok(
        read_text(|buf, cap, out_len| raw_display(handle, buf, cap, out_len)),
        "sb_display_text",
    )
}

fn teacher_text(handle: u64, teacher: u32, param: u32, encoding: u32) -> Result<String, i32> {
    read_text(|buf, cap, out_len| raw_teacher(handle, teacher, param, encoding, buf, cap, out_len))
}

fn status_text(status: i32, detail: i32) -> Result<String, i32> {
    read_text(|buf, cap, out_len| raw_status(status, detail, buf, cap, out_len))
}

fn render(cmd: &Command, encoding: ActionEncoding) -> String {
    let mut text = String::new();
    match render_action(cmd, encoding, &mut text) {
        Ok(()) => text,
        Err(err) => panic!("render_action failed: {err:?}"),
    }
}

fn hex(value: u64) -> String {
    format!("{value:016x}")
}

/// The pinned end state of a docked strict flight of `tier` (1 to 6), seed 0.
fn assert_pin(handle: u64, tier: u32) {
    let pin = &PINS[(tier - 1) as usize];
    let m = metrics(handle);
    assert_eq!(m.elapsed_ticks, pin.ticks, "tier {tier}: elapsed ticks");
    assert_eq!(m.turns_taken, pin.turns, "tier {tier}: turns");
    assert_eq!(m.outcome, 1, "tier {tier}: docked");
    assert_eq!(m.holds_completed, [1, 1, 1], "tier {tier}: holds");
    assert_eq!(m.safety_violations, 0, "tier {tier}: violations");
    assert_eq!(m.strict_success, 1, "tier {tier}: strict");
    let h = hashes(handle);
    assert_eq!(hex(h.config), pin.config, "tier {tier}: config hash");
    assert_eq!(hex(h.truth), pin.truth, "tier {tier}: truth hash");
    assert_eq!(hex(h.display), pin.display, "tier {tier}: display hash");
    assert_eq!(hex(h.command), pin.command, "tier {tier}: command hash");
    assert_eq!(hex(h.outcome), pin.outcome, "tier {tier}: outcome hash");
}

/// Teacher-driven flight: each turn executes the text the classical teacher query returns.
fn run_teacher_to_end(handle: u64) {
    let mut turns = 0u32;
    while metrics(handle).outcome == 0 {
        assert!(turns < MAX_TURNS_PER_FLIGHT, "flight did not end");
        let action = expect_ok(teacher_text(handle, CLASSICAL, 0, ENC_T), "classical query");
        step_ok(handle, &action);
        turns += 1;
    }
}

fn fly_teacher(tier: u32) -> u64 {
    let handle = new_handle(tier, 0, FLAG);
    run_teacher_to_end(handle);
    handle
}

/// The test-side classical pilot. It reads the display text as a host would, parses it, and decides.
struct HostPilot {
    brief: PublicBrief,
    pilot: ClassicalPilot,
}

impl HostPilot {
    fn new(tier: Tier) -> Self {
        let brief = *Episode::new(tier, 0).brief();
        let pilot = ClassicalPilot::new(&brief);
        Self { brief, pilot }
    }

    fn decide(&mut self, handle: u64) -> Command {
        let text = display_text(handle);
        let display = match parse_display(&text, &self.brief.display_precision) {
            Ok(display) => display,
            Err(err) => panic!("display text does not parse: {err:?}"),
        };
        self.pilot.decide(&self.brief, &display)
    }

    fn heard(&mut self, cmd: Command) {
        self.pilot.note_executed(cmd);
    }
}

/// Flight without the teacher flag: the host pilot's commands are executed as action text.
fn fly_host(tier: u32) -> u64 {
    let handle = new_handle(tier, 0, 0);
    let mut host = HostPilot::new(tier_of(tier));
    let mut turns = 0u32;
    while metrics(handle).outcome == 0 {
        assert!(turns < MAX_TURNS_PER_FLIGHT, "flight did not end");
        let cmd = host.decide(handle);
        step_ok(handle, &render(&cmd, ActionEncoding::Ticks));
        host.heard(cmd);
        turns += 1;
    }
    handle
}

/// How many teacher queries are made on each turn.
#[derive(Clone, Copy, Debug)]
enum Queries {
    Every,
    Never,
    Mixed,
}

impl Queries {
    fn count(self, turn: u32) -> u32 {
        match self {
            Queries::Every => 1,
            Queries::Never => 0,
            Queries::Mixed => match turn % 3 {
                0 => 2,
                1 => 1,
                _ => 0,
            },
        }
    }
}

/// Flight with the teacher flag, where the host checks every query against its own decision.
fn fly_with_queries(tier: u32, queries: Queries) -> u64 {
    let handle = new_handle(tier, 0, FLAG);
    let mut host = HostPilot::new(tier_of(tier));
    let mut turns = 0u32;
    while metrics(handle).outcome == 0 {
        assert!(turns < MAX_TURNS_PER_FLIGHT, "flight did not end");
        let cmd = host.decide(handle);
        let expected = render(&cmd, ActionEncoding::Ticks);
        for _ in 0..queries.count(turns) {
            let got = expect_ok(teacher_text(handle, CLASSICAL, 0, ENC_T), "teacher query");
            assert_eq!(got, expected, "turn {turns}: query text is the host decision");
        }
        step_ok(handle, &expected);
        host.heard(cmd);
        turns += 1;
    }
    handle
}

/// One labelled flight from `spacebench-labels`, seed 0: the hashes and the turn count.
fn labels_flight(tier: u32, teacher: Teacher, encoding: ActionEncoding) -> (EpisodeHashes, u32) {
    let mut ignore = |_: &DecisionRecord<'_>| {};
    let summary = fly(tier_of(tier), 0, teacher, encoding, &mut ignore);
    (summary.hashes, summary.turns)
}

fn to_sb(h: EpisodeHashes) -> SbHashes {
    SbHashes {
        config: h.config_hash,
        truth: h.truth_hash,
        display: h.display_hash,
        command: h.command_hash,
        outcome: h.outcome_hash,
    }
}

/// Flight that executes the teacher text of `teacher` with `param` in `encoding`, seed 0.
fn fly_ffi_with(tier: u32, teacher: u32, param: u32, encoding: u32) -> (SbHashes, SbMetrics) {
    let handle = new_handle(tier, 0, FLAG);
    let mut turns = 0u32;
    while metrics(handle).outcome == 0 {
        assert!(turns < MAX_TURNS_PER_FLIGHT, "flight did not end");
        let action = expect_ok(teacher_text(handle, teacher, param, encoding), "teacher query");
        let (status, _) = step_with(handle, encoding, action.as_bytes());
        assert_eq!(status, SB_OK, "step {action:?}");
        turns += 1;
    }
    let result = (hashes(handle), metrics(handle));
    raw_free(handle);
    result
}

// ---- layout ----

#[test]
fn layout_matches_the_header() {
    assert_eq!(sb_abi_version(), 1);
    assert_eq!(SB_MAX_HANDLES, 65_536);
    assert_eq!(size_of::<SbHashes>(), 40);
    assert_eq!(offset_of!(SbHashes, config), 0);
    assert_eq!(offset_of!(SbHashes, truth), 8);
    assert_eq!(offset_of!(SbHashes, display), 16);
    assert_eq!(offset_of!(SbHashes, command), 24);
    assert_eq!(offset_of!(SbHashes, outcome), 32);
    assert_eq!(size_of::<SbMetrics>(), 40);
    assert_eq!(offset_of!(SbMetrics, elapsed_ticks), 0);
    assert_eq!(offset_of!(SbMetrics, total_impulse_n_s), 8);
    assert_eq!(offset_of!(SbMetrics, remaining_impulse_n_s), 16);
    assert_eq!(offset_of!(SbMetrics, turns_taken), 24);
    assert_eq!(offset_of!(SbMetrics, safety_violations), 28);
    assert_eq!(offset_of!(SbMetrics, outcome), 32);
    assert_eq!(offset_of!(SbMetrics, holds_completed), 36);
    assert_eq!(offset_of!(SbMetrics, strict_success), 39);
    assert_eq!(size_of::<SbTurn>(), 20);
    assert_eq!(offset_of!(SbTurn, elapsed_turn_ticks), 0);
    assert_eq!(offset_of!(SbTurn, interrupt), 4);
    assert_eq!(offset_of!(SbTurn, interrupt_arg), 8);
    assert_eq!(offset_of!(SbTurn, outcome), 12);
    assert_eq!(offset_of!(SbTurn, detail), 16);
}

// ---- pinned flights (order items 1 and 2) ----

#[test]
fn six_tiers_teacher_flights_end_at_the_pins() {
    for tier in 1..=6 {
        let handle = fly_teacher(tier);
        assert_pin(handle, tier);
        raw_free(handle);
    }
}

#[test]
fn host_pilot_without_the_flag_ends_at_the_same_pins() {
    for tier in 1..=6 {
        let handle = fly_host(tier);
        assert_pin(handle, tier);
        raw_free(handle);
    }
}

// ---- teacher semantics (order item 3) ----

#[test]
fn decide_runs_once_per_accepted_turn_whether_or_not_queried() {
    for tier in 1..=6 {
        for queries in [Queries::Every, Queries::Never, Queries::Mixed] {
            let handle = fly_with_queries(tier, queries);
            assert_pin(handle, tier);
            raw_free(handle);
        }
    }
}

#[test]
fn repeated_queries_return_the_same_text_and_change_nothing() {
    let handle = new_handle(1, 0, FLAG);
    let before = hashes(handle);
    let first = expect_ok(teacher_text(handle, CLASSICAL, 0, ENC_T), "query 1");
    let second = expect_ok(teacher_text(handle, CLASSICAL, 0, ENC_T), "query 2");
    assert_eq!(first, second);
    assert_eq!(hashes(handle), before, "a query changes no hash");
    // A coast-rule query in between does not advance the pilot either.
    expect_ok(teacher_text(handle, COAST, 4, ENC_T), "coast query");
    let third = expect_ok(teacher_text(handle, CLASSICAL, 0, ENC_T), "query 3");
    assert_eq!(third, first, "no query advances the pilot");
    assert_eq!(hashes(handle), before);
    assert_eq!(metrics(handle).turns_taken, 0);
    step_ok(handle, &first);
    run_teacher_to_end(handle);
    assert_pin(handle, 1);
    raw_free(handle);
}

#[test]
fn rejected_actions_advance_nothing() {
    // No query yet: the rejected turns leave the pilot un-run, so the flight still reaches the pins.
    let handle = new_handle(1, 0, FLAG);
    let twin = new_handle(1, 0, FLAG);
    for text in ["hold 5", "coast 4001", "fire 0:3 coast 5", ""] {
        let (status, out) = step_with(handle, ENC_T, text.as_bytes());
        assert!(
            status == SB_ERR_ACTION_PARSE || status == SB_ERR_COMMAND,
            "{text:?} gave status {status}"
        );
        assert_ne!(out, SENTINEL, "{text:?} writes *out");
    }
    assert_eq!(hashes(handle), hashes(twin), "rejected turns change no hash");
    assert_eq!(metrics(handle).turns_taken, 0);
    run_teacher_to_end(handle);
    assert_pin(handle, 1);
    raw_free(handle);
    raw_free(twin);

    // A query first: the cached decision survives the rejected turns.
    let handle = new_handle(1, 0, FLAG);
    let first = expect_ok(teacher_text(handle, CLASSICAL, 0, ENC_T), "first query");
    for text in ["coast 4001", "bogus"] {
        let (status, _) = step_with(handle, ENC_T, text.as_bytes());
        assert!(
            status == SB_ERR_ACTION_PARSE || status == SB_ERR_COMMAND,
            "{text:?} gave status {status}"
        );
    }
    let second = expect_ok(teacher_text(handle, CLASSICAL, 0, ENC_T), "second query");
    assert_eq!(second, first, "the cached decision survives");
    step_ok(handle, &first);
    run_teacher_to_end(handle);
    assert_pin(handle, 1);
    raw_free(handle);
}

#[test]
fn no_teacher_without_the_flag_and_bad_arguments_come_first() {
    let handle = new_handle(1, 0, 0);
    assert_eq!(teacher_text(handle, CLASSICAL, 0, ENC_T), Err(SB_ERR_NO_TEACHER));
    assert_eq!(teacher_text(handle, COAST, 0, ENC_T), Err(SB_ERR_BAD_ARGUMENT));
    raw_free(handle);
}

#[test]
fn teacher_after_the_outcome_gives_episode_ended() {
    let handle = fly_teacher(1);
    assert_eq!(teacher_text(handle, CLASSICAL, 0, ENC_T), Err(SB_ERR_EPISODE_ENDED));
    assert_eq!(teacher_text(handle, COAST, 4, ENC_T), Err(SB_ERR_EPISODE_ENDED));
    // The status comes before the buffer check: a null buffer of capacity 0, and a buffer too small.
    let mut len = 0usize;
    let mut tiny = [0u8; 1];
    assert_eq!(
        raw_teacher(handle, CLASSICAL, 0, ENC_T, ptr::null_mut(), 0, &mut len),
        SB_ERR_EPISODE_ENDED
    );
    assert_eq!(
        raw_teacher(handle, CLASSICAL, 0, ENC_T, tiny.as_mut_ptr(), 1, &mut len),
        SB_ERR_EPISODE_ENDED
    );
    assert_eq!(len, 0, "*out_len is set only on SB_OK or BUFFER_TOO_SMALL");
    raw_free(handle);
}

#[test]
fn bad_teacher_parameters_give_bad_argument() {
    let handle = new_handle(1, 0, FLAG);
    assert_eq!(teacher_text(handle, COAST, 0, ENC_T), Err(SB_ERR_BAD_ARGUMENT));
    assert_eq!(teacher_text(handle, BUDGET, 99, ENC_T), Err(SB_ERR_BAD_ARGUMENT));
    assert_eq!(teacher_text(handle, BUDGET, 0, ENC_T), Err(SB_ERR_BAD_ARGUMENT));
    assert_eq!(teacher_text(handle, 3, 0, ENC_T), Err(SB_ERR_BAD_ARGUMENT));
    assert_eq!(teacher_text(handle, CLASSICAL, 0, 2), Err(SB_ERR_BAD_ARGUMENT));
    // The classical parameter is ignored, and the smallest legal coast and budget are accepted.
    let plain = expect_ok(teacher_text(handle, CLASSICAL, 0, ENC_T), "classical");
    let with_param = expect_ok(teacher_text(handle, CLASSICAL, 77, ENC_T), "classical 77");
    assert_eq!(with_param, plain);
    assert!(teacher_text(handle, COAST, 1, ENC_T).is_ok());
    assert!(teacher_text(handle, BUDGET, 100, ENC_T).is_ok());
    raw_free(handle);
}

#[test]
fn oracle_without_a_strict_reference_gives_no_reference() {
    for (tier, seed) in [(5u32, 2020u64), (6, 2027)] {
        assert!(
            reference_flight(tier_of(tier), seed).is_none(),
            "tier {tier} seed {seed} is not a strict reference"
        );
        let handle = new_handle(tier, seed, FLAG);
        assert_eq!(teacher_text(handle, BUDGET, 110, ENC_T), Err(SB_ERR_NO_REFERENCE));
        assert_eq!(teacher_text(handle, BUDGET, 110, ENC_T), Err(SB_ERR_NO_REFERENCE));
        let copy = clone_handle(handle);
        assert_eq!(teacher_text(copy, BUDGET, 110, ENC_T), Err(SB_ERR_NO_REFERENCE));
        assert!(teacher_text(handle, CLASSICAL, 0, ENC_T).is_ok(), "classical still answers");
        raw_free(handle);
        raw_free(copy);
    }
}

#[test]
fn episode_ended_comes_before_no_reference() {
    let handle = new_handle(5, 2020, FLAG);
    run_teacher_to_end(handle);
    assert_ne!(metrics(handle).outcome, 0, "the non-strict flight ends in a failure");
    assert_eq!(teacher_text(handle, BUDGET, 110, ENC_T), Err(SB_ERR_EPISODE_ENDED));
    raw_free(handle);
}

// ---- agreement with the label tools (order item 4) ----

#[test]
fn coast_rule_matches_labels_on_six_tiers() {
    for tier in 1..=6 {
        let (ffi, m) = fly_ffi_with(tier, COAST, 4, ENC_T);
        let (labels, turns) =
            labels_flight(tier, Teacher::CoastRule { multiplier: 4 }, ActionEncoding::Ticks);
        assert_eq!(ffi, to_sb(labels), "tier {tier}: hashes");
        assert_eq!(m.turns_taken, turns, "tier {tier}: turns");
    }
}

#[test]
fn coast_rule_under_ladder16_matches_labels_on_tier_one() {
    let (ffi, m) = fly_ffi_with(1, COAST, 4, ENC_L);
    let (labels, turns) =
        labels_flight(1, Teacher::CoastRule { multiplier: 4 }, ActionEncoding::Ladder16);
    assert_eq!(ffi, to_sb(labels));
    assert_eq!(m.turns_taken, turns);
}

#[test]
#[ignore = "slow: a lookahead per turn; run with cargo test --release -- --ignored"]
fn budget_oracle_matches_labels_on_tier_one() {
    let (ffi, m) = fly_ffi_with(1, BUDGET, 110, ENC_T);
    let (labels, turns) = labels_flight(
        1,
        Teacher::BudgetOracle(DEFAULT_ORACLE_BUDGET),
        ActionEncoding::Ticks,
    );
    assert_eq!(ffi, to_sb(labels));
    assert_eq!(m.turns_taken, turns);
}

// ---- clone (order item 5) ----

#[test]
fn clone_is_independent_and_carries_the_cached_decision() {
    let original = new_handle(1, 0, FLAG);
    for _ in 0..100 {
        let action = expect_ok(teacher_text(original, CLASSICAL, 0, ENC_T), "query");
        step_ok(original, &action);
    }
    let pending = expect_ok(teacher_text(original, CLASSICAL, 0, ENC_T), "query at turn 100");
    let copy = clone_handle(original);
    let copy_text = expect_ok(teacher_text(copy, CLASSICAL, 0, ENC_T), "copy query");
    assert_eq!(copy_text, pending, "the copy carries the cached decision");
    let copy_before = hashes(copy);
    step_ok(original, &pending);
    assert_eq!(hashes(copy), copy_before, "stepping the original leaves the copy unchanged");
    assert_eq!(metrics(copy).turns_taken, 100);
    run_teacher_to_end(copy);
    assert_pin(copy, 1);
    run_teacher_to_end(original);
    assert_pin(original, 1);
    raw_free(original);
    raw_free(copy);
}

// ---- buffers and pointers (order item 6) ----

#[test]
fn null_buffer_with_zero_capacity_reports_the_length() {
    let handle = new_handle(1, 0, FLAG);
    let display = display_text(handle);
    let brief = expect_ok(brief_text(handle, ENC_T), "brief");
    let answer = expect_ok(teacher_text(handle, CLASSICAL, 0, ENC_T), "query");
    let mut len = 0usize;
    assert_eq!(
        raw_display(handle, ptr::null_mut(), 0, &mut len),
        SB_ERR_BUFFER_TOO_SMALL
    );
    assert_eq!(len, display.len());
    assert_eq!(
        raw_brief(handle, ENC_T, ptr::null_mut(), 0, &mut len),
        SB_ERR_BUFFER_TOO_SMALL
    );
    assert_eq!(len, brief.len());
    assert_eq!(
        raw_teacher(handle, CLASSICAL, 0, ENC_T, ptr::null_mut(), 0, &mut len),
        SB_ERR_BUFFER_TOO_SMALL
    );
    assert_eq!(len, answer.len());
    raw_free(handle);
}

#[test]
fn too_small_buffer_writes_nothing_and_changes_nothing() {
    let handle = new_handle(1, 0, FLAG);
    let before = hashes(handle);
    let needed = display_text(handle).len();
    let mut small = vec![0xABu8; needed - 1];
    let mut len = 0usize;
    assert_eq!(
        raw_display(handle, small.as_mut_ptr(), small.len(), &mut len),
        SB_ERR_BUFFER_TOO_SMALL
    );
    assert_eq!(len, needed, "*out_len holds the needed length");
    assert!(small.iter().all(|&b| b == 0xAB), "the buffer is not written");
    assert_eq!(hashes(handle), before);

    let mut tiny = [0xCDu8; 1];
    let mut teacher_len = 0usize;
    assert_eq!(
        raw_teacher(handle, CLASSICAL, 0, ENC_T, tiny.as_mut_ptr(), 1, &mut teacher_len),
        SB_ERR_BUFFER_TOO_SMALL
    );
    assert!(teacher_len > 1, "the query text is longer than one byte");
    assert_eq!(tiny[0], 0xCD, "the buffer is not written");
    assert_eq!(hashes(handle), before, "a too-small query advances nothing");
    let answer = expect_ok(teacher_text(handle, CLASSICAL, 0, ENC_T), "query");
    assert_eq!(answer.len(), teacher_len);
    run_teacher_to_end(handle);
    assert_pin(handle, 1);
    raw_free(handle);
}

#[test]
fn null_pointers_give_null_pointer() {
    let handle = new_handle(1, 0, FLAG);
    let mut len = 0usize;
    let mut turn = SENTINEL;
    let mut byte = [0u8; 1];
    let action = *b"c";
    assert_eq!(raw_new(1, 0, 0, ptr::null_mut()), SB_ERR_NULL_POINTER);
    assert_eq!(raw_clone(handle, ptr::null_mut()), SB_ERR_NULL_POINTER);
    assert_eq!(raw_brief(handle, ENC_T, ptr::null_mut(), 1, &mut len), SB_ERR_NULL_POINTER);
    assert_eq!(raw_brief(handle, ENC_T, byte.as_mut_ptr(), 1, ptr::null_mut()), SB_ERR_NULL_POINTER);
    assert_eq!(raw_display(handle, ptr::null_mut(), 1, &mut len), SB_ERR_NULL_POINTER);
    assert_eq!(raw_display(handle, byte.as_mut_ptr(), 1, ptr::null_mut()), SB_ERR_NULL_POINTER);
    assert_eq!(raw_step(handle, ENC_T, ptr::null(), 0, &mut turn), SB_ERR_NULL_POINTER);
    assert_eq!(raw_step(handle, ENC_T, ptr::null(), 5, &mut turn), SB_ERR_NULL_POINTER);
    assert_eq!(raw_step(handle, ENC_T, action.as_ptr(), 1, ptr::null_mut()), SB_ERR_NULL_POINTER);
    assert_eq!(raw_metrics(handle, ptr::null_mut()), SB_ERR_NULL_POINTER);
    assert_eq!(raw_hashes(handle, ptr::null_mut()), SB_ERR_NULL_POINTER);
    assert_eq!(
        raw_teacher(handle, CLASSICAL, 0, ENC_T, ptr::null_mut(), 1, &mut len),
        SB_ERR_NULL_POINTER
    );
    assert_eq!(
        raw_teacher(handle, CLASSICAL, 0, ENC_T, byte.as_mut_ptr(), 1, ptr::null_mut()),
        SB_ERR_NULL_POINTER
    );
    assert_eq!(raw_status(SB_OK, 0, ptr::null_mut(), 1, &mut len), SB_ERR_NULL_POINTER);
    assert_eq!(raw_status(SB_OK, 0, byte.as_mut_ptr(), 1, ptr::null_mut()), SB_ERR_NULL_POINTER);
    // The null check comes before the handle check.
    assert_eq!(raw_display(0, ptr::null_mut(), 1, &mut len), SB_ERR_NULL_POINTER);
    assert_eq!(raw_metrics(0, ptr::null_mut()), SB_ERR_NULL_POINTER);
    raw_free(handle);
}

#[test]
fn error_precedence_follows_the_contract_list() {
    let flagged = new_handle(1, 0, FLAG);
    let plain = new_handle(1, 0, 0);
    let oracle = new_handle(5, 2020, FLAG);
    let mut len = 0usize;
    let mut turn = SENTINEL;
    let mut tiny = [0u8; 1];
    let bad_utf8 = [0xFFu8];
    let coast = b"coast 1";
    // Bad handle before bad encoding, not-UTF-8 and buffer size.
    assert_eq!(raw_step(0, 2, coast.as_ptr(), coast.len(), &mut turn), SB_ERR_BAD_HANDLE);
    assert_eq!(raw_step(0, ENC_T, bad_utf8.as_ptr(), 1, &mut turn), SB_ERR_BAD_HANDLE);
    assert_eq!(raw_teacher(0, 3, 0, ENC_T, tiny.as_mut_ptr(), 1, &mut len), SB_ERR_BAD_HANDLE);
    assert_eq!(raw_display(0, tiny.as_mut_ptr(), 1, &mut len), SB_ERR_BAD_HANDLE);
    assert_eq!(turn, SENTINEL, "a bad handle writes no turn");
    // Bad encoding before not-UTF-8.
    assert_eq!(raw_step(plain, 2, bad_utf8.as_ptr(), 1, &mut turn), SB_ERR_BAD_ARGUMENT);
    // Not-UTF-8 for a good handle and encoding.
    assert_eq!(raw_step(plain, ENC_T, bad_utf8.as_ptr(), 1, &mut turn), SB_ERR_NOT_UTF8);
    assert_eq!(turn, SENTINEL, "not-UTF-8 leaves *out untouched");
    // No teacher before the buffer; bad argument before no teacher.
    assert_eq!(
        raw_teacher(plain, CLASSICAL, 0, ENC_T, tiny.as_mut_ptr(), 1, &mut len),
        SB_ERR_NO_TEACHER
    );
    assert_eq!(
        raw_teacher(plain, COAST, 0, ENC_T, ptr::null_mut(), 0, &mut len),
        SB_ERR_BAD_ARGUMENT
    );
    // Bad encoding before the buffer.
    assert_eq!(
        raw_teacher(flagged, CLASSICAL, 0, 7, tiny.as_mut_ptr(), 1, &mut len),
        SB_ERR_BAD_ARGUMENT
    );
    assert_eq!(raw_brief(flagged, 7, tiny.as_mut_ptr(), 1, &mut len), SB_ERR_BAD_ARGUMENT);
    // No reference before the buffer.
    assert_eq!(
        raw_teacher(oracle, BUDGET, 110, ENC_T, tiny.as_mut_ptr(), 1, &mut len),
        SB_ERR_NO_REFERENCE
    );
    // Unknown status before the buffer.
    assert_eq!(raw_status(-99, 0, tiny.as_mut_ptr(), 1, &mut len), SB_ERR_BAD_ARGUMENT);
    // For a good handle with nothing else wrong, the buffer check applies.
    assert_eq!(raw_display(flagged, tiny.as_mut_ptr(), 1, &mut len), SB_ERR_BUFFER_TOO_SMALL);
    raw_free(flagged);
    raw_free(plain);
    raw_free(oracle);
}

// ---- handles (order item 7, the small part) ----

#[test]
fn handle_zero_and_freed_handles_are_bad_handles() {
    let mut m = BLANK_METRICS;
    let mut h = BLANK_HASHES;
    let mut out = 0u64;
    let mut turn = SENTINEL;
    let coast = b"coast 1";
    assert_eq!(raw_metrics(0, &mut m), SB_ERR_BAD_HANDLE);
    assert_eq!(raw_hashes(0, &mut h), SB_ERR_BAD_HANDLE);
    assert_eq!(raw_clone(0, &mut out), SB_ERR_BAD_HANDLE);
    assert_eq!(raw_free(0), SB_ERR_BAD_HANDLE);
    assert_eq!(raw_step(0, ENC_T, coast.as_ptr(), coast.len(), &mut turn), SB_ERR_BAD_HANDLE);
    assert_eq!(turn, SENTINEL, "a bad handle writes no turn");
    assert_eq!(teacher_text(0, CLASSICAL, 0, ENC_T), Err(SB_ERR_BAD_HANDLE));
    let handle = new_handle(1, 0, 0);
    assert_eq!(raw_free(handle), SB_OK);
    assert_eq!(raw_free(handle), SB_ERR_BAD_HANDLE, "double free");
    assert_eq!(raw_metrics(handle, &mut m), SB_ERR_BAD_HANDLE, "freed handle");
}

#[test]
fn old_handle_stays_invalid_after_its_slot_is_reused() {
    let mut m = BLANK_METRICS;
    let old = new_handle(1, 0, 0);
    assert_eq!(raw_free(old), SB_OK);
    let new = new_handle(1, 0, 0);
    assert_ne!(new, old, "a reused slot gets a new generation");
    assert_eq!(raw_metrics(old, &mut m), SB_ERR_BAD_HANDLE);
    assert_eq!(raw_free(old), SB_ERR_BAD_HANDLE);
    assert_eq!(raw_metrics(new, &mut m), SB_OK);
    assert_eq!(raw_free(new), SB_OK);
}

// ---- action text (order item 8) ----

#[test]
fn not_utf8_is_refused_and_leaves_out_untouched() {
    let handle = new_handle(1, 0, 0);
    let bytes = [0xC3u8, 0x28, b' ', b'c'];
    let (status, out) = step_with(handle, ENC_T, &bytes);
    assert_eq!(status, SB_ERR_NOT_UTF8);
    assert_eq!(out, SENTINEL, "*out is untouched");
    assert_eq!(metrics(handle).turns_taken, 0);
    raw_free(handle);
}

#[test]
fn every_parse_detail_is_reported_with_out_filled() {
    for &(text, encoding, detail) in PARSE_CASES {
        let handle = new_handle(1, 0, 0);
        let (status, out) = step_with(handle, encoding, text.as_bytes());
        assert_eq!(status, SB_ERR_ACTION_PARSE, "{text:?}");
        let expected = SbTurn {
            elapsed_turn_ticks: 0,
            interrupt: 0,
            interrupt_arg: 0,
            outcome: 0,
            detail,
        };
        assert_eq!(out, expected, "{text:?}");
        assert_eq!(metrics(handle).turns_taken, 0, "{text:?} advances nothing");
        raw_free(handle);
    }
}

#[test]
fn every_command_detail_is_reported_including_the_episode_end() {
    for &(text, detail) in COMMAND_CASES {
        let handle = new_handle(1, 0, 0);
        let (status, out) = step_with(handle, ENC_T, text.as_bytes());
        assert_eq!(status, SB_ERR_COMMAND, "{text:?}");
        let expected = SbTurn {
            elapsed_turn_ticks: 0,
            interrupt: 0,
            interrupt_arg: 0,
            outcome: 0,
            detail,
        };
        assert_eq!(out, expected, "{text:?}");
        assert_eq!(metrics(handle).turns_taken, 0, "{text:?} advances nothing");
        raw_free(handle);
    }
    // Detail 5: a command after the terminal outcome.
    let handle = fly_teacher(1);
    let outcome = metrics(handle).outcome;
    let (status, out) = step_with(handle, ENC_T, b"coast 1");
    assert_eq!(status, SB_ERR_COMMAND);
    assert_eq!(outcome, 1, "tier 1 seed 0 docks");
    let expected = SbTurn {
        elapsed_turn_ticks: 0,
        interrupt: 0,
        interrupt_arg: 0,
        outcome: 1,
        detail: 5,
    };
    assert_eq!(out, expected);
    raw_free(handle);
}

// ---- status text (order item 9) ----

fn one_line(status: i32, detail: i32) -> String {
    let text = expect_ok(status_text(status, detail), "sb_status_text");
    assert!(!text.is_empty(), "status {status} detail {detail}: empty text");
    assert!(text.is_ascii(), "status {status} detail {detail}: not ASCII");
    assert_eq!(text.lines().count(), 1, "status {status} detail {detail}: one line");
    text
}

#[test]
fn status_text_covers_every_status_and_detail() {
    let mut texts = Vec::new();
    for status in PLAIN_STATUSES {
        texts.push(one_line(status, 0));
    }
    for detail in 1..=12 {
        texts.push(one_line(SB_ERR_ACTION_PARSE, detail));
    }
    for detail in 1..=5 {
        texts.push(one_line(SB_ERR_COMMAND, detail));
    }
    let mut unique = texts.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), texts.len(), "each status and detail has its own line");
    // A detail that the status does not use is ignored.
    assert_eq!(one_line(SB_ERR_BAD_HANDLE, 99), one_line(SB_ERR_BAD_HANDLE, 0));
    // Out-of-range details and an unknown status give BAD_ARGUMENT.
    for (status, detail) in [
        (SB_ERR_ACTION_PARSE, 0),
        (SB_ERR_ACTION_PARSE, 13),
        (SB_ERR_COMMAND, 0),
        (SB_ERR_COMMAND, 6),
    ] {
        assert_eq!(status_text(status, detail), Err(SB_ERR_BAD_ARGUMENT));
    }
    for status in [-13, 1, 100] {
        assert_eq!(status_text(status, 0), Err(SB_ERR_BAD_ARGUMENT));
    }
}

// ---- brief and display ----

#[test]
fn brief_and_display_are_one_ascii_text_each() {
    for tier in 1..=6 {
        let handle = new_handle(tier, 0, 0);
        let brief = expect_ok(brief_text(handle, ENC_T), "brief");
        let ladder = expect_ok(brief_text(handle, ENC_L), "brief ladder16");
        let display = display_text(handle);
        assert!(brief.is_ascii() && ladder.is_ascii() && display.is_ascii());
        assert!(!brief.is_empty());
        assert_eq!(display.lines().count(), 15, "tier {tier}: fifteen display lines");
        raw_free(handle);
    }
}

// ---- threads (order item 10) ----

#[test]
fn eight_threads_fly_their_own_handles_to_the_pins() {
    let flights: Vec<(u32, u64)> = (0..8u32)
        .map(|i| {
            let tier = i % 6 + 1;
            (tier, new_handle(tier, 0, FLAG))
        })
        .collect();
    let barrier = Barrier::new(flights.len());
    thread::scope(|scope| {
        for &(tier, handle) in &flights {
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                run_teacher_to_end(handle);
                assert_pin(handle, tier);
            });
        }
    });
    for (_, handle) in flights {
        raw_free(handle);
    }
}
