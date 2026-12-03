//! Flight tests through the text. The six tiers at seed 0 are flown with each observation written
//! to display text and read back, and each command written to action text and read back, and the
//! episode must end at the pinned hashes. The brief and the display texts of the classical flights
//! give a printed FNV-1a fingerprint per tier. The 180-flight action round trip is ignored by
//! default.

use spacebench_core::{FNV_OFFSET, fnv1a64};
use spacebench_dock::actuation::validate_command;
use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::sensor::DisplayPrecision;
use spacebench_dock::{
    ClassicalPilot, Command, Episode, EpisodeHashes, Pilot, PilotDisplay, TerminalOutcome, Tier,
};
use spacebench_text::{
    ActionEncoding, parse_action, parse_display, render_action, render_brief, render_display,
};

/// The reference values for one tier at seed 0, from the ORDERS.md receipt e80ded7. Index 0 is
/// Tier1 and index 5 is Tier6.
struct Pinned {
    ticks: u64,
    turns: u32,
    config: u64,
    truth: u64,
    display: u64,
    command: u64,
    outcome: u64,
}

const PINNED: [Pinned; 6] = [
    Pinned {
        ticks: 85529,
        turns: 332,
        config: 0x7f3a9208632078b5,
        truth: 0xf8b75dc385d9d9e0,
        display: 0x99a1ad9c44fed90e,
        command: 0xc0c4d7890b4dc09a,
        outcome: 0x7998f479f37da269,
    },
    Pinned {
        ticks: 88764,
        turns: 347,
        config: 0x14543565e542a8df,
        truth: 0xbbd5555ee3aee67f,
        display: 0x283f4adc73773783,
        command: 0xbf0b55def95b7d12,
        outcome: 0xcac6759d411314e4,
    },
    Pinned {
        ticks: 89276,
        turns: 349,
        config: 0x85121f646b69a479,
        truth: 0xed1d715a8dbbb40b,
        display: 0xfe9ca6c15401ee03,
        command: 0x763a5a6f01b91a56,
        outcome: 0xd83e19c13ae3d0cb,
    },
    Pinned {
        ticks: 87930,
        turns: 360,
        config: 0x2e39aa2bafbcb172,
        truth: 0xccc1e44a26d068d8,
        display: 0x1b77036fb0013ca0,
        command: 0xfb16e91521c6c500,
        outcome: 0xbcd8f340537da331,
    },
    Pinned {
        ticks: 90876,
        turns: 358,
        config: 0xeb5479a1c641c89c,
        truth: 0x98be11f7ad49e4f8,
        display: 0xc52e09485a1e5207,
        command: 0x1b9560ac17d36613,
        outcome: 0x84db01d8ffed216f,
    },
    Pinned {
        ticks: 95373,
        turns: 415,
        config: 0xa0609fb41265648d,
        truth: 0xfef658d54898e6b3,
        display: 0x17abe8b625560741,
        command: 0x150595d26c2569e9,
        outcome: 0x0116e82ef7078dbd,
    },
];

/// Unwraps a result, failing the test with `what` and the error if it is an error.
fn expect_ok<T, E: core::fmt::Debug>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(err) => panic!("{what}: {err:?}"),
    }
}

/// The display text of `display` under `precision`.
fn display_text(display: &PilotDisplay, precision: &DisplayPrecision) -> String {
    let mut text = String::new();
    expect_ok(
        render_display(display, precision, &mut text),
        "render_display writes to a String",
    );
    text
}

/// The action text of `cmd` in the Ticks encoding.
fn action_text(cmd: &Command) -> String {
    let mut text = String::new();
    expect_ok(
        render_action(cmd, ActionEncoding::Ticks, &mut text),
        "render_action writes to a String",
    );
    text
}

