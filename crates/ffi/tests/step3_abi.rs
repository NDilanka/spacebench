use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::{ClassicalPilot, Command, Episode, Pilot, TerminalOutcome, TurnReport, Zone};
use spacebench_dock_ffi::*;
use spacebench_labels::{OracleBudget, oracle_coast, reference_flight};
use spacebench_text::{
    ActionEncoding::{Ladder16, Ticks},
    parse_action, parse_display, project_to_ladder16, render_action, render_display,
};
use std::ptr::{null, null_mut};

struct Handle(u64);
impl Handle {
    fn new(tier: u32, seed: u64, flags: u32) -> Self {
        let mut handle = 0;
        // reason: handle is writable for one u64.
        assert_eq!(unsafe { sb_new(tier, seed, flags, &mut handle) }, 0);
        assert_ne!(handle, 0);
        Self(handle)
    }
    fn copy(&self) -> Self {
        let mut copy = 0;
        // reason: copy is writable for one u64.
        assert_eq!(unsafe { sb_clone(self.0, &mut copy) }, 0);
        assert_ne!(copy, self.0);
        Self(copy)
    }
    fn hashes(&self) -> SbHashes {
        let mut hashes = SbHashes {
            config: 0,
            truth: 0,
            display: 0,
            command: 0,
            outcome: 0,
        };
        // reason: hashes is an aligned, writable SbHashes.
        assert_eq!(unsafe { sb_hashes(self.0, &mut hashes) }, 0);
        hashes
    }
    fn metrics(&self) -> SbMetrics {
        let mut metrics = SbMetrics {
            elapsed_ticks: 0,
            total_impulse_n_s: 0.0,
            remaining_impulse_n_s: 0.0,
            turns_taken: 0,
            safety_violations: 0,
            outcome: 0,
            holds_completed: [0; 3],
            strict_success: 0,
        };
        // reason: metrics is an aligned, writable SbMetrics.
        assert_eq!(unsafe { sb_metrics(self.0, &mut metrics) }, 0);
        metrics
    }
    fn teacher(&self, teacher: u32, param: u32, encoding: u32) -> Result<String, i32> {
        // reason: text only supplies null or a buffer valid for cap and a writable length.
        text(|buf, cap, len| unsafe {
            sb_teacher_action_text(self.0, teacher, param, encoding, buf, cap, len)
        })
    }
    fn display(&self) -> Result<String, i32> {
        // reason: text only supplies null or a buffer valid for cap and a writable length.
        text(|buf, cap, len| unsafe { sb_display_text(self.0, buf, cap, len) })
    }
    fn step(&self, encoding: u32, bytes: &[u8]) -> (i32, SbTurn) {
        let mut out = sentinel_turn();
        // reason: bytes is readable for its length and out is writable for one SbTurn.
        let status =
            unsafe { sb_step_text(self.0, encoding, bytes.as_ptr(), bytes.len(), &mut out) };
        (status, out)
    }
}

fn sentinel_turn() -> SbTurn {
    SbTurn {
        elapsed_turn_ticks: 77,
        interrupt: 77,
        interrupt_arg: 77,
        outcome: 77,
        detail: 77,
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = sb_free(self.0);
    }
}

fn text(call: impl Fn(*mut u8, usize, *mut usize) -> i32) -> Result<String, i32> {
    let mut needed = usize::MAX;
    let status = call(null_mut(), 0, &mut needed);
    if status != -3 {
        return Err(status);
    }
    assert!(needed > 0 && needed < 1_000_000);
    let mut bytes = vec![0x80; needed + 1];
    let mut len = usize::MAX;
    assert_eq!(call(bytes.as_mut_ptr(), needed - 1, &mut len), -3);
    assert_eq!(len, needed);
    assert!(bytes.iter().all(|&b| b == 0x80));
    assert_eq!(call(bytes.as_mut_ptr(), needed, &mut len), 0);
    assert_eq!(len, needed);
    assert_eq!(bytes[needed], 0x80);
    bytes.truncate(needed);
    assert!(bytes.is_ascii() && !bytes.contains(&0));
    // reason: the preceding assertion checked every byte is ASCII.
    Ok(String::from_utf8(bytes).expect("ASCII is UTF-8"))
}

