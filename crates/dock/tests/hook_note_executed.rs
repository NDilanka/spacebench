//! Tests for the executed-command hook `ClassicalPilot::note_executed`.
//!
//! The hook replaces the pilot's memory of its last command with the command the host
//! really executed. A host that executes exactly what `decide` returned changes nothing by
//! calling it, so flights with the hook must match flights without it and the pinned values.

use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::{ClassicalPilot, Command, Episode, Pilot, PublicBrief, TerminalOutcome, Tier};

/// Pinned values for one tier's seed-0 flight. Hashes are written as 16 hex digits.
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

fn hex(v: u64) -> String {
    format!("{v:016x}")
}

/// Flies seed 0 of `tier` with `ClassicalPilot`. When `with_hook` is set, the host calls
/// `note_executed` with the executed command after every accepted turn.
fn fly(tier: Tier, with_hook: bool) -> Episode {
    let mut ep = Episode::new(tier, 0);
    let brief = *ep.brief();
    let mut pilot = ClassicalPilot::new(&brief);
    while ep.outcome().is_none() {
        let obs = ep.observe();
        let cmd = pilot.decide(&brief, &obs);
        // reason: ClassicalPilot emits only commands that pass validation under its brief.
        let report = ep.step_turn(cmd).expect("pilot emitted invalid command");
        if with_hook {
            pilot.note_executed(cmd);
        }
        if report.outcome.is_some() {
            break;
        }
    }
    ep
}

/// A coast-only command coasts four times as long, capped at `max_turn_ticks`.
/// The product is taken in u64 so it cannot overflow.
fn stretch_coast(decided: Command, brief: &PublicBrief) -> Command {
    let mut executed = decided;
    let stretched = u64::from(decided.coast_ticks) * 4;
    let capped = std::cmp::min(stretched, u64::from(brief.max_turn_ticks));
    // reason: capped is at most brief.max_turn_ticks, which is a u32, so it always fits.
    executed.coast_ticks = u32::try_from(capped).expect("capped coast fits in u32");
    executed
}

/// A firing command: jet 0 pulses for the minimum pulse width, with no coast.
fn firing_alternative(brief: &PublicBrief) -> Command {
    let mut on_ticks = [0_u32; 16];
    on_ticks[0] = brief.min_pulse_ticks;
    Command {
        on_ticks,
        coast_ticks: 0,
    }
}

#[test]
fn hook_with_the_executed_command_leaves_all_six_flights_bit_identical() {
    for (tier, pin) in ALL_TIERS.into_iter().zip(PINS.iter()) {
        let plain = fly(tier, false);
        let hooked = fly(tier, true);
        let h_hook = hooked.hashes();
        assert_eq!(h_hook, plain.hashes(), "{tier:?}: the hook changed the flight");
        let m = hooked.metrics();
        assert_eq!(m.outcome, Some(TerminalOutcome::Docked), "{tier:?} did not dock");
        assert_eq!(m.elapsed_ticks, pin.ticks, "{tier:?} elapsed ticks");
        assert_eq!(m.turns_taken, pin.turns, "{tier:?} turns taken");
        assert_eq!(hex(h_hook.config_hash), pin.config, "{tier:?} config hash");
        assert_eq!(hex(h_hook.truth_hash), pin.truth, "{tier:?} truth hash");
        assert_eq!(hex(h_hook.display_hash), pin.display, "{tier:?} display hash");
        assert_eq!(hex(h_hook.command_hash), pin.command, "{tier:?} command hash");
        assert_eq!(hex(h_hook.outcome_hash), pin.outcome, "{tier:?} outcome hash");
    }
}

#[test]
fn stretched_coast_flight_still_docks_on_tier1() {
    let mut ep = Episode::new(Tier::Tier1, 0);
    let brief = *ep.brief();
    let mut pilot = ClassicalPilot::new(&brief);
    let mut stretched_turns = 0_u32;
    while ep.outcome().is_none() {
        let obs = ep.observe();
        let decided = pilot.decide(&brief, &obs);
        let coasts_only = decided.on_ticks.iter().all(|&t| t == 0);
        let executed = if coasts_only {
            stretched_turns += 1;
            stretch_coast(decided, &brief)
        } else {
            decided
        };
        // reason: a stretched coast is non-zero and capped, so it passes validation.
        let report = ep.step_turn(executed).expect("stretched command is valid");
        pilot.note_executed(executed);
        if report.outcome.is_some() {
            break;
        }
    }
    let m = ep.metrics();
    println!(
        "stretched-coast tier1 seed0: outcome={:?} turns={} ticks={} total_impulse_n_s={:?} stretched_turns={}",
        m.outcome, m.turns_taken, m.elapsed_ticks, m.total_impulse_n_s, stretched_turns
    );
    assert_eq!(m.outcome, Some(TerminalOutcome::Docked), "stretched flight did not dock: {m:?}");
    assert_eq!(m.holds_completed, [true, true, true], "missed holds: {:?}", m.holds_completed);
    assert_eq!(m.safety_violations, 0, "stretched flight had safety violations");
}

#[test]
fn note_executed_changes_the_next_decision_of_a_clone() {
    let mut total_points = 0_u32;
    let mut total_differing = 0_u32;
    for tier in ALL_TIERS {
        let mut ep = Episode::new(tier, 0);
        let brief = *ep.brief();
        let mut pilot = ClassicalPilot::new(&brief);
        let alt = firing_alternative(&brief);
        let mut points = 0_u32;
        let mut differing = 0_u32;
        while ep.outcome().is_none() {
            let obs = ep.observe();
            let cmd = pilot.decide(&brief, &obs);
            // Twin A will hear the command the host ran. Twin B will hear a different firing command.
            let mut twin_a = pilot;
            let mut twin_b = pilot;
            twin_b.note_executed(alt);
            // reason: ClassicalPilot emits only commands that pass validation under its brief.
            let report = ep.step_turn(cmd).expect("pilot emitted invalid command");
            pilot.note_executed(cmd);
            if report.outcome.is_some() {
                break;
            }
            twin_a.note_executed(cmd);
            let next = ep.observe();
            let decision_a = twin_a.decide(&brief, &next);
            let decision_b = twin_b.decide(&brief, &next);
            points += 1;
            if decision_a != decision_b {
                differing += 1;
            }
        }
        println!("{tier:?}: decision points={points} differing={differing}");
        total_points += points;
        total_differing += differing;
    }
    assert!(
        total_differing > 0,
        "no next decision differed across {total_points} clone points"
    );
}