/// Writes `display` as text and reads the text back. Checks that the display read back is the
/// same display and that it writes back to the same bytes. Returns the display read back.
fn through_display_text(display: &PilotDisplay, precision: &DisplayPrecision) -> PilotDisplay {
    let text = display_text(display, precision);
    let read = expect_ok(parse_display(&text, precision), "the display text parses");
    assert_eq!(
        read, *display,
        "the display read back from its text is the same"
    );
    assert_eq!(
        display_text(&read, precision),
        text,
        "the display text is canonical"
    );
    read
}

/// Writes `cmd` as action text and reads the text back. Checks that the command read back is the
/// same command. Returns the command read back.
fn through_action_text(cmd: &Command) -> Command {
    let text = action_text(cmd);
    let read = expect_ok(
        parse_action(&text, ActionEncoding::Ticks),
        "the action text parses",
    );
    assert_eq!(
        read, *cmd,
        "the command read back from {text:?} is the same"
    );
    read
}

/// Flies the classical pilot on `tier` from `seed` to the end of the episode. The pilot is shown
/// the display the episode gives. `on_display` is called with each display the pilot is shown and
/// with each display in each turn report, and `on_command` with each command in turn order.
/// Returns the finished episode and its turn count.
fn fly(
    tier: Tier,
    seed: u64,
    mut on_display: impl FnMut(&PilotDisplay),
    mut on_command: impl FnMut(&Command),
) -> (Episode, u32) {
    let mut episode = Episode::new(tier, seed);
    let mut pilot = ClassicalPilot::new(episode.brief());
    let mut turns = 0u32;
    while episode.outcome().is_none() {
        let observed = episode.observe();
        on_display(&observed);
        let command = pilot.decide(episode.brief(), &observed);
        on_command(&command);
        let report = expect_ok(
            episode.step_turn(command),
            "the classical command is accepted",
        );
        on_display(&report.display);
        turns += 1;
        assert!(turns < 10_000, "the flight did not end within 10000 turns");
    }
    (episode, turns)
}

/// Flies the classical pilot on `tier` at seed 0 with the text in the loop. Each observation goes
/// through `render_display` and `parse_display`, and the pilot decides on the display read back.
/// Each command goes through `render_action` and `parse_action` before the episode takes it.
/// Returns the finished episode and its turn count.
fn fly_from_text(tier: Tier) -> (Episode, u32) {
    let mut episode = Episode::new(tier, 0);
    let precision = episode.brief().display_precision;
    let mut pilot = ClassicalPilot::new(episode.brief());
    let mut turns = 0u32;
    while episode.outcome().is_none() {
        let observed = episode.observe();
        let seen = through_display_text(&observed, &precision);
        let command = pilot.decide(episode.brief(), &seen);
        let read = through_action_text(&command);
        expect_ok(
            episode.step_turn(read),
            "the command read back from its text is accepted",
        );
        turns += 1;
        assert!(turns < 10_000, "the flight did not end within 10000 turns");
    }
    (episode, turns)
}

#[test]
fn six_tiers_seed0_action_round_trip() {
    for tier in ALL_TIERS {
        let brief = *Episode::new(tier, 0).brief();
        let mut commands = 0usize;
        let (episode, turns) = fly(
            tier,
            0,
            |_| {},
            |cmd| {
                let read = through_action_text(cmd);
                expect_ok(
                    validate_command(&read, brief.min_pulse_ticks, brief.max_turn_ticks),
                    "the classical command validates",
                );
                commands += 1;
            },
        );
        assert_eq!(commands, turns as usize, "{tier:?}: one command per turn");
        assert_eq!(
            episode.outcome(),
            Some(TerminalOutcome::Docked),
            "{tier:?} docks"
        );
        println!("{tier:?} seed 0 action round trip: turns={turns} commands={commands}");
    }
}