fn hashes(h: SbHashes) -> [u64; 5] {
    [h.config, h.truth, h.display, h.command, h.outcome]
}

fn dock_hashes(ep: &Episode) -> [u64; 5] {
    let h = ep.hashes();
    [
        h.config_hash,
        h.truth_hash,
        h.display_hash,
        h.command_hash,
        h.outcome_hash,
    ]
}

fn snapshot(h: &Handle) -> ([u64; 5], u64, u32) {
    let metrics = h.metrics();
    (
        hashes(h.hashes()),
        metrics.elapsed_ticks,
        metrics.turns_taken,
    )
}

#[test]
fn opaque_handles_free_reuse_clone_and_run_independently() {
    assert_eq!(sb_abi_version(), 1);
    assert_eq!(SB_MAX_HANDLES, 65536);
    assert_eq!(sb_free(0), -1);
    let a = Handle::new(1, 0, 0);
    let b = a.copy();
    let before = snapshot(&b);
    assert_eq!(before, snapshot(&a));
    std::thread::scope(|scope| {
        scope.spawn(|| assert_eq!(a.step(0, b"coast 30").0, 0));
        scope.spawn(|| assert_eq!(b.step(0, b"coast 31").0, 0));
    });
    assert_eq!(snapshot(&a).1, 30);
    assert_eq!(snapshot(&b).1, 31);
    let before = snapshot(&b);
    std::thread::scope(|scope| {
        scope.spawn(|| assert_eq!(b.step(0, b"coast 1").0, 0));
        scope.spawn(|| assert_eq!(b.step(0, b"coast 1").0, 0));
    });
    assert_eq!(snapshot(&b).1, before.1 + 2);
    assert_eq!(snapshot(&b).2, before.2 + 2);

    let stale = a.0;
    drop(a);
    let c = Handle::new(1, 0, 0);
    assert_ne!(c.0, stale);
    assert_eq!(sb_free(stale), -1);
    let mut sentinel = 7;
    // reason: sentinel is writable for one u64.
    assert_eq!(unsafe { sb_clone(stale, &mut sentinel) }, -1);
    assert_eq!(sentinel, 7);
}

#[test]
fn null_handle_argument_utf8_and_output_error_precedence() {
    let h = Handle::new(1, 0, 0);
    let mut len = 0;
    let mut out = 123;
    // reason: null pointers are allowed inputs and non-null pointers point to writable locals.
    unsafe {
        assert_eq!(sb_new(0, 0, 2, null_mut()), -2);
        assert_eq!(sb_clone(0, null_mut()), -2);
        assert_eq!(sb_metrics(0, null_mut()), -2);
        assert_eq!(sb_hashes(0, null_mut()), -2);
        assert_eq!(sb_brief_text(0, 2, null_mut(), 0, null_mut()), -2);
        assert_eq!(sb_brief_text(0, 2, null_mut(), 0, &mut len), -1);
        assert_eq!(sb_brief_text(h.0, 2, null_mut(), 0, &mut len), -4);
        assert_eq!(sb_display_text(0, null_mut(), 1, &mut len), -2);
        assert_eq!(sb_status_text(17, -1, null_mut(), 1, &mut len), -2);
        assert_eq!(sb_step_text(0, 2, null(), 0, null_mut()), -2);
        assert_eq!(sb_step_text(h.0, 0, null(), 0, &mut sentinel_turn()), -2);
        assert_eq!(sb_new(0, 0, 0, &mut out), -4);
        assert_eq!(sb_new(7, 0, 0, &mut out), -4);
        assert_eq!(sb_new(1, 0, 2, &mut out), -4);
    }
    assert_eq!(out, 123);
    for (encoding, status) in [(91, -4), (0, -5)] {
        let (actual, turn) = h.step(encoding, &[0xff]);
        assert_eq!(actual, status);
        assert_eq!(
            (
                turn.elapsed_turn_ticks,
                turn.interrupt,
                turn.interrupt_arg,
                turn.outcome,
                turn.detail
            ),
            (77, 77, 77, 77, 77)
        );
    }
    assert_eq!(h.teacher(91, 0, 0), Err(-4));
    assert_eq!(h.teacher(1, 0, 0), Err(-4));
    assert_eq!(h.teacher(2, 99, 0), Err(-4));
    assert_eq!(h.teacher(0, 0, 91), Err(-4));
    assert_eq!(h.teacher(0, 0, 0), Err(-8));
}

