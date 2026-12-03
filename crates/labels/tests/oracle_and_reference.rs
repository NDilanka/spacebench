//! Tests for `reference_flight` and `oracle_coast`.
//!
//! The oracle tests start from a real classical state at a pure-coast decision. The independent
//! evaluation rebuilds the contract's candidate loop from the public API and compares its choice
//! with the library's choice.

use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::{ClassicalPilot, Command, Episode, Pilot, TerminalOutcome, Tier};
use spacebench_labels::{
    DEFAULT_ORACLE_BUDGET, DecisionRecord, MAX_TURNS_PER_FLIGHT, OracleBudget, ReferenceFlight,
    Teacher, fly, oracle_coast, reference_flight,
};
use spacebench_text::ActionEncoding;

/// A pure coast of `coast_ticks` with every jet off.
fn coast(coast_ticks: u32) -> Command {
    Command {
        coast_ticks,
        ..Command::default()
    }
}

/// A classical flight stopped at the first decision whose command is a pure coast with a positive
/// coast. Returns the episode, the classical pilot after that `decide`, and the proposed command.
fn pure_coast_state(tier: Tier, seed: u64) -> (Episode, ClassicalPilot, Command) {
    let mut ep = Episode::new(tier, seed);
    let brief = *ep.brief();
    let mut pilot = ClassicalPilot::new(&brief);
    while ep.outcome().is_none() && ep.metrics().turns_taken < MAX_TURNS_PER_FLIGHT {
        let cmd = pilot.decide(&brief, &ep.observe());
        if cmd.on_ticks.iter().all(|&ticks| ticks == 0) && cmd.coast_ticks > 0 {
            return (ep, pilot, cmd);
        }
        // reason: the classical pilot emits only commands that pass validation under its brief.
        ep.step_turn(cmd)
            .expect("classical pilot emitted an invalid command");
        pilot.note_executed(cmd);
    }
    panic!("{tier:?} seed {seed}: the classical flight never proposed a pure coast");
}

/// The same classical flight run to its end.
fn finished_episode(tier: Tier, seed: u64) -> Episode {
    let mut ep = Episode::new(tier, seed);
    let brief = *ep.brief();
    let mut pilot = ClassicalPilot::new(&brief);
    while ep.outcome().is_none() && ep.metrics().turns_taken < MAX_TURNS_PER_FLIGHT {
        let cmd = pilot.decide(&brief, &ep.observe());
        // reason: the classical pilot emits only commands that pass validation under its brief.
        ep.step_turn(cmd)
            .expect("classical pilot emitted an invalid command");
        pilot.note_executed(cmd);
    }
    assert!(
        ep.outcome().is_some(),
        "{tier:?} seed {seed}: flight did not end"
    );
    ep
}

/// The candidate coasts of the contract for a proposed coast `coast` in a room of `room`:
/// `coast, 2c, 4c, 8c, 1000, room`, each capped at `room`, without values below `coast`,
/// sorted ascending, with duplicates removed.
fn candidate_set(coast: u32, room: u32) -> Vec<u32> {
    let mut values: Vec<u32> = [
        coast,
        coast.saturating_mul(2),
        coast.saturating_mul(4),
        coast.saturating_mul(8),
        1000,
        room,
    ]
    .into_iter()
    .map(|value| value.min(room))
    .filter(|&value| value >= coast)
    .collect();
    values.sort_unstable();
    values.dedup();
    values
}

/// Totals of one candidate flight, read from its final metrics.
struct Totals {
    turns: u32,
    ticks: u64,
    impulse_n_s: f64,
    strict: bool,
}

/// Flies one candidate pure coast on copies of `ep` and `pilot`, following the contract: the
/// copy steps the coast, is told it through `note_executed`, and then the copied pilot flies to
/// the end or to the turn cap. `None` if the simulator refuses the candidate turn.
fn fly_candidate(ep: &Episode, pilot: &ClassicalPilot, coast_ticks: u32) -> Option<Totals> {
    let mut flight = *ep;
    let mut copy = *pilot;
    let candidate = coast(coast_ticks);
    flight.step_turn(candidate).ok()?;
    copy.note_executed(candidate);
    while flight.outcome().is_none() && flight.metrics().turns_taken < MAX_TURNS_PER_FLIGHT {
        let cmd = copy.decide(flight.brief(), &flight.observe());
        if flight.step_turn(cmd).is_err() {
            break;
        }
        copy.note_executed(cmd);
    }
    let metrics = flight.metrics();
    let strict = metrics.outcome == Some(TerminalOutcome::Docked)
        && metrics.holds_completed.iter().all(|&held| held)
        && metrics.safety_violations == 0;
    Some(Totals {
        turns: metrics.turns_taken,
        ticks: metrics.elapsed_ticks,
        impulse_n_s: metrics.total_impulse_n_s,
        strict,
    })
}

