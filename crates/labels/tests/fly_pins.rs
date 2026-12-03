//! Tests for `fly`: the pinned seed-0 classical flights, the decision stream, the coast rule at
//! multiplier 1, the Ladder16 projection, and the random teacher.
//!
//! The pinned values are the seed-0 classical flights that `crates/dock/tests/hook_note_executed.rs`
//! also pins. A mismatch means the referee or the classical pilot changed. Report it; do not
//! re-pin it here.

use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::{Command, Episode, TerminalOutcome, Tier};
use spacebench_labels::{DecisionRecord, FlightSummary, MAX_TURNS_PER_FLIGHT, Teacher, fly};
use spacebench_text::{ActionEncoding, parse_action, project_to_ladder16, render_action};

/// Pinned values for one tier's seed-0 classical flight. Hashes are written as 16 hex digits.
struct Pin {
    ticks: u64,
    turns: u32,
    config: &'static str,
    truth: &'static str,
    display: &'static str,
    command: &'static str,
    outcome: &'static str,
}

/// Pinned values in `ALL_TIERS` order (Tier 1 to Tier 6), seed 0.
const PINS: [Pin; 6] = [
    Pin {
        ticks: 85_529,
        turns: 332,
        config: "7f3a9208632078b5",
        truth: "f8b75dc385d9d9e0",
        display: "99a1ad9c44fed90e",
        command: "c0c4d7890b4dc09a",
        outcome: "7998f479f37da269",
    },
    Pin {
        ticks: 88_764,
        turns: 347,
        config: "14543565e542a8df",
        truth: "bbd5555ee3aee67f",
        display: "283f4adc73773783",
        command: "bf0b55def95b7d12",
        outcome: "cac6759d411314e4",
    },
    Pin {
        ticks: 89_276,
        turns: 349,
        config: "85121f646b69a479",
        truth: "ed1d715a8dbbb40b",
        display: "fe9ca6c15401ee03",
        command: "763a5a6f01b91a56",
        outcome: "d83e19c13ae3d0cb",
    },
    Pin {
        ticks: 87_930,
        turns: 360,
        config: "2e39aa2bafbcb172",
        truth: "ccc1e44a26d068d8",
        display: "1b77036fb0013ca0",
        command: "fb16e91521c6c500",
        outcome: "bcd8f340537da331",
    },
    Pin {
        ticks: 90_876,
        turns: 358,
        config: "eb5479a1c641c89c",
        truth: "98be11f7ad49e4f8",
        display: "c52e09485a1e5207",
        command: "1b9560ac17d36613",
        outcome: "84db01d8ffed216f",
    },
    Pin {
        ticks: 95_373,
        turns: 415,
        config: "a0609fb41265648d",
        truth: "fef658d54898e6b3",
        display: "17abe8b625560741",
        command: "150595d26c2569e9",
        outcome: "0116e82ef7078dbd",
    },
];

fn hex(value: u64) -> String {
    format!("{value:016x}")
}

/// One decision as the callback saw it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    turn: u32,
    tick: u64,
    teacher_cmd: Command,
    executed_cmd: Command,
}

/// Flies `(tier, seed)` and records every callback in order.
fn fly_recorded(
    tier: Tier,
    seed: u64,
    teacher: Teacher,
    encoding: ActionEncoding,
) -> (FlightSummary, Vec<Row>) {
    let mut rows = Vec::new();
    let summary = {
        let mut on_decision = |record: &DecisionRecord<'_>| {
            rows.push(Row {
                turn: record.turn,
                tick: record.tick,
                teacher_cmd: record.teacher_cmd,
                executed_cmd: record.executed_cmd,
            });
        };
        fly(tier, seed, teacher, encoding, &mut on_decision)
    };
    (summary, rows)
}

#[test]
fn seed_zero_classical_flights_match_the_pinned_hashes() {
    for (tier, pin) in ALL_TIERS.into_iter().zip(PINS.iter()) {
        let (summary, _) = fly_recorded(tier, 0, Teacher::Classical, ActionEncoding::Ticks);
        assert_eq!(summary.teacher, Teacher::Classical, "{tier:?}");
        assert_eq!(summary.outcome, Some(TerminalOutcome::Docked), "{tier:?}");
        assert!(summary.strict, "{tier:?}: not a strict success");
        assert_eq!(summary.holds_completed, [true, true, true], "{tier:?}");
        assert_eq!(summary.safety_violations, 0, "{tier:?}");
        assert_eq!(summary.ticks, pin.ticks, "{tier:?}: ticks");
        assert_eq!(summary.turns, pin.turns, "{tier:?}: turns");
        assert_eq!(
            hex(summary.hashes.config_hash),
            pin.config,
            "{tier:?}: config_hash"
        );
        assert_eq!(
            hex(summary.hashes.truth_hash),
            pin.truth,
            "{tier:?}: truth_hash"
        );
        assert_eq!(
            hex(summary.hashes.display_hash),
            pin.display,
            "{tier:?}: display_hash"
        );
        assert_eq!(
            hex(summary.hashes.command_hash),
            pin.command,
            "{tier:?}: command_hash"
        );
        assert_eq!(
            hex(summary.hashes.outcome_hash),
            pin.outcome,
            "{tier:?}: outcome_hash"
        );
        assert_eq!(
            summary.reference, None,
            "{tier:?}: only BudgetOracle reports a reference"
        );
    }
}

