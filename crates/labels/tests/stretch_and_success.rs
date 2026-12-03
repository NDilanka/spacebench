//! Tests for `is_strict_success` and `stretch_pure_coast`.
//!
//! The success tests start from the metrics of one real classical flight that docks with all
//! holds, then change one field at a time, so each failure condition is tested on its own.

use spacebench_dock::{
    ClassicalPilot, Command, Episode, EpisodeMetrics, FailureReason, Pilot, TerminalOutcome, Tier,
};
use spacebench_labels::{is_strict_success, stretch_pure_coast};

/// Turn cap for the test flights. A classical flight docks in about 400 turns.
const TURN_CAP: u32 = 8000;

/// Metrics of the classical flight on `(tier, seed)` once it has ended.
fn classical_metrics(tier: Tier, seed: u64) -> EpisodeMetrics {
    let mut ep = Episode::new(tier, seed);
    let brief = *ep.brief();
    let mut pilot = ClassicalPilot::new(&brief);
    while ep.outcome().is_none() && ep.metrics().turns_taken < TURN_CAP {
        let cmd = pilot.decide(&brief, &ep.observe());
        // reason: the classical pilot emits only commands that pass validation under its brief.
        ep.step_turn(cmd)
            .expect("classical pilot emitted an invalid command");
        pilot.note_executed(cmd);
    }
    ep.metrics()
}

/// A pure coast of `coast_ticks` with every jet off.
fn coast(coast_ticks: u32) -> Command {
    Command {
        coast_ticks,
        ..Command::default()
    }
}

#[test]
fn strict_success_accepts_a_docked_flight_with_all_holds_and_no_violations() {
    let metrics = classical_metrics(Tier::Tier1, 0);
    // The other tests start from this flight, so it must be a success before anything is broken.
    assert_eq!(
        metrics.outcome,
        Some(TerminalOutcome::Docked),
        "{metrics:?}"
    );
    assert_eq!(metrics.holds_completed, [true, true, true], "{metrics:?}");
    assert_eq!(metrics.safety_violations, 0, "{metrics:?}");
    assert!(is_strict_success(&metrics));
}

#[test]
fn strict_success_rejects_a_flight_that_did_not_dock() {
    let docked = classical_metrics(Tier::Tier1, 0);
    let mut in_flight = docked;
    in_flight.outcome = None;
    assert!(
        !is_strict_success(&in_flight),
        "a flight still in progress is not a docking"
    );
    let reasons = [
        FailureReason::ContactOutOfLimits,
        FailureReason::HullCollision,
        FailureReason::CorridorBreach,
        FailureReason::FuelExhausted,
        FailureReason::Timeout,
    ];
    for reason in reasons {
        let mut failed = docked;
        failed.outcome = Some(TerminalOutcome::Failed(reason));
        assert!(
            !is_strict_success(&failed),
            "failure {reason:?} counted as a strict success"
        );
    }
}

#[test]
fn strict_success_rejects_each_missing_hold() {
    let docked = classical_metrics(Tier::Tier1, 0);
    for hold in 0..3 {
        let mut missed = docked;
        missed.holds_completed[hold] = false;
        assert!(
            !is_strict_success(&missed),
            "a flight that missed hold {hold} counted as a strict success"
        );
    }
}

#[test]
fn strict_success_rejects_any_safety_violation() {
    let docked = classical_metrics(Tier::Tier1, 0);
    for violations in [1u32, 7] {
        let mut violated = docked;
        violated.safety_violations = violations;
        assert!(
            !is_strict_success(&violated),
            "{violations} safety violations counted as a strict success"
        );
    }
}

#[test]
fn stretch_leaves_every_firing_command_unchanged() {
    let mut on_ticks = [0u32; 16];
    on_ticks[0] = 7;
    on_ticks[15] = 40;
    let firing = Command {
        on_ticks,
        coast_ticks: 100,
    };
    for multiplier in [1, 2, 4, u32::MAX] {
        for max_turn_ticks in [100, u32::MAX] {
            assert_eq!(
                stretch_pure_coast(firing, multiplier, max_turn_ticks),
                firing,
                "firing command changed with multiplier {multiplier}, max {max_turn_ticks}"
            );
        }
    }
    let firing_zero_coast = Command {
        on_ticks,
        coast_ticks: 0,
    };
    assert_eq!(
        stretch_pure_coast(firing_zero_coast, 4, 1000),
        firing_zero_coast
    );
}

#[test]
fn stretch_multiplies_a_pure_coast() {
    assert_eq!(stretch_pure_coast(coast(100), 1, 1000), coast(100));
    assert_eq!(stretch_pure_coast(coast(100), 3, 1000), coast(300));
    assert_eq!(stretch_pure_coast(coast(100), 4, 1000), coast(400));
}

#[test]
fn stretch_caps_the_product_at_max_turn_ticks() {
    // 300 * 4 = 1200 is above the cap of 1000.
    assert_eq!(stretch_pure_coast(coast(300), 4, 1000), coast(1000));
    // 250 * 4 = 1000 is exactly the cap.
    assert_eq!(stretch_pure_coast(coast(250), 4, 1000), coast(1000));
    // The contract is min(coast * multiplier, max), so a coast above the cap is capped even at
    // multiplier 1.
    assert_eq!(stretch_pure_coast(coast(2000), 1, 1000), coast(1000));
}

#[test]
fn stretch_takes_the_exact_product_before_the_cap() {
    // 3_000_000_000 * 4 = 12_000_000_000 is above u32::MAX, so the product must not wrap.
    assert_eq!(
        stretch_pure_coast(coast(3_000_000_000), 4, u32::MAX),
        coast(u32::MAX)
    );
    assert_eq!(
        stretch_pure_coast(coast(3_000_000_000), 4, 1000),
        coast(1000)
    );
    assert_eq!(
        stretch_pure_coast(coast(u32::MAX), u32::MAX, u32::MAX),
        coast(u32::MAX)
    );
    // 2^31 * 2 = 2^32 wraps to 0 in u32. The exact product is 2^32, which is above the cap.
    assert_eq!(
        stretch_pure_coast(coast(1 << 31), 2, u32::MAX),
        coast(u32::MAX)
    );
}

#[test]
fn stretch_keeps_a_zero_coast_at_zero() {
    assert_eq!(stretch_pure_coast(coast(0), 5, 100), coast(0));
    assert_eq!(
        stretch_pure_coast(Command::default(), 1000, u32::MAX),
        Command::default()
    );
}