#[test]
#[ignore = "180 flights (six tiers x seeds 0..=29); run with: cargo test --release --locked -p spacebench-text -- --ignored"]
fn all_tiers_and_seeds_action_round_trip() {
    let mut flights = 0usize;
    let mut docked = 0usize;
    let mut commands = 0usize;
    for tier in ALL_TIERS {
        let brief = *Episode::new(tier, 0).brief();
        for seed in 0..30u64 {
            let (episode, turns) = fly(
                tier,
                seed,
                |_| {},
                |cmd| {
                    let read = through_action_text(cmd);
                    expect_ok(
                        validate_command(&read, brief.min_pulse_ticks, brief.max_turn_ticks),
                        "the classical command validates",
                    );
                    commands += 1;
                },
            );
            flights += 1;
            if episode.outcome() == Some(TerminalOutcome::Docked) {
                docked += 1;
            }
            assert!(turns > 0, "{tier:?} seed {seed}: the flight has turns");
        }
    }
    assert_eq!(flights, 180, "six tiers times thirty seeds");
    assert_eq!(docked, 180, "every flight docks");
    println!("action round trip: flights={flights} docked={docked} commands={commands}");
}

#[test]
fn six_tiers_seed0_flight_from_text_ends_at_the_pinned_hashes() {
    for (index, tier) in ALL_TIERS.into_iter().enumerate() {
        assert_eq!(tier as u8, index as u8 + 1, "ALL_TIERS is in tier order");
        let pin = &PINNED[index];
        let (episode, turns) = fly_from_text(tier);
        let metrics = episode.metrics();
        let hashes: EpisodeHashes = episode.hashes();
        assert_eq!(
            episode.outcome(),
            Some(TerminalOutcome::Docked),
            "{tier:?} docks"
        );
        assert_eq!(turns, pin.turns, "{tier:?} turns");
        assert_eq!(metrics.turns_taken, pin.turns, "{tier:?} turns_taken");
        assert_eq!(metrics.elapsed_ticks, pin.ticks, "{tier:?} elapsed ticks");
        assert_eq!(hashes.config_hash, pin.config, "{tier:?} config_hash");
        assert_eq!(hashes.truth_hash, pin.truth, "{tier:?} truth_hash");
        assert_eq!(hashes.display_hash, pin.display, "{tier:?} display_hash");
        assert_eq!(hashes.command_hash, pin.command, "{tier:?} command_hash");
        assert_eq!(hashes.outcome_hash, pin.outcome, "{tier:?} outcome_hash");
        println!(
            "{tier:?} from text: ticks={} turns={turns} config={:016x} truth={:016x} display={:016x} command={:016x} outcome={:016x}",
            metrics.elapsed_ticks,
            hashes.config_hash,
            hashes.truth_hash,
            hashes.display_hash,
            hashes.command_hash,
            hashes.outcome_hash
        );
    }
}

#[test]
fn six_tiers_seed0_text_fingerprint() {
    let mut fingerprints: Vec<u64> = Vec::new();
    for (index, tier) in ALL_TIERS.into_iter().enumerate() {
        let brief = *Episode::new(tier, 0).brief();
        let precision = brief.display_precision;
        let mut brief_text = String::new();
        expect_ok(
            render_brief(&brief, ActionEncoding::Ticks, &mut brief_text),
            "render_brief writes to a String",
        );
        let mut hash = fnv1a64(FNV_OFFSET, brief_text.as_bytes());
        let mut displays = 0usize;
        let (episode, turns) = fly(
            tier,
            0,
            |display| {
                let text = display_text(display, &precision);
                hash = fnv1a64(hash, text.as_bytes());
                displays += 1;
            },
            |_| {},
        );
        let pin = &PINNED[index];
        assert_eq!(
            episode.outcome(),
            Some(TerminalOutcome::Docked),
            "{tier:?} docks"
        );
        assert_eq!(turns, pin.turns, "{tier:?} turns");
        assert_eq!(displays, 2 * turns as usize, "two displays per turn");
        println!(
            "{tier:?} text fingerprint: fnv1a64=0x{hash:016x} brief_bytes={} displays={displays} turns={turns}",
            brief_text.len()
        );
        fingerprints.push(hash);
    }
    for (i, first) in fingerprints.iter().enumerate() {
        for second in &fingerprints[i + 1..] {
            assert_ne!(first, second, "two tiers have the same text fingerprint");
        }
    }
}