#[test]
fn rejection_details_and_status_text_are_complete() {
    let h = Handle::new(1, 0, 1);
    let reset = snapshot(&h);
    let inputs: [&[u8]; 12] = [
        b"",
        b"walk",
        b"fire",
        b"fire 0",
        b"fire 16:7",
        b"fire 0:7 0:0",
        b"fire 0:7:1",
        b"fire 0:0",
        b"fire 0:7",
        b"coast 3 more",
        b"fire 0:8 coast 1",
        b"coast 1",
    ];
    for (detail, input) in (1..).zip(inputs) {
        check_rejection(h.step(1, input), -6, detail, 0);
    }
    for (detail, input) in (1..).zip([
        "coast 0",
        "fire 0:1 coast 0",
        "fire 0:4294967295 coast 1",
        "coast 4294967295",
    ]) {
        check_rejection(h.step(0, input.as_bytes()), -7, detail, 0);
    }
    assert_eq!(snapshot(&h), reset);
    let fresh = Handle::new(1, 0, 1);
    assert_eq!(h.teacher(0, 0, 0), fresh.teacher(0, 0, 0));
    for status in -12..=0 {
        let count = match status {
            -6 => 12,
            -7 => 5,
            _ => 1,
        };
        let status_text = |detail| {
            // reason: text supplies only null or valid pointer/length pairs.
            text(|buf, cap, len| unsafe { sb_status_text(status, detail, buf, cap, len) })
        };
        for detail in 1..=count {
            // reason: the frozen ABI defines each of these status and detail pairs.
            let s = status_text(detail).expect("known status and detail");
            assert!(!s.is_empty() && !s.contains(['\r', '\n']));
        }
        if count > 1 {
            for detail in [i32::MIN, 0, count + 1, i32::MAX] {
                assert_eq!(status_text(detail), Err(-4));
            }
        } else {
            assert_eq!(status_text(1), status_text(i32::MIN));
        }
    }
    // reason: text supplies only null or valid pointer/length pairs.
    assert_eq!(
        text(|buf, cap, len| unsafe { sb_status_text(1, 0, buf, cap, len) }),
        Err(-4)
    );
}

fn check_rejection((status, report): (i32, SbTurn), code: i32, detail: i32, outcome: i32) {
    assert_eq!(status, code);
    assert_eq!(report.detail, detail);
    assert_eq!(
        (
            report.elapsed_turn_ticks,
            report.interrupt,
            report.interrupt_arg,
            report.outcome
        ),
        (0, 0, 0, outcome)
    );
}

