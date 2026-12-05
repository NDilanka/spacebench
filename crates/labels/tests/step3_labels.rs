use spacebench_dock::{
    ClassicalPilot, Command, Episode, EpisodeMetrics, FailureReason, Pilot, RandomPilot,
    TerminalOutcome, Tier,
};
use spacebench_labels::{
    DEFAULT_ORACLE_BUDGET, MAX_TURNS_PER_FLIGHT, OracleBudget, ReferenceFlight, Teacher, fly,
    is_strict_success, oracle_coast, reference_flight, stretch_pure_coast,
};
use spacebench_text::{
    ActionEncoding,
    ActionEncoding::{Ladder16, Ticks},
    project_to_ladder16,
};

fn coast(coast_ticks: u32) -> Command {
    Command {
        coast_ticks,
        ..Command::default()
    }
}

fn strict(metrics: &EpisodeMetrics) -> bool {
    metrics.outcome == Some(TerminalOutcome::Docked)
        && metrics.holds_completed == [true; 3]
        && metrics.safety_violations == 0
}

#[test]
fn strict_success_requires_each_condition() {
    let mut m = Episode::new(Tier::Tier1, 0).metrics();
    for outcome in [
        None,
        Some(TerminalOutcome::Docked),
        Some(TerminalOutcome::Failed(FailureReason::Timeout)),
    ] {
        m.outcome = outcome;
        for bits in 0..8 {
            m.holds_completed = [bits & 1 != 0, bits & 2 != 0, bits & 4 != 0];
            for violations in [0, 1, u32::MAX] {
                m.safety_violations = violations;
                assert_eq!(is_strict_success(&m), strict(&m), "{m:?}");
            }
        }
    }
}

#[test]
fn stretch_pure_coast_uses_exact_product_and_does_not_touch_pulses() {
    assert_eq!(stretch_pure_coast(coast(7), 1, 10), coast(7));
    assert_eq!(stretch_pure_coast(coast(7), 2, 100), coast(14));
    assert_eq!(stretch_pure_coast(coast(7), 2, 10), coast(10));
    assert_eq!(
        stretch_pure_coast(coast(u32::MAX), u32::MAX, 4000),
        coast(4000)
    );
    assert_eq!(stretch_pure_coast(coast(7), 0, 100), coast(0));
    let mut firing = coast(99);
    firing.on_ticks[9] = 7;
    assert_eq!(stretch_pure_coast(firing, 2, 4), firing);
}

fn compare_flight(tier: Tier, seed: u64, teacher: Teacher, encoding: ActionEncoding) {
    let mut ep = Episode::new(tier, seed);
    let mut classical = ClassicalPilot::new(ep.brief());
    let mut random = RandomPilot::new(match teacher {
        Teacher::Random { seed } => seed,
        _ => 0,
    });
    let summary = fly(tier, seed, teacher, encoding, &mut |rec| {
        let obs = ep.observe();
        assert_eq!(rec.turn, ep.metrics().turns_taken);
        assert_eq!(rec.tick, obs.tick);
        assert_eq!(*rec.display, obs);
        let proposed = match teacher {
            Teacher::Random { .. } => random.decide(ep.brief(), &obs),
            _ => classical.decide(ep.brief(), &obs),
        };
        assert_eq!(rec.teacher_cmd, proposed);
        let transformed = match teacher {
            Teacher::CoastRule { multiplier } if proposed.on_ticks == [0; 16] => {
                let product = u64::from(proposed.coast_ticks) * u64::from(multiplier);
                let capped = product.min(u64::from(ep.brief().max_turn_ticks));
                // reason: capped at a u32 value above.
                coast(u32::try_from(capped).expect("cap fits u32"))
            }
            _ => proposed,
        };
        let executed = if encoding == Ladder16 {
            project_to_ladder16(&transformed, ep.brief().max_turn_ticks)
        } else {
            transformed
        };
        assert_eq!(rec.executed_cmd, executed);
        assert!(
            ep.step_turn(rec.executed_cmd).is_ok(),
            "generated brief and decision rule"
        );
        if !matches!(teacher, Teacher::Random { .. }) {
            classical.note_executed(rec.executed_cmd);
        }
    });
    let m = ep.metrics();
    assert!(m.outcome.is_some() || m.turns_taken == MAX_TURNS_PER_FLIGHT);
    assert_eq!(
        (summary.tier, summary.seed, summary.teacher),
        (tier, seed, teacher)
    );
    assert_eq!(summary.strict, strict(&m));
    assert_eq!(summary.reference, None);
    assert_eq!(
        (summary.turns, summary.ticks, summary.impulse_n_s.to_bits()),
        (
            m.turns_taken,
            m.elapsed_ticks,
            m.total_impulse_n_s.to_bits()
        )
    );
    assert_eq!(
        (
            summary.outcome,
            summary.holds_completed,
            summary.safety_violations,
            summary.hashes
        ),
        (
            m.outcome,
            m.holds_completed,
            m.safety_violations,
            ep.hashes()
        )
    );
}

