//! Action text tests: round trip, parser refusals in their documented order, token rules,
//! Ladder16 rendering, projection onto the Ladder16 sets, and the one-line descriptions.

use spacebench_dock::actuation::validate_command;
use spacebench_dock::{Command, CommandError};
use spacebench_text::{
    ActionEncoding, ActionParseError, ActionRenderError, COAST_LADDER16, ON_LADDER16,
    describe_action_parse_error, describe_command_error, parse_action, project_to_ladder16,
    render_action,
};

const TICKS: ActionEncoding = ActionEncoding::Ticks;
const LADDER16: ActionEncoding = ActionEncoding::Ladder16;

/// Builds a command from (jet, ticks) pulses and a coast.
fn command(pulses: &[(usize, u32)], coast_ticks: u32) -> Command {
    let mut on_ticks = [0u32; 16];
    for &(jet, ticks) in pulses {
        on_ticks[jet] = ticks;
    }
    Command {
        on_ticks,
        coast_ticks,
    }
}

fn render(cmd: &Command, encoding: ActionEncoding) -> Result<String, ActionRenderError> {
    let mut text = String::new();
    render_action(cmd, encoding, &mut text)?;
    Ok(text)
}

/// A 64-bit linear congruential generator with fixed constants, so every run sees the same
/// commands.
struct Lcg(u64);

impl Lcg {
    fn step(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        (self.step() >> 33) % n
    }

    fn raw_u32(&mut self) -> u32 {
        (self.step() >> 32) as u32
    }
}

/// A command with random pulses (about half the jets fire) and a random coast, spread over the
/// whole u32 range so that large and small values both occur.
fn random_command(rng: &mut Lcg) -> Command {
    let mut on_ticks = [0u32; 16];
    for slot in on_ticks.iter_mut() {
        let shift = rng.below(32) as u32;
        let value = rng.raw_u32() >> shift;
        if rng.below(2) == 0 {
            *slot = value;
        }
    }
    let coast_ticks = rng.raw_u32() >> (rng.below(32) as u32);
    Command {
        on_ticks,
        coast_ticks,
    }
}

/// Nearest candidate to `value` by the same log metric as the crate, found by brute force over
/// every candidate. Returns the nearest value and how many candidates attain the minimum.
fn brute_nearest(candidates: &[u32], value: u32) -> (u32, usize) {
    let target = libm::log(f64::from(value));
    let mut best_value = 0;
    let mut best_distance = f64::INFINITY;
    let mut attaining = 0;
    for &candidate in candidates {
        let distance = libm::fabs(libm::log(f64::from(candidate)) - target);
        if distance < best_distance {
            best_distance = distance;
            best_value = candidate;
            attaining = 1;
        } else if distance == best_distance {
            attaining += 1;
        }
    }
    (best_value, attaining)
}

/// A sink that refuses every write.
struct RefuseEveryWrite;

impl core::fmt::Write for RefuseEveryWrite {
    fn write_str(&mut self, _text: &str) -> core::fmt::Result {
        Err(core::fmt::Error)
    }
}

fn parse_error_line(err: &ActionParseError) -> String {
    let mut text = String::new();
    match describe_action_parse_error(err, &mut text) {
        Ok(()) => text,
        Err(_) => panic!("writing to a String cannot fail"),
    }
}

fn command_error_line(err: &CommandError) -> String {
    let mut text = String::new();
    match describe_command_error(err, &mut text) {
        Ok(()) => text,
        Err(_) => panic!("writing to a String cannot fail"),
    }
}

#[test]
fn render_writes_the_documented_form() {
    assert_eq!(render(&command(&[], 0), TICKS), Ok("coast 0".to_string()));
    assert_eq!(render(&command(&[], 42), TICKS), Ok("coast 42".to_string()));
    // Pulses are written in ascending jet order, whatever order they were built in.
    assert_eq!(
        render(&command(&[(5, 9), (0, 7)], 3), TICKS),
        Ok("fire 0:7 5:9 coast 3".to_string())
    );
    // Zero pulses are not written; the coast is always written.
    assert_eq!(
        render(&command(&[(2, 0), (9, 12)], 0), TICKS),
        Ok("fire 9:12 coast 0".to_string())
    );
    assert_eq!(
        render(&command(&[(15, u32::MAX)], u32::MAX), TICKS),
        Ok("fire 15:4294967295 coast 4294967295".to_string())
    );
}