#[test]
fn text_buffers_teacher_cache_and_executed_feedback() {
    let h = Handle::new(2, 0, 1);
    let quiet = h.copy();
    let first = snapshot(&h);
    for encoding in [0, 1] {
        // reason: text supplies only null or valid pointer/length pairs.
        let brief = text(|buf, cap, len| unsafe { sb_brief_text(h.0, encoding, buf, cap, len) });
        assert!(brief.is_ok_and(|s| s.starts_with("version 1\n") && !s.contains("seed")));
    }
    assert_eq!(h.display().as_ref().map(|s| s.lines().count()), Ok(15));
    let mut ep = Episode::new(ALL_TIERS[1], 0);
    let mut pilot = ClassicalPilot::new(ep.brief());
    for i in 0..12 {
        let proposed = pilot.decide(ep.brief(), &ep.observe());
        assert_eq!(h.teacher(0, 0, 0), Ok(action(&proposed, Ticks)));
        assert_eq!(h.teacher(0, u32::MAX, 0), Ok(action(&proposed, Ticks)));
        let projected = project_to_ladder16(&proposed, ep.brief().max_turn_ticks);
        assert_eq!(h.teacher(0, 0, 1), Ok(action(&projected, Ladder16)));
        let stretched = if proposed.on_ticks == [0; 16] {
            Command {
                coast_ticks: (proposed.coast_ticks * 2).min(ep.brief().max_turn_ticks),
                ..proposed
            }
        } else {
            proposed
        };
        assert_eq!(h.teacher(1, 2, 0), Ok(action(&stretched, Ticks)));
        let clone = h.copy();
        assert_eq!(clone.teacher(0, 0, 0), Ok(action(&proposed, Ticks)));
        assert_eq!(snapshot(&h), snapshot(&quiet));
        if i == 0 {
            assert_eq!(snapshot(&h), first);
        }
        let cmd = if i % 2 == 0 { projected } else { stretched };
        let input = action(&cmd, Ticks);
        assert!(ep.step_turn(cmd).is_ok());
        pilot.note_executed(cmd);
        assert_eq!(h.step(0, input.as_bytes()).0, 0);
        assert_eq!(quiet.step(0, input.as_bytes()).0, 0);
        assert_eq!(hashes(h.hashes()), dock_hashes(&ep));
    }
    assert_eq!(h.teacher(0, 0, 0), quiet.teacher(0, 0, 0));
}

#[test]
fn oracle_parameters_apply_to_the_cached_classical_decision_and_its_clone() {
    let h = Handle::new(1, 0, 1);
    let mut ep = Episode::new(ALL_TIERS[0], 0);
    let mut pilot = ClassicalPilot::new(ep.brief());
    // reason: the pinned Tier 1, seed 0 classical flight is a strict success.
    let reference = reference_flight(ALL_TIERS[0], 0).expect("strict reference");
    for _ in 0..reference.turns {
        let proposed = pilot.decide(ep.brief(), &ep.observe());
        // Look ahead only near the end, so the debug test stays short.
        if ep.observe().tick > 84_000 && proposed.on_ticks == [0; 16] {
            let before = snapshot(&h);
            for (param, factor) in [(100, 1.0), (175, 1.75)] {
                let expected = oracle_coast(
                    &ep,
                    &pilot,
                    proposed,
                    &reference,
                    &OracleBudget {
                        impulse_factor: factor,
                        time_factor: factor,
                    },
                );
                assert_eq!(h.teacher(2, param, 0), Ok(action(&expected, Ticks)));
                let clone = h.copy();
                let ladder = project_to_ladder16(&expected, ep.brief().max_turn_ticks);
                assert_eq!(clone.teacher(2, param, 1), Ok(action(&ladder, Ladder16)));
                assert_eq!(clone.teacher(0, 0, 0), Ok(action(&proposed, Ticks)));
                assert_eq!(snapshot(&clone), before);
            }
            assert_eq!(h.teacher(0, 0, 0), Ok(action(&proposed, Ticks)));
            assert_eq!(snapshot(&h), before);
            return;
        }
        assert!(ep.step_turn(proposed).is_ok());
        assert_eq!(h.step(0, action(&proposed, Ticks).as_bytes()).0, 0);
    }
    panic!("the pinned flight must supply a near-terminal pure coast fixture");
}