#[test]
fn fly_callback_is_pre_step_and_coast_ladder_pilot_hears_executed_command() {
    compare_flight(
        Tier::Tier1,
        0,
        Teacher::CoastRule { multiplier: 2 },
        Ladder16,
    );
}

#[test]
fn seeded_random_uses_its_own_decisions_and_is_repeatable() {
    let teacher = Teacher::Random { seed: u64::MAX };
    compare_flight(Tier::Tier1, 0, teacher, Ticks);
    let mut first = Vec::new();
    let mut second = Vec::new();
    let a = fly(Tier::Tier1, 0, teacher, Ticks, &mut |r| {
        first.push(r.executed_cmd)
    });
    let b = fly(Tier::Tier1, 0, teacher, Ticks, &mut |r| {
        second.push(r.executed_cmd)
    });
    assert_eq!(a, b);
    assert_eq!(first, second);
}

fn classical_trace(tier: Tier, seed: u64) -> (Episode, Vec<(Episode, ClassicalPilot, Command)>) {
    let mut ep = Episode::new(tier, seed);
    let mut pilot = ClassicalPilot::new(ep.brief());
    let mut trace = Vec::new();
    while ep.outcome().is_none() && ep.metrics().turns_taken < MAX_TURNS_PER_FLIGHT {
        let cmd = pilot.decide(ep.brief(), &ep.observe());
        trace.push((ep, pilot, cmd));
        assert!(ep.step_turn(cmd).is_ok());
    }
    (ep, trace)
}

#[test]
fn reference_flight_matches_unmodified_classical_metrics() {
    let (ep, _) = classical_trace(Tier::Tier1, 0);
    let m = ep.metrics();
    assert!(strict(&m));
    assert_eq!((m.elapsed_ticks, m.turns_taken), (85529, 332));
    assert_eq!(
        reference_flight(Tier::Tier1, 0),
        Some(ReferenceFlight {
            turns: m.turns_taken,
            ticks: m.elapsed_ticks,
            impulse_n_s: m.total_impulse_n_s,
        })
    );
}

fn rollout(mut ep: Episode, mut pilot: ClassicalPilot, ticks: u32) -> Option<EpisodeMetrics> {
    ep.step_turn(coast(ticks)).ok()?;
    pilot.note_executed(coast(ticks));
    while ep.outcome().is_none() && ep.metrics().turns_taken < 8000 {
        let cmd = pilot.decide(ep.brief(), &ep.observe());
        ep.step_turn(cmd).ok()?;
    }
    let metrics = ep.metrics();
    strict(&metrics).then_some(metrics)
}