#[test]
fn round_trip_hand_commands_ticks() {
    let commands = [
        command(&[], 0),
        command(&[], 1),
        command(&[(0, 1)], 0),
        command(&[(0, 7), (1, 8), (15, 9)], 3),
        command(&[(3, 480), (4, 1000)], 4000),
        command(&[(7, u32::MAX)], u32::MAX),
        command(&[(0, 0), (1, 0)], 5),
    ];
    for cmd in &commands {
        let text = render(cmd, TICKS).unwrap_or_else(|_| panic!("Ticks renders every command"));
        assert_eq!(parse_action(&text, TICKS), Ok(*cmd), "text {text:?}");
    }
}

#[test]
fn round_trip_random_commands_ticks() {
    let mut rng = Lcg(0x5eed_0001);
    for _ in 0..20_000 {
        let cmd = random_command(&mut rng);
        let text = render(&cmd, TICKS).unwrap_or_else(|_| panic!("Ticks renders every command"));
        assert_eq!(parse_action(&text, TICKS), Ok(cmd), "text {text:?}");
    }
}

#[test]
fn round_trip_ladder_values_under_ladder16() {
    for &pulse in ON_LADDER16.iter() {
        for &coast in COAST_LADDER16.iter() {
            let cmd = command(&[(15, pulse), (0, pulse)], coast);
            let text = render(&cmd, LADDER16).unwrap_or_else(|_| panic!("ladder values render"));
            assert_eq!(parse_action(&text, LADDER16), Ok(cmd), "text {text:?}");
        }
    }
}

#[test]
fn parser_accepts_documented_forms() {
    assert_eq!(parse_action("coast 0", TICKS), Ok(command(&[], 0)));
    // Min pulse and zero duration are not checked here: the simulator refuses them later.
    assert_eq!(
        parse_action("fire 0:1 coast 0", TICKS),
        Ok(command(&[(0, 1)], 0))
    );
    // Pulses may come in any order.
    assert_eq!(
        parse_action("fire 5:9 0:7 coast 3", TICKS),
        Ok(command(&[(0, 7), (5, 9)], 3))
    );
    // Runs of spaces and tabs are one separator; leading and trailing ASCII whitespace is ignored.
    assert_eq!(
        parse_action("  \t fire \t 0:7   5:9\t\tcoast\t3 \r\n", TICKS),
        Ok(command(&[(0, 7), (5, 9)], 3))
    );
    assert_eq!(parse_action("\x0Ccoast 5\x0C", TICKS), Ok(command(&[], 5)));
    assert_eq!(
        parse_action("coast 4294967295", TICKS),
        Ok(command(&[], u32::MAX))
    );
    assert_eq!(
        parse_action("fire 15:4294967295 coast 0", TICKS),
        Ok(command(&[(15, u32::MAX)], 0))
    );
}

#[test]
fn parser_refuses_each_error_with_its_variant() {
    let cases: &[(&str, ActionParseError)] = &[
        ("", ActionParseError::Empty),
        (" \t\n\r\x0C ", ActionParseError::Empty),
        ("go 5", ActionParseError::UnknownKeyword),
        ("Coast 5", ActionParseError::UnknownKeyword),
        ("coast", ActionParseError::BadTicks),
        ("coast x", ActionParseError::BadTicks),
        ("fire", ActionParseError::MissingPulse),
        ("fire coast 5", ActionParseError::MissingPulse),
        ("fire 0:7", ActionParseError::MissingCoast),
        ("fire 0:7 1:8", ActionParseError::MissingCoast),
        ("fire 0 coast 5", ActionParseError::BadPulse),
        ("fire 07 coast 5", ActionParseError::BadPulse),
        ("fire 0:7 16", ActionParseError::BadPulse),
        ("fire 0:7 foo coast 1", ActionParseError::BadPulse),
        ("fire 16:7 coast 1", ActionParseError::BadJet),
        ("fire x:7 coast 1", ActionParseError::BadJet),
        ("fire :7 coast 1", ActionParseError::BadJet),
        (
            "fire 0:7 0:9 coast 1",
            ActionParseError::DuplicateJet { jet: 0 },
        ),
        (
            "fire 0:7 0:0 coast 1",
            ActionParseError::DuplicateJet { jet: 0 },
        ),
        ("fire 0:0 coast 1", ActionParseError::ZeroPulse { jet: 0 }),
        ("fire 4:0 coast", ActionParseError::ZeroPulse { jet: 4 }),
        ("fire 0:7 coast 5 x", ActionParseError::TrailingText),
        ("coast 5 6", ActionParseError::TrailingText),
    ];
    for (text, expected) in cases {
        assert_eq!(parse_action(text, TICKS), Err(*expected), "text {text:?}");
    }
}

