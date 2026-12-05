use spacebench_dock::{ClassicalPilot, Command, Episode, Pilot, Tier};

#[test]
fn truth_is_a_pure_read_of_the_last_accepted_turn() {
    let mut ep = Episode::new(Tier::Tier5, 7000);
    let reset = ep;
    assert_eq!(ep.truth().state.tick, 0);
    assert_eq!(ep.truth().turns_taken, 0);
    assert_eq!(ep, reset);

    let cmd = Command {
        coast_ticks: 31,
        ..Command::default()
    };
    let Ok(report) = ep.step_turn(cmd) else {
        panic!("31 ticks is a legal generated-scenario coast");
    };
    let after = ep;
    let truth = ep.truth();
    assert_eq!(truth.state.tick, u64::from(report.elapsed_turn_ticks));
    assert_eq!(truth.turns_taken, 1);
    assert_eq!(truth.last_turn_ticks, report.elapsed_turn_ticks);
    assert_eq!(truth.last_interrupt, report.interrupt);
    assert_eq!(truth.outcome, report.outcome);
    assert!(ep.step_turn(Command::default()).is_err());
    assert_eq!(ep.truth(), after.truth());
    assert_eq!(ep.hashes(), after.hashes());
    assert_eq!(ep, after);
}

#[test]
fn scenario_is_the_complete_immutable_configuration() {
    let mut ep = Episode::new(Tier::Tier5, 7001);
    let before = ep;
    let scenario = *ep.scenario();
    assert_eq!(scenario.seed, 7001);
    assert_eq!(scenario.tier, Tier::Tier5);
    assert_eq!(&scenario.brief, ep.brief());
    assert_eq!(ep.truth().state, scenario.initial_state);
    assert_eq!(ep, before);
    assert!(
        ep.step_turn(Command {
            coast_ticks: 31,
            ..Command::default()
        })
        .is_ok()
    );
    let after = ep;
    assert_eq!(*ep.scenario(), scenario);
    assert_eq!(ep.hashes().config_hash, before.hashes().config_hash);
    assert_eq!(ep, after);
}

#[test]
fn note_executed_replaces_the_previous_command_without_redeciding() {
    let mut ep = Episode::new(Tier::Tier2, 0);
    let mut pilot = ClassicalPilot::new(ep.brief());
    let proposed = pilot.decide(ep.brief(), &ep.observe());
    let a = Command {
        coast_ticks: 20,
        ..Command::default()
    };
    let b = Command {
        coast_ticks: 40,
        ..Command::default()
    };
    assert!(ep.step_turn(b).is_ok());

    let mut noted = pilot;
    let mut unnoted = pilot;
    noted.note_executed(proposed);
    assert_eq!(
        noted.decide(ep.brief(), &ep.observe()),
        unnoted.decide(ep.brief(), &ep.observe())
    );

    let mut twice = pilot;
    let mut once = pilot;
    twice.note_executed(a);
    twice.note_executed(b);
    once.note_executed(b);
    assert_eq!(
        twice.decide(ep.brief(), &ep.observe()),
        once.decide(ep.brief(), &ep.observe())
    );
}