/// The contract's choice for one pure-coast decision, written from the contract text with the
/// public API: the fewest total turns among qualifying candidates, the longer coast on a tie.
fn expected_coast(
    ep: &Episode,
    pilot: &ClassicalPilot,
    proposed: Command,
    reference: &ReferenceFlight,
    budget: &OracleBudget,
) -> Command {
    let room = ep.brief().max_turn_ticks;
    // (total turns, coast) of the best qualifying candidate so far.
    let mut best: Option<(u32, u32)> = None;
    for candidate in candidate_set(proposed.coast_ticks, room) {
        let Some(totals) = fly_candidate(ep, pilot, candidate) else {
            continue;
        };
        let within_budget = totals.impulse_n_s <= budget.impulse_factor * reference.impulse_n_s
            && (totals.ticks as f64) <= budget.time_factor * (reference.ticks as f64);
        if !(totals.strict && within_budget) {
            continue;
        }
        let better = match best {
            None => true,
            Some((turns, best_coast)) => {
                totals.turns < turns || (totals.turns == turns && candidate > best_coast)
            }
        };
        if better {
            best = Some((totals.turns, candidate));
        }
    }
    match best {
        Some((_, coast_ticks)) => Command {
            coast_ticks,
            ..proposed
        },
        None => proposed,
    }
}

/// Reference of a seed that must be a strict classical success.
fn strict_reference(tier: Tier, seed: u64) -> ReferenceFlight {
    // reason: the tests only use seeds that the classical pilot docks with all holds.
    reference_flight(tier, seed).expect("classical flight is a strict success")
}

#[test]
fn reference_flight_of_tier1_seed0_is_the_pinned_332_turn_flight() {
    let reference = strict_reference(Tier::Tier1, 0);
    assert_eq!(reference.turns, 332);
    assert_eq!(reference.ticks, 85_529);
    let mut ignore = |_: &DecisionRecord<'_>| {};
    let summary = fly(
        Tier::Tier1,
        0,
        Teacher::Classical,
        ActionEncoding::Ticks,
        &mut ignore,
    );
    assert_eq!(
        reference.impulse_n_s.to_bits(),
        summary.impulse_n_s.to_bits()
    );
}

#[test]
#[ignore = "flies 180 classical flights; run with `cargo test --release -- --ignored`"]
fn reference_flight_agrees_with_the_classical_flight_on_seeds_2000_to_2029() {
    let mut strict_count = 0;
    for tier in ALL_TIERS {
        for seed in 2000u64..2030 {
            let mut ignore = |_: &DecisionRecord<'_>| {};
            let summary = fly(
                tier,
                seed,
                Teacher::Classical,
                ActionEncoding::Ticks,
                &mut ignore,
            );
            let reference = reference_flight(tier, seed);
            assert_eq!(reference.is_some(), summary.strict, "{tier:?} seed {seed}");
            if let Some(reference) = reference {
                strict_count += 1;
                assert_eq!(reference.turns, summary.turns, "{tier:?} seed {seed}");
                assert_eq!(reference.ticks, summary.ticks, "{tier:?} seed {seed}");
                assert_eq!(
                    reference.impulse_n_s.to_bits(),
                    summary.impulse_n_s.to_bits(),
                    "{tier:?} seed {seed}"
                );
            }
        }
    }
    eprintln!("classical strict successes on seeds 2000 to 2029: {strict_count} of 180");
}

#[test]
fn oracle_coast_returns_the_proposed_command_for_a_firing_command() {
    let (ep, pilot, _) = pure_coast_state(Tier::Tier1, 0);
    let reference = strict_reference(Tier::Tier1, 0);
    let mut on_ticks = [0u32; 16];
    on_ticks[0] = 7;
    let firing = Command {
        on_ticks,
        coast_ticks: 300,
    };
    assert_eq!(
        oracle_coast(&ep, &pilot, firing, &reference, &DEFAULT_ORACLE_BUDGET),
        firing
    );
}

#[test]
fn oracle_coast_returns_the_proposed_command_for_a_zero_coast() {
    let (ep, pilot, _) = pure_coast_state(Tier::Tier1, 0);
    let reference = strict_reference(Tier::Tier1, 0);
    assert_eq!(
        oracle_coast(&ep, &pilot, coast(0), &reference, &DEFAULT_ORACLE_BUDGET),
        coast(0)
    );
}

#[test]
fn oracle_coast_returns_the_proposed_command_once_the_episode_has_ended() {
    let ep = finished_episode(Tier::Tier1, 0);
    let pilot = ClassicalPilot::new(ep.brief());
    let reference = strict_reference(Tier::Tier1, 0);
    assert_eq!(
        oracle_coast(&ep, &pilot, coast(100), &reference, &DEFAULT_ORACLE_BUDGET),
        coast(100)
    );
}