#[test]
#[ignore = "searching for a generated non-strict reference is too slow in debug"]
fn oracle_rejects_a_missing_strict_reference_before_buffer_sizing() {
    let fixture = (7000..7100).find(|&seed| reference_flight(ALL_TIERS[5], seed).is_none());
    // reason: exercise the oracle on a flight selected by the documented precondition.
    let seed = fixture.expect("non-strict Tier 6 reference in the public seed search");
    let h = Handle::new(6, seed, 1);
    let before = snapshot(&h);
    assert_eq!(h.teacher(2, 99, 0), Err(-4));
    assert_eq!(h.teacher(2, 100, 0), Err(-9));
    assert_eq!(h.copy().teacher(2, 175, 1), Err(-9));
    assert_eq!(snapshot(&h), before);
    let fresh = Handle::new(6, seed, 1);
    assert_eq!(h.teacher(0, 0, 0), fresh.teacher(0, 0, 0));
}

fn action(cmd: &Command, encoding: spacebench_text::ActionEncoding) -> String {
    let mut s = String::new();
    assert_eq!(render_action(cmd, encoding, &mut s), Ok(()));
    s
}

fn assert_accepted(turn: SbTurn, report: TurnReport, outcome: i32) {
    use spacebench_dock::InterruptReason::*;
    let (code, arg) = match report.interrupt {
        Completed => (0, None),
        Terminal(_) => (1, Some(outcome)),
        HoldAcquired(n) => (2, Some(i32::from(n))),
        ZoneChanged(z) => (
            3,
            Some(match z {
                Zone::OuterApproach => 0,
                Zone::KeepOutCorridor => 1,
                Zone::NearField => 2,
                Zone::Terminal => 3,
            }),
        ),
        ActuatorAlarm => (4, None),
        LowImpulse => (5, None),
    };
    assert_eq!(
        (turn.elapsed_turn_ticks, turn.interrupt, turn.outcome),
        (report.elapsed_turn_ticks, code, outcome)
    );
    if let Some(arg) = arg {
        assert_eq!(turn.interrupt_arg, arg);
    }
}

fn outcome_code(outcome: Option<TerminalOutcome>) -> i32 {
    use spacebench_dock::FailureReason::*;
    match outcome {
        None => 0,
        Some(TerminalOutcome::Docked) => 1,
        Some(TerminalOutcome::Failed(ContactOutOfLimits)) => 2,
        Some(TerminalOutcome::Failed(HullCollision)) => 3,
        Some(TerminalOutcome::Failed(CorridorBreach)) => 4,
        Some(TerminalOutcome::Failed(FuelExhausted)) => 5,
        Some(TerminalOutcome::Failed(Timeout)) => 6,
    }
}