#[test]
fn parser_token_rules() {
    // Leading zeros, plus signs, a colon inside a tick count, and values beyond u32 are refused.
    assert_eq!(
        parse_action("coast 05", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("coast +7", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("coast -1", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("coast 4294967296", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("fire 00:7 coast 1", TICKS),
        Err(ActionParseError::BadJet)
    );
    assert_eq!(
        parse_action("fire 0:07 coast 1", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("fire 0:+7 coast 1", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("fire 0:4294967296 coast 1", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("fire 0:7:1 coast 1", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("fire 0: coast 1", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("fire 0:7 coast 4294967296", TICKS),
        Err(ActionParseError::BadTicks)
    );

    // A line break inside the text is part of a token, so the token fails by its own rules.
    assert_eq!(
        parse_action("coast 5\n6", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("coast\n5", TICKS),
        Err(ActionParseError::UnknownKeyword)
    );
    assert_eq!(
        parse_action("fire 0:7\ncoast 5", TICKS),
        Err(ActionParseError::BadTicks)
    );
    assert_eq!(
        parse_action("fire 0:7 coast\n5", TICKS),
        Err(ActionParseError::BadPulse)
    );
    // A form feed inside the text is also part of a token.
    assert_eq!(
        parse_action("coast\x0C5", TICKS),
        Err(ActionParseError::UnknownKeyword)
    );
    // Whitespace at either end is trimmed, including a line break.
    assert_eq!(parse_action("coast 5\n", TICKS), Ok(command(&[], 5)));
    assert_eq!(parse_action("\ncoast 5", TICKS), Ok(command(&[], 5)));
}

#[test]
fn parser_error_precedence_follows_reading_order() {
    // A pulse is checked as it is read, so its error comes before a bad coast that follows it.
    assert_eq!(
        parse_action("fire 0:0 coast", TICKS),
        Err(ActionParseError::ZeroPulse { jet: 0 })
    );
    // Duplicate is checked before the tick count of the same token.
    assert_eq!(
        parse_action("fire 0:7 0:0 coast 1", TICKS),
        Err(ActionParseError::DuplicateJet { jet: 0 })
    );
    // Trailing text after a valid coast is reported, not the ladder.
    assert_eq!(
        parse_action("coast 4 x", LADDER16),
        Err(ActionParseError::TrailingText)
    );
    assert_eq!(
        parse_action("fire 0:7 coast", LADDER16),
        Err(ActionParseError::BadTicks)
    );
}

#[test]
fn ladder16_parse_refusals_come_in_text_order() {
    assert_eq!(
        parse_action("coast 4", LADDER16),
        Err(ActionParseError::CoastOffLadder { ticks: 4 })
    );
    assert_eq!(parse_action("coast 0", LADDER16), Ok(command(&[], 0)));
    assert_eq!(parse_action("coast 4000", LADDER16), Ok(command(&[], 4000)));
    assert_eq!(
        parse_action("coast 4001", LADDER16),
        Err(ActionParseError::CoastOffLadder { ticks: 4001 })
    );
    assert_eq!(
        parse_action("fire 0:8 coast 3", LADDER16),
        Err(ActionParseError::PulseOffLadder { jet: 0, ticks: 8 })
    );
    // Text order, not jet order: jet 9 comes first in the text and is reported first.
    assert_eq!(
        parse_action("fire 9:8 2:10 coast 3", LADDER16),
        Err(ActionParseError::PulseOffLadder { jet: 9, ticks: 8 })
    );
    assert_eq!(
        parse_action("fire 5:8 2:10 coast 4", LADDER16),
        Err(ActionParseError::PulseOffLadder { jet: 5, ticks: 8 })
    );
    // Pulses are checked before the coast.
    assert_eq!(
        parse_action("fire 0:8 coast 4", LADDER16),
        Err(ActionParseError::PulseOffLadder { jet: 0, ticks: 8 })
    );
    assert_eq!(
        parse_action("fire 0:7 coast 4", LADDER16),
        Err(ActionParseError::CoastOffLadder { ticks: 4 })
    );
    assert_eq!(
        parse_action("fire 0:480 15:480 coast 4000", LADDER16),
        Ok(command(&[(0, 480), (15, 480)], 4000))
    );
    // Ticks accepts the same texts that Ladder16 refuses.
    assert_eq!(
        parse_action("fire 0:8 coast 4", TICKS),
        Ok(command(&[(0, 8)], 4))
    );
}

#[test]
fn ladder16_render_refuses_and_writes_nothing() {
    let mut sink = String::new();
    let off_pulse = command(&[(2, 10), (5, 8)], 3);
    assert_eq!(
        render_action(&off_pulse, LADDER16, &mut sink),
        Err(ActionRenderError::NotOnLadder {
            jet: Some(2),
            ticks: 10
        })
    );
    assert!(sink.is_empty(), "nothing written on refusal, got {sink:?}");

    let off_coast = command(&[(0, 7)], 4);
    assert_eq!(
        render_action(&off_coast, LADDER16, &mut sink),
        Err(ActionRenderError::NotOnLadder {
            jet: None,
            ticks: 4
        })
    );
    assert!(sink.is_empty(), "nothing written on refusal, got {sink:?}");

    // The pulse check comes before the coast check.
    let both = command(&[(0, 8)], 4);
    assert_eq!(
        render_action(&both, LADDER16, &mut sink),
        Err(ActionRenderError::NotOnLadder {
            jet: Some(0),
            ticks: 8
        })
    );
    assert!(sink.is_empty());

    // The same commands render under Ticks.
    assert_eq!(
        render(&off_pulse, TICKS),
        Ok("fire 2:10 5:8 coast 3".to_string())
    );
    // A legal ladder command renders.
    assert_eq!(
        render(&command(&[(15, 480)], 4000), LADDER16),
        Ok("fire 15:480 coast 4000".to_string())
    );
}

#[test]
fn render_reports_sink_failure_as_fmt() {
    let cmd = command(&[(0, 7)], 3);
    assert_eq!(
        render_action(&cmd, TICKS, &mut RefuseEveryWrite),
        Err(ActionRenderError::Fmt)
    );
    assert_eq!(
        render_action(&cmd, LADDER16, &mut RefuseEveryWrite),
        Err(ActionRenderError::Fmt)
    );
    assert!(describe_action_parse_error(&ActionParseError::Empty, &mut RefuseEveryWrite).is_err());
    assert!(
        describe_command_error(&CommandError::EpisodeAlreadyEnded, &mut RefuseEveryWrite).is_err()
    );
}

#[test]
fn projection_hand_values() {
    // Nearest by the log metric. For 8: |ln 9 - ln 8| = 0.1178 < |ln 8 - ln 7| = 0.1335, so 9.
    assert_eq!(
        project_to_ladder16(&command(&[(0, 8)], 0), 4000),
        command(&[(0, 9)], 0)
    );
    // For 10: |ln 10 - ln 9| = 0.1054 < |ln 12 - ln 10| = 0.1823, so 9.
    assert_eq!(
        project_to_ladder16(&command(&[(0, 10)], 0), 4000),
        command(&[(0, 9)], 0)
    );
    // For 11: |ln 12 - ln 11| = 0.0870 < |ln 11 - ln 9| = 0.2007, so 12.
    assert_eq!(
        project_to_ladder16(&command(&[(0, 11)], 0), 4000),
        command(&[(0, 12)], 0)
    );
    // Below the ladder: 5 maps to 7, and 1 maps to 7.
    assert_eq!(
        project_to_ladder16(&command(&[(3, 5)], 0), 4000),
        command(&[(3, 7)], 0)
    );
    assert_eq!(
        project_to_ladder16(&command(&[(4, 1)], 0), 4000),
        command(&[(4, 7)], 0)
    );
    // Above the ladder: 10000 maps to 480. The coast stays 0 because a jet fires.
    assert_eq!(
        project_to_ladder16(&command(&[(0, 10_000)], 0), 4000),
        command(&[(0, 480)], 0)
    );
    // A zero jet stays zero. A zero coast stays zero when a jet fires.
    assert_eq!(
        project_to_ladder16(&command(&[(1, 10)], 0), 4000),
        command(&[(1, 9)], 0)
    );

    // Coast with no jet: 1 maps to 3 (the only non-zero candidate near it), 4 maps to 5
    // (|ln 5 - ln 4| = 0.2231 < |ln 4 - ln 3| = 0.2877), 7 maps to 8 (0.1335 < 0.3365),
    // and 100 maps to 110 (|ln 110 - ln 100| = 0.0953 < |ln 100 - ln 66| = 0.4155).
    assert_eq!(project_to_ladder16(&command(&[], 1), 4000), command(&[], 3));
    assert_eq!(project_to_ladder16(&command(&[], 4), 4000), command(&[], 5));
    assert_eq!(project_to_ladder16(&command(&[], 7), 4000), command(&[], 8));
    assert_eq!(
        project_to_ladder16(&command(&[], 100), 4000),
        command(&[], 110)
    );

    // Step 4: no jet fires and the coast is zero, so the coast becomes 3, whatever the cap is.
    assert_eq!(
        project_to_ladder16(&Command::default(), 4000),
        command(&[], 3)
    );
    assert_eq!(project_to_ladder16(&Command::default(), 2), command(&[], 3));

    // Step 3: the cap is max_turn - max(on). With on 480 and cap 4000, the cap is 3520, so the
    // coast 4000 becomes the largest entry not above 3520, which is 2392.
    assert_eq!(
        project_to_ladder16(&command(&[(0, 480)], 4000), 4000),
        command(&[(0, 480)], 2392)
    );
    // With cap 2800 the cap for the coast is 2320. The coast 3000 maps first to 2392 (its
    // nearest entry, since |ln 2392 - ln 3000| = 0.2264 < |ln 4000 - ln 3000| = 0.2877), which is
    // above 2320, so it becomes 1431, the largest entry not above 2320.
    assert_eq!(
        project_to_ladder16(&command(&[(0, 480)], 3000), 2800),
        command(&[(0, 480)], 1431)
    );
    // An on pulse of 7 under a cap of 7 leaves no room for a coast, so the coast becomes 0.
    assert_eq!(
        project_to_ladder16(&command(&[(0, 7)], 5), 7),
        command(&[(0, 7)], 0)
    );
    // A pulse above the cap is not shrunk, and the coast becomes 0. The simulator refuses it.
    let over = project_to_ladder16(&command(&[(0, 480)], 0), 400);
    assert_eq!(over, command(&[(0, 480)], 0));
    assert_eq!(
        validate_command(&over, 7, 400),
        Err(CommandError::ExceedsTurnCap {
            total_ticks: 480,
            cap_ticks: 400
        })
    );

    // Mixed: on 8 -> 9, on 200 -> 206 (|ln 206 - ln 200| = 0.0296 is the nearest), coast 20 -> 23
    // (|ln 23 - ln 20| = 0.1398 < |ln 20 - ln 14| = 0.3567). The cap is 4000 - 206 = 3794.
    assert_eq!(
        project_to_ladder16(&command(&[(0, 8), (9, 200)], 20), 4000),
        command(&[(0, 9), (9, 206)], 23)
    );
}

#[test]
fn projection_matches_brute_force_nearest_for_every_integer() {
    // Every integer from 1 to 5000, once as a pulse and once as a coast. The brute force finds
    // every candidate's distance and counts how many reach the minimum. A count above 1 would be
    // a tie, and the test requires there to be none.
    for value in 1..=5000u32 {
        let (expected, attaining) = brute_nearest(&ON_LADDER16, value);
        assert_eq!(attaining, 1, "tie among pulse candidates for {value}");
        let projected = project_to_ladder16(&command(&[(4, value)], 0), 4000);
        assert_eq!(projected.on_ticks[4], expected, "pulse {value}");
    }
    for value in 1..=5000u32 {
        let (expected, attaining) = brute_nearest(&COAST_LADDER16[1..], value);
        assert_eq!(attaining, 1, "tie among coast candidates for {value}");
        let projected = project_to_ladder16(&command(&[], value), 4000);
        assert_eq!(projected.coast_ticks, expected, "coast {value}");
    }
}

#[test]
fn projection_is_idempotent_and_validates_in_a_sweep() {
    let mut rng = Lcg(0x5eed_0003);
    for case in 0..20_000u32 {
        let mut pulses = [(0usize, 0u32); 16];
        let mut count = 0;
        for jet in 0..16usize {
            if rng.below(2) == 0 {
                let value = rng.raw_u32() >> (rng.below(32) as u32);
                if value != 0 {
                    pulses[count] = (jet, value);
                    count += 1;
                }
            }
        }
        let coast = rng.raw_u32() >> (rng.below(32) as u32);
        let max_turn = 480 + rng.below(3521) as u32;
        let min_pulse = 1 + rng.below(7) as u32;
        let cmd = command(&pulses[..count], coast);

        let once = project_to_ladder16(&cmd, max_turn);
        let twice = project_to_ladder16(&once, max_turn);
        assert_eq!(twice, once, "idempotence, case {case}");

        for &ticks in once.on_ticks.iter() {
            assert!(
                ticks == 0 || ON_LADDER16.contains(&ticks),
                "pulse {ticks}, case {case}"
            );
        }
        assert!(
            COAST_LADDER16.contains(&once.coast_ticks),
            "coast {}, case {case}",
            once.coast_ticks
        );
        assert!(
            validate_command(&once, min_pulse, max_turn).is_ok(),
            "projected command refused: {once:?} max_turn {max_turn} min_pulse {min_pulse}"
        );
        let text =
            render(&once, LADDER16).unwrap_or_else(|_| panic!("projection is on the ladder"));
        assert_eq!(parse_action(&text, LADDER16), Ok(once), "text {text:?}");
    }
}

#[test]
fn describe_action_lines_are_one_line_and_name_the_values() {
    let cases: &[(ActionParseError, &str)] = &[
        (ActionParseError::Empty, ""),
        (ActionParseError::UnknownKeyword, ""),
        (ActionParseError::MissingPulse, ""),
        (ActionParseError::BadPulse, ""),
        (ActionParseError::BadJet, ""),
        (ActionParseError::DuplicateJet { jet: 3 }, "jet 3"),
        (ActionParseError::BadTicks, ""),
        (ActionParseError::ZeroPulse { jet: 11 }, "jet 11"),
        (ActionParseError::MissingCoast, ""),
        (ActionParseError::TrailingText, ""),
        (
            ActionParseError::PulseOffLadder { jet: 6, ticks: 8 },
            "jet 6",
        ),
        (
            ActionParseError::PulseOffLadder { jet: 6, ticks: 8 },
            "8 ticks",
        ),
        (ActionParseError::CoastOffLadder { ticks: 4 }, "4 ticks"),
    ];
    for (err, must_name) in cases {
        let line = parse_error_line(err);
        assert!(!line.is_empty(), "{err:?} has no text");
        assert!(
            !line.contains('\n') && !line.contains('\r'),
            "{err:?} is not one line: {line:?}"
        );
        assert!(line.is_ascii(), "{err:?} is not ASCII: {line:?}");
        assert!(
            line.contains(must_name),
            "{err:?} text {line:?} lacks {must_name:?}"
        );
    }
}

#[test]
fn describe_command_lines_are_one_line_and_name_the_turn() {
    let cases: &[(CommandError, &str)] = &[
        (CommandError::ZeroDuration, "zero"),
        (
            CommandError::PulseBelowMinimum { jet: 2, ticks: 3 },
            "jet 2 (3 ticks)",
        ),
        (CommandError::DurationOverflow, "32 bits"),
        (
            CommandError::ExceedsTurnCap {
                total_ticks: 4500,
                cap_ticks: 4000,
            },
            "4500 ticks",
        ),
        (CommandError::EpisodeAlreadyEnded, "ended"),
    ];
    for (err, must_name) in cases {
        let line = command_error_line(err);
        assert!(!line.is_empty(), "{err:?} has no text");
        assert!(
            !line.contains('\n') && !line.contains('\r'),
            "{err:?} is not one line: {line:?}"
        );
        assert!(line.is_ascii(), "{err:?} is not ASCII: {line:?}");
        assert!(
            line.contains(must_name),
            "{err:?} text {line:?} lacks {must_name:?}"
        );
    }
}