#[test]
fn classical_callback_runs_once_per_turn_and_the_teacher_command_is_executed() {
    for tier in ALL_TIERS {
        let (summary, rows) = fly_recorded(tier, 0, Teacher::Classical, ActionEncoding::Ticks);
        assert_eq!(
            rows.len(),
            summary.turns as usize,
            "{tier:?}: one callback per accepted turn"
        );
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(
                row.turn as usize, index,
                "{tier:?}: turn numbers count from 0"
            );
            assert_eq!(
                row.teacher_cmd, row.executed_cmd,
                "{tier:?} turn {index}: the classical teacher changes nothing"
            );
        }
        assert_eq!(
            rows.first().map(|row| row.tick),
            Some(0),
            "{tier:?}: first decision at tick 0"
        );
        assert!(
            rows.windows(2).all(|pair| pair[0].tick <= pair[1].tick),
            "{tier:?}: decision ticks decrease"
        );
    }
}

#[test]
fn coast_rule_with_multiplier_one_flies_the_same_flights_as_classical() {
    for tier in ALL_TIERS {
        let (classical, classical_rows) =
            fly_recorded(tier, 0, Teacher::Classical, ActionEncoding::Ticks);
        let (rule, rule_rows) = fly_recorded(
            tier,
            0,
            Teacher::CoastRule { multiplier: 1 },
            ActionEncoding::Ticks,
        );
        assert_eq!(rule.hashes, classical.hashes, "{tier:?}: hashes differ");
        assert_eq!(rule.turns, classical.turns, "{tier:?}: turns differ");
        assert_eq!(rule.ticks, classical.ticks, "{tier:?}: ticks differ");
        assert_eq!(
            rule.impulse_n_s.to_bits(),
            classical.impulse_n_s.to_bits(),
            "{tier:?}: impulse differs"
        );
        assert_eq!(rule.outcome, classical.outcome, "{tier:?}");
        assert_eq!(rule.strict, classical.strict, "{tier:?}");
        assert_eq!(rule.holds_completed, classical.holds_completed, "{tier:?}");
        assert_eq!(
            rule.safety_violations, classical.safety_violations,
            "{tier:?}"
        );
        assert_eq!(
            rule_rows, classical_rows,
            "{tier:?}: decision streams differ"
        );
    }
}

#[test]
fn ladder16_executed_commands_render_on_the_ladder_and_project_the_teacher() {
    for tier in ALL_TIERS {
        let max_turn_ticks = Episode::new(tier, 2000).brief().max_turn_ticks;
        let (_, rows) = fly_recorded(tier, 2000, Teacher::Classical, ActionEncoding::Ladder16);
        assert!(!rows.is_empty(), "{tier:?}: no decisions recorded");
        for row in &rows {
            let mut text = String::new();
            let rendered = render_action(&row.executed_cmd, ActionEncoding::Ladder16, &mut text);
            assert!(
                rendered.is_ok(),
                "{tier:?} turn {}: executed command is off the ladder: {:?}",
                row.turn,
                row.executed_cmd
            );
            assert_eq!(
                parse_action(&text, ActionEncoding::Ladder16),
                Ok(row.executed_cmd),
                "{tier:?} turn {}: text {text:?} does not parse back",
                row.turn
            );
            assert_eq!(
                row.executed_cmd,
                project_to_ladder16(&row.teacher_cmd, max_turn_ticks),
                "{tier:?} turn {}: executed command is not the projection of the teacher",
                row.turn
            );
        }
    }
}

#[test]
fn random_teacher_executes_its_own_commands_and_stops_at_an_end_or_the_turn_cap() {
    for tier in ALL_TIERS {
        for seed in [0u64, 1] {
            let teacher = Teacher::Random { seed: 0x5eed };
            let (summary, rows) = fly_recorded(tier, seed, teacher, ActionEncoding::Ticks);
            assert_eq!(summary.teacher, teacher, "{tier:?} seed {seed}");
            assert_eq!(summary.reference, None, "{tier:?} seed {seed}");
            assert_eq!(
                rows.len(),
                summary.turns as usize,
                "{tier:?} seed {seed}: callbacks"
            );
            for row in &rows {
                assert_eq!(
                    row.teacher_cmd, row.executed_cmd,
                    "{tier:?} seed {seed} turn {}: random teacher alters nothing",
                    row.turn
                );
            }
            assert!(
                summary.outcome.is_some() || summary.turns == MAX_TURNS_PER_FLIGHT,
                "{tier:?} seed {seed}: stopped early at {} turns without an outcome",
                summary.turns
            );
        }
    }
}