fn comparison_flight(number: u32, tier: spacebench_dock::Tier, seed: u64) -> (u64, u32, [u64; 5]) {
    let mut dock = Episode::new(tier, seed);
    let mut textual = dock;
    let mut direct_pilot = ClassicalPilot::new(dock.brief());
    let mut text_pilot = direct_pilot;
    let ffi = Handle::new(number, seed, 1);
    while dock.outcome().is_none() {
        let observed = textual.observe();
        let p = textual.brief().display_precision;
        let mut render = String::new();
        assert_eq!(render_display(&observed, &p, &mut render), Ok(()));
        assert_eq!(ffi.display(), Ok(render.clone()));
        // reason: every real flight display renders in the declared precision.
        let parsed = parse_display(&render, &p).expect("rendered display");
        let direct = direct_pilot.decide(dock.brief(), &dock.observe());
        let encoded = text_pilot.decide(textual.brief(), &parsed);
        let input = action(&encoded, Ticks);
        assert_eq!(ffi.teacher(0, 0, 0), Ok(input.clone()));
        assert_eq!(parse_action(&input, Ticks), Ok(direct));
        // reason: the generated brief admits the classical command.
        let report = dock.step_turn(direct).expect("raw classical turn");
        // reason: the generated brief admits the parsed classical command.
        let via_text = parse_action(&input, Ticks).expect("rendered action");
        assert_eq!(textual.step_turn(via_text), Ok(report));
        let (status, turn) = ffi.step(0, input.as_bytes());
        assert_eq!(status, 0);
        assert_accepted(turn, report, outcome_code(dock.outcome()));
        assert_eq!(dock.hashes(), textual.hashes(), "{tier:?}, seed {seed}");
        assert_eq!(
            dock_hashes(&dock),
            hashes(ffi.hashes()),
            "{tier:?}, seed {seed}"
        );
        let m = dock.metrics();
        let f = ffi.metrics();
        assert_eq!(
            (f.elapsed_ticks, f.turns_taken, f.safety_violations),
            (m.elapsed_ticks, m.turns_taken, m.safety_violations)
        );
        assert_eq!(f.holds_completed, m.holds_completed.map(u8::from));
        assert_eq!(f.total_impulse_n_s.to_bits(), m.total_impulse_n_s.to_bits());
        assert_eq!(
            f.remaining_impulse_n_s.to_bits(),
            dock.truth().remaining_impulse_n_s.to_bits()
        );
        assert_eq!(f.outcome, outcome_code(m.outcome));
        assert_eq!(
            f.strict_success,
            u8::from(
                m.outcome == Some(TerminalOutcome::Docked)
                    && m.holds_completed == [true; 3]
                    && m.safety_violations == 0
            )
        );
    }
    assert_eq!(ffi.teacher(2, 100, 0), Err(-12));
    assert_eq!(ffi.teacher(0, 0, 0), Err(-12));
    assert_eq!(ffi.teacher(0, 0, 4), Err(-4));
    let end = outcome_code(dock.outcome());
    check_rejection(ffi.step(0, b"coast x"), -6, 7, end);
    check_rejection(ffi.step(0, b"coast 1"), -7, 5, end);
    let m = dock.metrics();
    (m.elapsed_ticks, m.turns_taken, dock_hashes(&dock))
}

const PINS: [(u64, u32, [u64; 5]); 6] = [
    (
        85529,
        332,
        [
            0x7f3a9208632078b5,
            0xf8b75dc385d9d9e0,
            0x99a1ad9c44fed90e,
            0xc0c4d7890b4dc09a,
            0x7998f479f37da269,
        ],
    ),
    (
        88764,
        347,
        [
            0x14543565e542a8df,
            0xbbd5555ee3aee67f,
            0x283f4adc73773783,
            0xbf0b55def95b7d12,
            0xcac6759d411314e4,
        ],
    ),
    (
        89276,
        349,
        [
            0x85121f646b69a479,
            0xed1d715a8dbbb40b,
            0xfe9ca6c15401ee03,
            0x763a5a6f01b91a56,
            0xd83e19c13ae3d0cb,
        ],
    ),
    (
        87930,
        360,
        [
            0x2e39aa2bafbcb172,
            0xccc1e44a26d068d8,
            0x1b77036fb0013ca0,
            0xfb16e91521c6c500,
            0xbcd8f340537da331,
        ],
    ),
    (
        90876,
        358,
        [
            0xeb5479a1c641c89c,
            0x98be11f7ad49e4f8,
            0xc52e09485a1e5207,
            0x1b9560ac17d36613,
            0x84db01d8ffed216f,
        ],
    ),
    (
        95373,
        415,
        [
            0xa0609fb41265648d,
            0xfef658d54898e6b3,
            0x17abe8b625560741,
            0x150595d26c2569e9,
            0x0116e82ef7078dbd,
        ],
    ),
];

#[test]
#[ignore = "three full simulation paths on all six tiers exceed the debug time budget"]
fn pinned_dock_text_and_ffi_agreement() {
    for ((number, tier), pin) in (1..).zip(ALL_TIERS).zip(PINS) {
        assert_eq!(comparison_flight(number, tier, 0), pin, "tier {number}");
    }
}

#[test]
#[ignore = "90 full simulation paths exceed the debug time budget"]
fn fresh_seeds_dock_text_and_ffi_agreement() {
    for seed in 7000..=7004 {
        for (number, tier) in (1..).zip(ALL_TIERS) {
            comparison_flight(number, tier, seed);
        }
    }
}