#[test]
fn oracle_matches_brute_force_rollouts_with_total_budget_and_tie_rule() {
    let (ended, trace) = classical_trace(Tier::Tier1, 0);
    let m = ended.metrics();
    let reference = ReferenceFlight {
        turns: m.turns_taken,
        ticks: m.elapsed_ticks,
        impulse_n_s: m.total_impulse_n_s,
    };
    // Select a near-terminal prefix that produces a real tie on a minimum turn count.
    // Candidate outcomes come solely from the independent public simulation above.
    let mut exercised_tie = false;
    for &(ep, pilot, proposed) in trace.iter().rev().take(30) {
        if proposed.on_ticks != [0; 16] || proposed.coast_ticks == 0 {
            continue;
        }
        let room = ep.brief().max_turn_ticks;
        let c = proposed.coast_ticks;
        let mut candidates = [c, 2 * c, 4 * c, 8 * c, 1000, room]
            .map(|n| n.min(room))
            .to_vec();
        candidates.retain(|&n| n >= c);
        candidates.sort_unstable();
        candidates.dedup();
        let outcomes: Vec<_> = candidates
            .into_iter()
            .filter_map(|n| rollout(ep, pilot, n).map(|metrics| (n, metrics)))
            .collect();
        let saved = ep;
        for budget in [
            DEFAULT_ORACLE_BUDGET,
            OracleBudget {
                impulse_factor: 0.0,
                time_factor: 1.10,
            },
            OracleBudget {
                time_factor: 0.0,
                impulse_factor: 1.10,
            },
            OracleBudget {
                impulse_factor: 1.0,
                time_factor: 1.0,
            },
        ] {
            let mut qualifying: Vec<_> = outcomes
                .iter()
                .filter(|(_, m)| {
                    m.total_impulse_n_s <= budget.impulse_factor * reference.impulse_n_s
                        && (m.elapsed_ticks as f64) <= budget.time_factor * (reference.ticks as f64)
                })
                .collect();
            qualifying.sort_by_key(|(n, m)| (m.turns_taken, std::cmp::Reverse(*n)));
            let expected = qualifying.first().map_or(proposed, |(n, _)| coast(*n));
            assert_eq!(
                oracle_coast(&ep, &pilot, proposed, &reference, &budget),
                expected,
                "turn {}, {budget:?}",
                ep.metrics().turns_taken
            );
            if let [(_, best), (_, next), ..] = qualifying.as_slice() {
                exercised_tie |= best.turns_taken == next.turns_taken;
            }
        }
        assert_eq!(ep, saved);
        if exercised_tie {
            break;
        }
    }
    assert!(
        exercised_tie,
        "near-terminal prefix must exercise the longer-coast tie rule"
    );
}

#[test]
fn oracle_leaves_firing_zero_and_post_terminal_commands_unchanged() {
    let (ended, trace) = classical_trace(Tier::Tier1, 0);
    let m = ended.metrics();
    let reference = ReferenceFlight {
        turns: m.turns_taken,
        ticks: m.elapsed_ticks,
        impulse_n_s: m.total_impulse_n_s,
    };
    let (start, pilot, _) = trace[0];
    let mut firing = coast(13);
    firing.on_ticks[4] = 9;
    for (ep, cmd) in [(start, coast(0)), (start, firing), (ended, coast(15))] {
        assert_eq!(
            oracle_coast(&ep, &pilot, cmd, &reference, &DEFAULT_ORACLE_BUDGET),
            cmd
        );
    }
}

#[test]
#[ignore = "searching for a public seed without a strict classical reference exceeds the debug budget"]
fn budget_oracle_without_strict_reference_is_classical() {
    // Locate the documented fallback by its precondition, never by a pinned or sampled outcome.
    // All seeds in this bounded search are independent of the certification run.
    let fixture =
        (7000..7100).find(|&seed| !strict(&classical_trace(Tier::Tier6, seed).0.metrics()));
    // reason: this test needs one non-strict fixture to exercise the fallback branch.
    let seed = fixture.expect("a non-strict classical Tier 6 flight in seeds 7000..7100");
    assert_eq!(reference_flight(Tier::Tier6, seed), None);
    compare_flight(
        Tier::Tier6,
        seed,
        Teacher::BudgetOracle(DEFAULT_ORACLE_BUDGET),
        Ladder16,
    );
}