#[test]
fn oracle_coast_returns_the_proposed_command_when_no_candidate_fits_the_budget() {
    let (ep, pilot, proposed) = pure_coast_state(Tier::Tier1, 0);
    let reference = strict_reference(Tier::Tier1, 0);
    let tight = OracleBudget {
        impulse_factor: 0.0,
        time_factor: 0.0,
    };
    assert_eq!(
        oracle_coast(&ep, &pilot, proposed, &reference, &tight),
        proposed
    );
}

#[test]
fn oracle_coast_does_not_modify_its_inputs() {
    let (ep, pilot, proposed) = pure_coast_state(Tier::Tier1, 0);
    let reference = strict_reference(Tier::Tier1, 0);
    let episode_before = ep;
    let pilot_before = format!("{pilot:?}");
    let hashes_before = ep.hashes();
    let pilot_copy_before = pilot;
    let first = oracle_coast(&ep, &pilot, proposed, &reference, &DEFAULT_ORACLE_BUDGET);
    let second = oracle_coast(&ep, &pilot, proposed, &reference, &DEFAULT_ORACLE_BUDGET);
    assert_eq!(
        first, second,
        "the result must be a pure function of its arguments"
    );
    assert_eq!(ep, episode_before, "the episode changed");
    assert_eq!(ep.hashes(), hashes_before, "the episode hashes changed");
    assert_eq!(format!("{pilot:?}"), pilot_before, "the pilot changed");
    // A copy of the pilot taken before the oracle runs makes the same next decision as one taken
    // after it.
    let display = ep.observe();
    let mut before = pilot_copy_before;
    let mut after = pilot;
    assert_eq!(
        before.decide(ep.brief(), &display),
        after.decide(ep.brief(), &display),
        "the next pilot decision changed"
    );
}

#[test]
fn oracle_coast_returns_a_documented_candidate() {
    let (ep, pilot, proposed) = pure_coast_state(Tier::Tier1, 0);
    let reference = strict_reference(Tier::Tier1, 0);
    let chosen = oracle_coast(&ep, &pilot, proposed, &reference, &DEFAULT_ORACLE_BUDGET);
    assert_eq!(
        chosen.on_ticks, proposed.on_ticks,
        "only the coast may change"
    );
    let room = ep.brief().max_turn_ticks;
    assert!(
        chosen == proposed
            || candidate_set(proposed.coast_ticks, room).contains(&chosen.coast_ticks),
        "coast {} is not a candidate of proposed coast {} with room {room}",
        chosen.coast_ticks,
        proposed.coast_ticks
    );
}

#[test]
fn oracle_coast_matches_the_contract_evaluated_independently_on_tier1_seed0() {
    let (ep, pilot, proposed) = pure_coast_state(Tier::Tier1, 0);
    let reference = strict_reference(Tier::Tier1, 0);
    let library = oracle_coast(&ep, &pilot, proposed, &reference, &DEFAULT_ORACLE_BUDGET);
    let independent = expected_coast(&ep, &pilot, proposed, &reference, &DEFAULT_ORACLE_BUDGET);
    assert_eq!(
        library, independent,
        "proposed coast {}",
        proposed.coast_ticks
    );
}

#[test]
#[ignore = "evaluates every candidate on six tiers; run with `cargo test --release -- --ignored`"]
fn oracle_coast_matches_the_contract_evaluated_independently_on_all_tiers() {
    for tier in ALL_TIERS {
        let (ep, pilot, proposed) = pure_coast_state(tier, 0);
        let reference = strict_reference(tier, 0);
        let library = oracle_coast(&ep, &pilot, proposed, &reference, &DEFAULT_ORACLE_BUDGET);
        let independent = expected_coast(&ep, &pilot, proposed, &reference, &DEFAULT_ORACLE_BUDGET);
        assert_eq!(library, independent, "{tier:?} seed 0");
    }
}

#[test]
#[ignore = "each oracle decision flies up to six candidate flights; run with `cargo test --release -- --ignored`"]
fn budget_oracle_flights_record_their_reference_and_end() {
    for seed in [2000u64, 2001] {
        let mut ignore = |_: &DecisionRecord<'_>| {};
        let summary = fly(
            Tier::Tier1,
            seed,
            Teacher::BudgetOracle(DEFAULT_ORACLE_BUDGET),
            ActionEncoding::Ticks,
            &mut ignore,
        );
        assert_eq!(
            summary.reference,
            reference_flight(Tier::Tier1, seed),
            "seed {seed}"
        );
        assert!(
            summary.outcome.is_some() || summary.turns == MAX_TURNS_PER_FLIGHT,
            "seed {seed}: stopped early"
        );
    }
}
