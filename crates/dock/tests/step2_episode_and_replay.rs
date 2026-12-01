use spacebench_dock::actuation::validate_command;
use spacebench_dock::events::{FailureReason, InterruptReason, TerminalOutcome, Zone};
use spacebench_dock::fault::{
    FaultKind, FaultSchedule, FaultScheduleError, ScheduledFault, active_faults_at,
    validate_fault_schedule,
};
use spacebench_dock::frames::quat_rotate;
use spacebench_dock::orbit::target_pose;
use spacebench_dock::replay::replay_commands;
use spacebench_dock::scenario::{ALL_TIERS, ScenarioError, generate_scenario, validate_scenario};
use spacebench_dock::{
    ClassicalPilot, Command, CommandError, Episode, IdssRevFRule, Pilot, Tier,
};

fn vec_add(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn vec_sub(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[test]
fn command_validation_error_precedence_is_strictly_ordered() {
    let ep = Episode::new(Tier::Tier1, 0);
    let brief = *ep.brief();

    // 1. PulseBelowMinimum beats DurationOverflow and ExceedsTurnCap, returning lowest jet index.
    let mut both = Command {
        on_ticks: [0; 16],
        coast_ticks: u32::MAX,
    };
    both.on_ticks[5] = brief.min_pulse_ticks - 1;
    both.on_ticks[2] = 1;
    both.on_ticks[1] = brief.max_turn_ticks + 50;
    assert_eq!(
        validate_command(&both, brief.min_pulse_ticks, brief.max_turn_ticks),
        Err(CommandError::PulseBelowMinimum { jet: 2, ticks: 1 })
    );

    // 2. DurationOverflow beats ExceedsTurnCap.
    let mut ovf = Command {
        on_ticks: [0; 16],
        coast_ticks: u32::MAX,
    };
    ovf.on_ticks[0] = brief.min_pulse_ticks;
    assert_eq!(
        validate_command(&ovf, brief.min_pulse_ticks, brief.max_turn_ticks),
        Err(CommandError::DurationOverflow)
    );

    // 3. ZeroDuration when all pulses == 0 and coast == 0.
    assert_eq!(
        validate_command(&Command::default(), brief.min_pulse_ticks, brief.max_turn_ticks),
        Err(CommandError::ZeroDuration)
    );

    // 4. ExceedsTurnCap when all pulses >= min_pulse_ticks and total > max_turn_ticks.
    let mut over = Command {
        on_ticks: [0; 16],
        coast_ticks: brief.max_turn_ticks,
    };
    over.on_ticks[2] = brief.min_pulse_ticks;
    assert_eq!(
        validate_command(&over, brief.min_pulse_ticks, brief.max_turn_ticks),
        Err(CommandError::ExceedsTurnCap {
            total_ticks: brief.min_pulse_ticks + brief.max_turn_ticks,
            cap_ticks: brief.max_turn_ticks,
        })
    );

    // 5. EpisodeAlreadyEnded beats every CommandError on a finished episode.
    let mut sc = generate_scenario(Tier::Tier1, 0);
    sc.brief.initial_impulse_budget_n_s = 1.0;
    // reason: modified scenario remains structurally valid.
    let mut ep_done = Episode::with_rule(sc, spacebench_dock::IdssRevFRule).expect("valid");
    let mut fire = Command::default();
    fire.on_ticks[0] = sc.brief.min_pulse_ticks;
    // reason: valid command triggering FuelExhausted.
    let rep = ep_done.step_turn(fire).expect("accepted");
    assert_eq!(
        rep.outcome,
        Some(TerminalOutcome::Failed(FailureReason::FuelExhausted))
    );
    assert_eq!(
        ep_done.step_turn(Command::default()),
        Err(CommandError::EpisodeAlreadyEnded)
    );
}

#[test]
fn observe_purity_and_rejected_commands_never_mutate_hashes() {
    let mut ep_a = Episode::new(Tier::Tier3, 4);
    let mut ep_b = Episode::new(Tier::Tier3, 4);

    for _ in 0..25 {
        let _ = ep_b.observe();
    }
    assert_eq!(
        ep_b.step_turn(Command::default()),
        Err(CommandError::ZeroDuration)
    );
    let mut bad = Command::default();
    bad.on_ticks[3] = 2;
    assert!(matches!(
        ep_b.step_turn(bad),
        Err(CommandError::PulseBelowMinimum { .. })
    ));

    let mut cmd = Command {
        on_ticks: [0; 16],
        coast_ticks: 40,
    };
    cmd.on_ticks[0] = 10;
    cmd.on_ticks[4] = 10;

    // reason: valid command.
    let ra = ep_a.step_turn(cmd).expect("valid");
    // reason: valid command.
    let rb = ep_b.step_turn(cmd).expect("valid");
    assert_eq!(ra, rb);
    assert_eq!(ep_a.hashes(), ep_b.hashes());
    assert_eq!(ep_a.metrics(), ep_b.metrics());
}

#[test]
fn sensor_cadence_live_metadata_and_tier6_hill_basis_contract() {
    let mut ep3 = Episode::new(Tier::Tier3, 2);
    let d0 = ep3.observe();
    assert_eq!(d0.tick, 0);
    assert_eq!(d0.measurement_tick, 0);
    assert!(!d0.idealised);
    assert!(d0.hill_basis_in_body.is_none());

    let cmd = Command {
        on_ticks: [0; 16],
        coast_ticks: 13,
    };
    // reason: valid coast command.
    let rep = ep3.step_turn(cmd).expect("valid");
    assert_eq!(rep.display.tick, 13);
    assert_eq!(rep.display.measurement_tick, 0);
    assert_eq!(rep.display.last_turn_ticks, 13);
    assert_eq!(rep.display.last_interrupt, InterruptReason::Completed);
    assert_eq!(rep.display.range_m, d0.range_m);

    let cmd2 = Command {
        on_ticks: [0; 16],
        coast_ticks: 7,
    };
    // reason: valid coast command.
    let rep2 = ep3.step_turn(cmd2).expect("valid");
    assert_eq!(rep2.display.tick, 20);
    assert_eq!(rep2.display.measurement_tick, 20);

    for tier in ALL_TIERS {
        let ep = Episode::new(tier, 1);
        let d = ep.observe();
        if tier == Tier::Tier6 {
            // reason: Tier 6 has orbital_dynamics == true and must supply HillBasisBody.
            let hb = d
                .hill_basis_in_body
                .expect("Tier 6 must provide hill_basis_in_body");
            let nr = libm::sqrt(
                hb.e_r_body[0] * hb.e_r_body[0]
                    + hb.e_r_body[1] * hb.e_r_body[1]
                    + hb.e_r_body[2] * hb.e_r_body[2],
            );
            let nn = libm::sqrt(
                hb.e_n_body[0] * hb.e_n_body[0]
                    + hb.e_n_body[1] * hb.e_n_body[1]
                    + hb.e_n_body[2] * hb.e_n_body[2],
            );
            let dot = hb.e_r_body[0] * hb.e_n_body[0]
                + hb.e_r_body[1] * hb.e_n_body[1]
                + hb.e_r_body[2] * hb.e_n_body[2];
            assert!((nr - 1.0).abs() < 1e-3, "e_r not unit: {nr}");
            assert!((nn - 1.0).abs() < 1e-3, "e_n not unit: {nn}");
            assert!(dot.abs() < 1e-3, "e_r and e_n not orthogonal: {dot}");
        } else {
            assert!(d.hill_basis_in_body.is_none());
        }
    }
}

#[test]
fn all_six_tiers_thirty_seeds_validate_and_reject_invalid_schedules() {
    for tier in ALL_TIERS {
        for seed in 0u64..30 {
            let sc = generate_scenario(tier, seed);
            assert!(validate_scenario(&sc).is_ok());
            let ep = Episode::new(tier, seed);
            assert!(ep.observe().range_m > 250.0);
        }
    }

    let sc = generate_scenario(Tier::Tier5, 0);
    let bad_sched = FaultSchedule {
        count: 2,
        entries: [
            Some(ScheduledFault {
                trigger_tick: 500,
                kind: FaultKind::FailedOff { jet: 0 },
            }),
            Some(ScheduledFault {
                trigger_tick: 100,
                kind: FaultKind::FailedOff { jet: 2 },
            }),
            None,
            None,
        ],
    };
    assert_eq!(
        validate_fault_schedule(&bad_sched, &sc.vehicle.thrusters),
        Err(FaultScheduleError::UnsortedTicks { index: 1 })
    );

    let mut bad_sc = sc;
    bad_sc.initial_state.tick = 1;
    assert_eq!(
        validate_scenario(&bad_sc),
        Err(ScenarioError::InvalidInitialState)
    );

    let sc4 = generate_scenario(Tier::Tier4, 3);
    let f4 = active_faults_at(&sc4.faults, 0);
    assert_eq!(f4.stuck_on_mask.count_ones(), 1);
    assert_eq!(f4.failed_off_mask, 0);

    let sc5 = generate_scenario(Tier::Tier5, 3);
    assert_eq!(active_faults_at(&sc5.faults, 0).failed_off_mask, 0);
    let f5_late = active_faults_at(&sc5.faults, 100_000);
    assert!((2..=3).contains(&f5_late.failed_off_mask.count_ones()));
    assert_eq!(f5_late.stuck_on_mask, 0);
}

#[test]
fn deferred_actuator_alarm_waits_for_pulse_completion() {
    // Construct a deterministic Tier 4 scenario with jet 5 stuck-on at tick 0,
    // and pulse a different jet (jet 0) for 80 ticks followed by 40 coast ticks.
    // The 3-sample debounced alarm triggers at tick 60 (mid-pulse) and must defer
    // until pulse completion at tick 80, cutting off the 40-tick coast.
    let mut sc = generate_scenario(Tier::Tier4, 0);
    sc.faults = FaultSchedule {
        count: 1,
        entries: [
            Some(ScheduledFault {
                trigger_tick: 0,
                kind: FaultKind::StuckOn { jet: 5 },
            }),
            None,
            None,
            None,
        ],
    };
    // reason: single stuck-on jet 5 on placeholder layout is 6-DOF controllable.
    let mut ep = Episode::with_rule(sc, spacebench_dock::IdssRevFRule).expect("valid");
    let mut cmd = Command {
        on_ticks: [0; 16],
        coast_ticks: 40,
    };
    cmd.on_ticks[0] = 80;
    // reason: valid pulse+coast command.
    let rep = ep.step_turn(cmd).expect("valid");
    assert_eq!(rep.interrupt, InterruptReason::ActuatorAlarm);
    assert_eq!(
        rep.elapsed_turn_ticks, 80,
        "alarm triggered at tick 60 must defer until exact pulse completion (80 ticks)"
    );
}

#[test]
fn action_log_replay_reproduces_all_five_hashes_across_all_tiers() {
    for tier in ALL_TIERS {
        let seed = 0_u64;
        let mut ep = Episode::new(tier, seed);
        let brief = *ep.brief();
        let mut pilot = ClassicalPilot::new(&brief);
        let mut log = Vec::new();

        while ep.outcome().is_none() {
            let obs = ep.observe();
            let cmd = pilot.decide(&brief, &obs);
            log.push(cmd);
            // reason: pilot always emits valid commands.
            let _ = ep.step_turn(cmd).expect("valid");
        }
        assert_eq!(
            ep.outcome(),
            Some(TerminalOutcome::Docked),
            "live flight did not dock on {tier:?}"
        );
        let hashes_live = ep.hashes();

        let mut replay = Episode::new(tier, seed);
        // reason: full recorded action log must replay cleanly through replay_commands.
        let hashes_replay = replay_commands(&mut replay, &log).expect("replay valid");
        assert_eq!(
            hashes_replay, hashes_live,
            "terminal replay_commands hash mismatch on {tier:?}"
        );
        assert_eq!(replay.outcome(), Some(TerminalOutcome::Docked));
    }
}

#[test]
fn zero_fuel_coast_succeeds_while_unfunded_thrust_preempts_with_single_truth_hash_update() {
    let mut sc = generate_scenario(Tier::Tier1, 0);
    sc.brief.initial_impulse_budget_n_s = 0.0;
    // reason: zero impulse budget is explicitly valid for coasting.
    let mut ep_a = Episode::with_rule(sc, IdssRevFRule).expect("valid");
    // reason: identical zero-fuel scenario for second unfunded-thrust comparison.
    let mut ep_b = Episode::with_rule(sc, IdssRevFRule).expect("valid");

    let coast = Command {
        on_ticks: [0; 16],
        coast_ticks: 20,
    };
    // reason: coasting uses zero impulse and must succeed even at zero budget.
    let rep_coast = ep_a.step_turn(coast).expect("coast valid");
    // reason: identical coast on ep_b.
    let _ = ep_b.step_turn(coast).expect("coast valid");
    assert_eq!(rep_coast.outcome, None);
    assert_eq!(rep_coast.interrupt, InterruptReason::Completed);
    assert_eq!(rep_coast.elapsed_turn_ticks, 20);
    assert_eq!(ep_a.metrics().elapsed_ticks, 20);

    let hashes_before = ep_a.hashes();

    let mut thrust_a = Command::default();
    thrust_a.on_ticks[0] = sc.brief.min_pulse_ticks;
    // reason: syntactically valid thrust command must preempt immediately with FuelExhausted.
    let rep_a = ep_a.step_turn(thrust_a).expect("accepted");
    assert_eq!(
        rep_a.outcome,
        Some(TerminalOutcome::Failed(FailureReason::FuelExhausted))
    );
    assert_eq!(rep_a.elapsed_turn_ticks, 0);
    assert_eq!(
        ep_a.metrics().elapsed_ticks,
        20,
        "unfunded thrust must not advance dynamics tick"
    );
    assert_ne!(
        ep_a.hashes().truth_hash,
        hashes_before.truth_hash,
        "immediate FuelExhausted preemption must chain one terminal truth hash update"
    );

    // A different unfunded thruster mask preempts before dynamics advance, so the
    // terminal truth hash must match ep_a bit-for-bit while command_hash differs.
    let mut thrust_b = Command::default();
    thrust_b.on_ticks[2] = sc.brief.min_pulse_ticks;
    // reason: syntactically valid thrust command preempts before dynamics advance.
    let rep_b = ep_b.step_turn(thrust_b).expect("accepted");
    assert_eq!(
        rep_b.outcome,
        Some(TerminalOutcome::Failed(FailureReason::FuelExhausted))
    );
    assert_eq!(ep_b.hashes().truth_hash, ep_a.hashes().truth_hash);
    assert_ne!(ep_b.hashes().command_hash, ep_a.hashes().command_hash);
}

#[test]
fn competing_deferred_advisories_respect_priority_and_latest_zone_selection() {
    // Part A: ActuatorAlarm vs ZoneChanged competing inside the same 80-tick pulse.
    // Place Tier 4 chaser just outside the 200 m keep-out sphere closing at 2 m/s
    // with jet 5 stuck-on at tick 0 so ZoneChanged triggers around tick 20 and
    // ActuatorAlarm triggers at tick 60; at pulse completion (tick 80), higher-priority
    // ActuatorAlarm must win.
    let mut sc4 = generate_scenario(Tier::Tier4, 0);
    sc4.faults = FaultSchedule {
        count: 1,
        entries: [
            Some(ScheduledFault {
                trigger_tick: 0,
                kind: FaultKind::StuckOn { jet: 5 },
            }),
            None,
            None,
            None,
        ],
    };
    let tp0 = target_pose(&sc4.target_motion, 0, 0.0, sc4.brief.dt_s);
    let d_ring_d = [-191.2, 0.0, 0.0];
    let p_a = vec_add(
        &vec_add(
            &tp0.position_i,
            &quat_rotate(&tp0.attitude_d_to_i, &sc4.brief.geometry.target_ring_in_d_m),
        ),
        &quat_rotate(&tp0.attitude_d_to_i, &d_ring_d),
    );
    sc4.initial_state.attitude = tp0.attitude_d_to_i;
    sc4.initial_state.angular_velocity = [0.0; 3];
    sc4.initial_state.position = vec_sub(
        &p_a,
        &quat_rotate(
            &sc4.initial_state.attitude,
            &sc4.brief.geometry.chaser_ring_body_m,
        ),
    );
    sc4.initial_state.velocity = quat_rotate(&tp0.attitude_d_to_i, &[2.0, 0.0, 0.0]);
    // reason: modified Tier 4 scenario satisfies all scenario invariants.
    let mut ep4 = Episode::with_rule(sc4, IdssRevFRule).expect("valid");
    assert_eq!(ep4.observe().zone, Zone::OuterApproach);
    let mut cmd4 = Command {
        on_ticks: [0; 16],
        coast_ticks: 40,
    };
    cmd4.on_ticks[0] = 80;
    // reason: valid pulse+coast command.
    let rep4 = ep4.step_turn(cmd4).expect("valid");
    assert_eq!(rep4.display.zone, Zone::KeepOutCorridor);
    assert_eq!(rep4.interrupt, InterruptReason::ActuatorAlarm);
    assert_eq!(rep4.elapsed_turn_ticks, 80);

    // Part B: Multiple zone crossings during one deferred pulse must report the latest zone.
    // Start at range 30.2 m (KeepOutCorridor) moving at 20 m/s for a 250-tick (1.25 s) pulse
    // with 40 coast ticks: crosses 30 m (NearField) and 10 m (Terminal) before pulse end (~5.2 m).
    let mut sc1 = generate_scenario(Tier::Tier1, 0);
    let tp1 = target_pose(&sc1.target_motion, 0, 0.0, sc1.brief.dt_s);
    let p_a1 = vec_add(
        &vec_add(
            &tp1.position_i,
            &quat_rotate(&tp1.attitude_d_to_i, &sc1.brief.geometry.target_ring_in_d_m),
        ),
        &quat_rotate(&tp1.attitude_d_to_i, &[-30.2, 0.0, 0.0]),
    );
    sc1.initial_state.attitude = tp1.attitude_d_to_i;
    sc1.initial_state.angular_velocity = [0.0; 3];
    sc1.initial_state.position = vec_sub(
        &p_a1,
        &quat_rotate(
            &sc1.initial_state.attitude,
            &sc1.brief.geometry.chaser_ring_body_m,
        ),
    );
    sc1.initial_state.velocity = quat_rotate(&tp1.attitude_d_to_i, &[20.0, 0.0, 0.0]);
    // reason: modified Tier 1 scenario satisfies all scenario invariants.
    let mut ep1 = Episode::with_rule(sc1, IdssRevFRule).expect("valid");
    assert_eq!(ep1.observe().zone, Zone::KeepOutCorridor);
    let mut cmd1 = Command {
        on_ticks: [0; 16],
        coast_ticks: 40,
    };
    // Fire opposing x-pair (jets 0+4 and 1+5) or roll couple (jets 2+7) to keep pure translation.
    cmd1.on_ticks[0] = 250;
    cmd1.on_ticks[1] = 250;
    // reason: valid pulse+coast command.
    let rep1 = ep1.step_turn(cmd1).expect("valid");
    assert_eq!(rep1.elapsed_turn_ticks, 250);
    assert_eq!(rep1.display.zone, Zone::Terminal);
    assert_eq!(rep1.interrupt, InterruptReason::ZoneChanged(Zone::Terminal));
}

#[test]
fn dock_hashes_canonicalize_quaternion_sign_and_negative_zero() {
    let mut sc_pos = generate_scenario(Tier::Tier1, 2);
    sc_pos.initial_state.velocity = [0.0, 0.0, 0.0];
    sc_pos.initial_state.angular_velocity = [0.0, 0.0, 0.0];

    let mut sc_neg = sc_pos;
    for q in &mut sc_neg.initial_state.attitude {
        *q = -*q;
    }
    sc_neg.initial_state.velocity = [-0.0, -0.0, -0.0];
    sc_neg.initial_state.angular_velocity = [-0.0, -0.0, -0.0];
    sc_neg.target_motion.mean_motion_rad_s = -0.0;
    sc_neg.target_motion.tumble_rate_rad_s = -0.0;
    sc_neg.brief.orbit_mean_motion_rad_s = -0.0;

    // reason: both scenarios are valid and physically identical.
    let mut ep_pos = Episode::with_rule(sc_pos, IdssRevFRule).expect("valid");
    // reason: negated quaternion and -0.0 fields represent the same physical state.
    let mut ep_neg = Episode::with_rule(sc_neg, IdssRevFRule).expect("valid");
    assert_eq!(ep_pos.hashes(), ep_neg.hashes());

    let mut cmd = Command {
        on_ticks: [0; 16],
        coast_ticks: 40,
    };
    cmd.on_ticks[0] = 15;
    cmd.on_ticks[6] = 10;
    // reason: valid multi-axis command.
    let _ = ep_pos.step_turn(cmd).expect("valid");
    // reason: valid multi-axis command.
    let _ = ep_neg.step_turn(cmd).expect("valid");
    assert_eq!(ep_pos.hashes(), ep_neg.hashes());
}
