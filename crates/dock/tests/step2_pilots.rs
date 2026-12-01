use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::{ClassicalPilot, Episode, Pilot, RandomPilot, TerminalOutcome, Tier};

fn run_flight<P: Pilot>(
    tier: Tier,
    seed: u64,
    mut make_pilot: impl FnMut(&spacebench_dock::PublicBrief) -> P,
) -> Episode {
    let mut ep = Episode::new(tier, seed);
    let brief = *ep.brief();
    let mut pilot = make_pilot(&brief);
    while ep.outcome().is_none() {
        let obs = ep.observe();
        let cmd = pilot.decide(&brief, &obs);
        // reason: pilot must always emit commands passing validation under brief.
        let report = ep.step_turn(cmd).expect("pilot emitted invalid command");
        if report.outcome.is_some() {
            break;
        }
    }
    ep
}

#[test]
fn pilot_module_preserves_strict_observation_only_import_boundary() {
    let src = include_str!("../src/pilot/mod.rs");
    for forbidden in [
        "Episode",
        "EpisodeTruth",
        "Scenario",
        "FaultState",
        "FaultSchedule",
        "SensorState",
        "generate_scenario",
    ] {
        // Ignore doc comments (`//!` or `///`) that document what is NOT imported.
        for (line_no, line) in src.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                !trimmed.contains(forbidden),
                "pilot/mod.rs line {} references forbidden referee symbol `{forbidden}`: {trimmed}",
                line_no + 1
            );
        }
    }
}

#[test]
fn classical_pilot_docks_one_seed_per_tier_with_all_holds_and_zero_violations() {
    for tier in ALL_TIERS {
        let ep = run_flight(tier, 0, ClassicalPilot::new);
        let m = ep.metrics();
        assert_eq!(
            m.outcome,
            Some(TerminalOutcome::Docked),
            "{tier:?} seed 0 failed to dock: {m:?}"
        );
        assert_eq!(
            m.holds_completed,
            [true, true, true],
            "{tier:?} seed 0 missed holds: {:?}",
            m.holds_completed
        );
        assert_eq!(m.safety_violations, 0, "{tier:?} seed 0 had safety violations");
    }
}

#[test]
#[ignore = "full 180-flight release certification; run with `cargo test --release -- --ignored`"]
fn classical_pilot_certifies_all_180_public_flights() {
    for tier in ALL_TIERS {
        for seed in 0u64..30 {
            let ep = run_flight(tier, seed, ClassicalPilot::new);
            let m = ep.metrics();
            assert_eq!(
                m.outcome,
                Some(TerminalOutcome::Docked),
                "{tier:?} seed {seed} failed: {m:?}"
            );
            assert_eq!(
                m.holds_completed,
                [true, true, true],
                "{tier:?} seed {seed} missed holds: {:?}",
                m.holds_completed
            );
            assert_eq!(m.safety_violations, 0);
        }
    }
}

#[test]
fn random_pilot_is_deterministic_and_fails_negative_control() {
    let mut docked = 0_u32;
    for (ti, &tier) in ALL_TIERS.iter().enumerate() {
        let p_seed = 0x1234_0000 + (ti as u64);
        // Check bit-identical determinism over 40 turns.
        let mut ep_a = Episode::new(tier, 0);
        let mut ep_b = Episode::new(tier, 0);
        let brief = *ep_a.brief();
        let mut pa = RandomPilot::new(p_seed);
        let mut pb = RandomPilot::new(p_seed);
        for _ in 0..40 {
            if ep_a.outcome().is_some() {
                break;
            }
            let ca = pa.decide(&brief, &ep_a.observe());
            let cb = pb.decide(&brief, &ep_b.observe());
            assert_eq!(ca, cb);
            // reason: RandomPilot always emits valid commands.
            let _ = ep_a.step_turn(ca).expect("valid");
            // reason: RandomPilot always emits valid commands.
            let _ = ep_b.step_turn(cb).expect("valid");
        }
        assert_eq!(ep_a.hashes(), ep_b.hashes());
        // Finish ep_a to confirm RandomPilot fails to dock.
        while ep_a.outcome().is_none() {
            let ca = pa.decide(&brief, &ep_a.observe());
            // reason: RandomPilot always emits valid commands.
            let _ = ep_a.step_turn(ca).expect("valid");
        }
        if ep_a.outcome() == Some(TerminalOutcome::Docked) {
            docked += 1;
        }
    }
    assert_eq!(docked, 0, "random pilot unexpectedly docked {docked}/6 flights");
}
