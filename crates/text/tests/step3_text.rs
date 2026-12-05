use spacebench_dock::{
    ClassicalPilot, Command, CommandError, Episode, FailureReason, HillBasisBody, InterruptReason,
    Pilot, PilotDisplay, TerminalOutcome, Tier, Zone,
    scenario::ALL_TIERS,
    sensor::{DisplayPrecision, quantize},
};
use spacebench_text::{
    ActionEncoding::{Ladder16, Ticks},
    ActionParseError::{self, *},
    ActionRenderError, DisplayParseError, DisplayRenderError, FieldCause, PrecisionError,
    describe_action_parse_error, describe_command_error, parse_action, parse_display,
    project_to_ladder16, render_action, render_brief, render_display,
};

fn command(pulses: &[(usize, u32)], coast_ticks: u32) -> Command {
    let mut cmd = Command {
        coast_ticks,
        ..Command::default()
    };
    for &(jet, ticks) in pulses {
        cmd.on_ticks[jet] = ticks;
    }
    cmd
}

const ACTION_ERRORS: [(&str, ActionParseError); 12] = [
    (" \t\r\n\x0c", Empty),
    ("Coast 3", UnknownKeyword),
    ("fire coast 3", MissingPulse),
    ("fire 0", BadPulse),
    ("fire :7 coast 3", BadJet),
    ("fire 0:7 0:00 coast 3", DuplicateJet { jet: 0 }),
    ("fire 0:7:1 coast 3", BadTicks),
    ("fire 0:0 coast 3", ZeroPulse { jet: 0 }),
    ("fire 0:7", MissingCoast),
    ("coast 3 trailing", TrailingText),
    (
        "fire 15:8 0:10 coast 1",
        PulseOffLadder { jet: 15, ticks: 8 },
    ),
    ("fire 15:7 0:9 coast 1", CoastOffLadder { ticks: 1 }),
];

#[test]
fn action_reading_procedure_and_first_error() {
    for (input, error) in ACTION_ERRORS.into_iter().chain([
        ("fire", MissingPulse),
        ("fire 0:7 coasts 3", BadPulse),
        ("fire 0:7 coast", BadTicks),
        ("fire 0:7 coast \n3", BadTicks),
        ("fire 16:7 coast 3", BadJet),
        ("fire 4294967296:7 coast 3", BadJet),
        ("fire 01:7 coast 3", BadJet),
        ("fire 0:07 coast 3", BadTicks),
        ("coast 4294967296 x", BadTicks),
        ("coast 03", BadTicks),
        ("coast +3", BadTicks),
        ("coast -0", BadTicks),
        ("coast ٣", BadTicks),
        ("fire 0:8 1:0 coast 10", ZeroPulse { jet: 1 }),
        ("fire 0:8 coast 1 xx", TrailingText),
    ]) {
        assert_eq!(parse_action(input, Ladder16), Err(error), "{input:?}");
    }
    assert_eq!(
        parse_action("\r\n\x0cfire\t15:1  \t0:4294967295 coast\t33\n", Ticks),
        Ok(command(&[(0, u32::MAX), (15, 1)], 33))
    );
    assert_eq!(parse_action("coast 0", Ticks), Ok(Command::default()));
}

#[test]
fn action_render_order_ticks_roundtrip_and_ladder_preflight() {
    let cmd = command(&[(15, 480), (3, u32::MAX), (0, 8)], 1);
    let mut text = String::new();
    assert_eq!(
        render_action(&cmd, Ladder16, &mut text),
        Err(ActionRenderError::NotOnLadder {
            jet: Some(0),
            ticks: 8
        })
    );
    assert_eq!(text, "");
    assert_eq!(render_action(&cmd, Ticks, &mut text), Ok(()));
    assert_eq!(text, "fire 0:8 3:4294967295 15:480 coast 1");
    assert_eq!(parse_action(&text, Ticks), Ok(cmd));
    assert_eq!(
        render_action(&command(&[(0, 7)], 1), Ladder16, &mut text),
        Err(ActionRenderError::NotOnLadder {
            jet: None,
            ticks: 1
        })
    );
    assert_eq!(text, "fire 0:8 3:4294967295 15:480 coast 1");
    text.clear();
    assert_eq!(
        render_action(&Command::default(), Ladder16, &mut text),
        Ok(())
    );
    assert_eq!(text, "coast 0");
}

#[test]
fn ladder_projection_rounds_then_caps_then_replaces_zero_duration() {
    // 10 is below sqrt(9*12), 11 above. 58 is below the linear
    // midpoint of 50 and 67, but above the log midpoint (58^2 > 50*67).
    let pulses = [(0, 10), (1, 11), (15, 58)];
    let projected = [(0, 9), (1, 12), (15, 67)];
    assert_eq!(
        project_to_ladder16(&command(&pulses, 90), 500),
        command(&projected, 110)
    );
    assert_eq!(
        project_to_ladder16(&command(&pulses, 90), 140),
        command(&projected, 66)
    );
    assert_eq!(
        project_to_ladder16(&command(&pulses, 90), 60),
        command(&projected, 0)
    );
    assert_eq!(
        project_to_ladder16(&command(&pulses, 0), 500),
        command(&projected, 0)
    );
    assert_eq!(project_to_ladder16(&command(&[], 1), 500), command(&[], 3));
    assert_eq!(project_to_ladder16(&Command::default(), 0), command(&[], 3));
    assert_eq!(project_to_ladder16(&command(&[], 100), 1), command(&[], 3));
}

#[test]
fn descriptions_are_nonempty_ascii_lines_for_each_variant() {
    for (_, err) in ACTION_ERRORS {
        let mut out = String::new();
        assert_eq!(describe_action_parse_error(&err, &mut out), Ok(()));
        assert!(out.is_ascii() && !out.is_empty() && !out.contains(['\r', '\n']));
    }
    for err in [
        CommandError::ZeroDuration,
        CommandError::PulseBelowMinimum { jet: 1, ticks: 1 },
        CommandError::DurationOverflow,
        CommandError::ExceedsTurnCap {
            total_ticks: 10,
            cap_ticks: 9,
        },
        CommandError::EpisodeAlreadyEnded,
    ] {
        let mut out = String::new();
        assert_eq!(describe_command_error(&err, &mut out), Ok(()));
        assert!(out.is_ascii() && !out.is_empty() && !out.contains(['\r', '\n']));
    }
}

fn precision(q: f64) -> DisplayPrecision {
    DisplayPrecision {
        pos_m_quantum: q,
        vel_m_s_quantum: q,
        angle_deg_quantum: q,
        rate_deg_s_quantum: q,
        unit_vec_quantum: q,
        impulse_n_s_quantum: q,
    }
}

fn edge_display(hi: f64, zero: f64) -> PilotDisplay {
    PilotDisplay {
        tick: u64::MAX,
        measurement_tick: 0,
        idealised: true,
        valid: false,
        range_m: hi,
        lateral_offset_d_m: [-hi, zero],
        closing_speed_m_s: -hi,
        lateral_velocity_d_m_s: [zero, hi],
        roll_deg: hi,
        pitch_deg: -hi,
        yaw_deg: zero,
        rel_rate_body_deg_s: [zero, hi, -hi],
        body_gyro_deg_s: [hi, zero, -hi],
        hill_basis_in_body: Some(HillBasisBody {
            e_r_body: [-hi, zero, hi],
            e_n_body: [hi, -hi, zero],
        }),
        remaining_impulse_n_s: hi,
        holds_completed: [false, true, false],
        zone: Zone::OuterApproach,
        measured_corridor_margin_m: -hi,
        last_turn_ticks: u32::MAX,
        last_interrupt: InterruptReason::Completed,
        actuator_alarm: true,
    }
}

fn floats(d: &PilotDisplay) -> Vec<u64> {
    let mut values = vec![
        d.range_m,
        d.closing_speed_m_s,
        d.roll_deg,
        d.pitch_deg,
        d.yaw_deg,
        d.remaining_impulse_n_s,
        d.measured_corridor_margin_m,
    ];
    values.extend(d.lateral_offset_d_m);
    values.extend(d.lateral_velocity_d_m_s);
    values.extend(d.rel_rate_body_deg_s);
    values.extend(d.body_gyro_deg_s);
    if let Some(hill) = d.hill_basis_in_body {
        values.extend(hill.e_r_body);
        values.extend(hill.e_n_body);
    }
    values.into_iter().map(f64::to_bits).collect()
}

fn display_text(d: &PilotDisplay, p: &DisplayPrecision) -> String {
    let mut out = String::new();
    assert_eq!(render_display(d, p, &mut out), Ok(()));
    assert!(out.is_ascii() && out.ends_with('\n'));
    assert_eq!(out.lines().count(), 15);
    out
}

fn roundtrip(d: &PilotDisplay, p: &DisplayPrecision) {
    let text = display_text(d, p);
    let parsed = parse_display(&text, p);
    assert_eq!(parsed, Ok(*d), "{text}");
    assert_eq!(parsed.as_ref().map(floats), Ok(floats(d)));
    if let Ok(parsed) = parsed {
        assert_eq!(display_text(&parsed, p), text);
    }
}

#[test]
fn display_lossless_at_limit_and_zero_for_every_quantum() {
    // reason: the chosen boundary (2^50) fits exactly in f64 by construction.
    let limit = (1_u64 << 50) as f64;
    for (k, q) in [1.0, 1e-1, 1e-2, 1e-3, 1e-4, 1e-5, 1e-6, 1e-7, 1e-8, 1e-9]
        .into_iter()
        .enumerate()
    {
        let p = precision(q);
        let hi = quantize(limit * q, q);
        assert_eq!(hi.to_bits(), (limit * q).to_bits());
        let expected = edge_display(hi, 0.0);
        roundtrip(&expected, &p);
        let mut unquantized = edge_display(hi, -0.0);
        let text = display_text(&unquantized, &p);
        let digits = "1125899906842624";
        let (whole, fraction) = digits.split_at(digits.len() - k);
        let expected_range = if k == 0 {
            format!("range_m +{whole}")
        } else {
            format!("range_m +{whole}.{fraction}")
        };
        assert_eq!(text.lines().nth(1), Some(expected_range.as_str()));
        assert_eq!(
            parse_display(&text, &p).as_ref().map(floats),
            Ok(floats(&expected))
        );
        unquantized.hill_basis_in_body = None;
        assert_eq!(
            display_text(&unquantized, &p).lines().nth(8),
            Some("hill none")
        );
        let mut out = String::new();
        unquantized.range_m = (limit + 1.0) * q;
        assert_eq!(
            render_display(&unquantized, &p, &mut out),
            Err(DisplayRenderError::Unrepresentable { field: "range_m" })
        );
        assert!(out.is_empty());
    }
}

#[test]
fn display_lossless_along_real_flights() {
    for tier in ALL_TIERS {
        let mut ep = Episode::new(tier, 0);
        let mut pilot = ClassicalPilot::new(ep.brief());
        // Every flight exercises reset and thirty consecutive measured/interrupt displays.
        for _ in 0..30 {
            let d = ep.observe();
            roundtrip(&d, &ep.brief().display_precision);
            assert!(
                ep.step_turn(pilot.decide(ep.brief(), &d)).is_ok(),
                "{tier:?}"
            );
        }
    }
}

#[test]
fn display_lists_each_zone_and_interrupt_in_contract_spelling() {
    use InterruptReason::*;
    let zones = [
        (Zone::OuterApproach, "outer_approach"),
        (Zone::KeepOutCorridor, "keep_out_corridor"),
        (Zone::NearField, "near_field"),
        (Zone::Terminal, "terminal"),
    ];
    let p = precision(1.0);
    let mut d = edge_display(1.0, 0.0);
    for (zone, name) in zones {
        d.zone = zone;
        d.last_interrupt = ZoneChanged(zone);
        let text = display_text(&d, &p);
        assert_eq!(text.lines().nth(11), Some(format!("zone {name}").as_str()));
        assert!(text.contains(&format!(" ended zone_changed_{name}\n")));
        roundtrip(&d, &p);
    }
    for (interrupt, name) in [
        (Completed, "completed"),
        (HoldAcquired(0), "hold_acquired_250m"),
        (HoldAcquired(1), "hold_acquired_30m"),
        (HoldAcquired(2), "hold_acquired_10m"),
        (ActuatorAlarm, "actuator_alarm"),
        (LowImpulse, "low_impulse"),
        (Terminal(TerminalOutcome::Docked), "docked"),
        (
            Terminal(TerminalOutcome::Failed(FailureReason::ContactOutOfLimits)),
            "failed_contact_out_of_limits",
        ),
        (
            Terminal(TerminalOutcome::Failed(FailureReason::HullCollision)),
            "failed_hull_collision",
        ),
        (
            Terminal(TerminalOutcome::Failed(FailureReason::CorridorBreach)),
            "failed_corridor_breach",
        ),
        (
            Terminal(TerminalOutcome::Failed(FailureReason::FuelExhausted)),
            "failed_fuel_exhausted",
        ),
        (
            Terminal(TerminalOutcome::Failed(FailureReason::Timeout)),
            "failed_timeout",
        ),
    ] {
        d.last_interrupt = interrupt;
        assert!(display_text(&d, &p).contains(&format!(" ended {name}\n")));
        roundtrip(&d, &p);
    }
}

#[test]
fn display_parser_reports_missing_bad_and_extra_at_each_line() {
    let p = precision(1.0);
    let text = display_text(&edge_display(1.0, 0.0), &p);
    let mut start = 0;
    for (line, source) in (1u8..).zip(text.split_inclusive('\n')) {
        let end = start + source.len();
        assert_eq!(
            parse_display(&text[..end - 1], &p),
            Err(DisplayParseError::MissingLine { line })
        );
        let mut mutated = text.clone();
        mutated.replace_range(start..start + 1, "!");
        assert!(matches!(parse_display(&mutated, &p),
            Err(DisplayParseError::BadField { line: n, cause: FieldCause::Label, .. }) if n == line));
        let mut extra = text.clone();
        extra.insert_str(end - 1, " extra");
        assert_eq!(
            parse_display(&extra, &p),
            Err(DisplayParseError::TrailingText { line })
        );
        start = end;
    }
    assert_eq!(
        parse_display(&(text + "\n"), &p),
        Err(DisplayParseError::TrailingText { line: 16 })
    );
}

#[test]
fn display_parser_canonical_single_token_errors() {
    let p = precision(1.0);
    let text = display_text(&edge_display(1.0, 0.0), &p);
    for (from, to, line, field, cause) in [
        (
            "tick 18446744073709551615",
            "tick 00",
            1,
            "tick",
            FieldCause::Unsigned,
        ),
        (
            "tick 18446744073709551615",
            "tick 18446744073709551616",
            1,
            "tick",
            FieldCause::Overflow,
        ),
        ("range_m +1", "range_m 1", 2, "range_m", FieldCause::Fixed),
        ("range_m +1", "range_m +01", 2, "range_m", FieldCause::Fixed),
        (
            "range_m +1",
            "range_m -0",
            2,
            "range_m",
            FieldCause::NegativeZero,
        ),
        (
            "range_m +1",
            "range_m +1125899906842625",
            2,
            "range_m",
            FieldCause::Overflow,
        ),
        (
            "zone outer_approach",
            "zone outside",
            12,
            "zone",
            FieldCause::Enum,
        ),
        (
            "last_turn ticks 4294967295",
            "last_turn ticks 4294967296",
            14,
            "ticks",
            FieldCause::Overflow,
        ),
    ] {
        assert_eq!(
            parse_display(&text.replacen(from, to, 1), &p),
            Err(DisplayParseError::BadField { line, field, cause })
        );
    }
    // With one bad token per line, the first failing line must win.
    let two = text
        .replace("range_m +1", "range_m -0")
        .replace("alarm on", "alarm maybe");
    assert!(matches!(
        parse_display(&two, &p),
        Err(DisplayParseError::BadField { line: 2, .. })
    ));
}

#[test]
fn display_render_checks_everything_before_writing() {
    let mut d = edge_display(1.0, 0.0);
    let mut out = String::from("sentinel");
    let p = precision(1.0);
    let bad = DisplayPrecision {
        impulse_n_s_quantum: 0.2,
        ..p
    };
    let error = PrecisionError::NotDecimalQuantum {
        field: "impulse_n_s_quantum",
    };
    assert_eq!(
        render_display(&d, &bad, &mut out),
        Err(DisplayRenderError::Precision(error))
    );
    assert_eq!(
        parse_display(&display_text(&d, &p), &bad),
        Err(DisplayParseError::Precision(error))
    );
    d.last_interrupt = InterruptReason::HoldAcquired(3);
    assert_eq!(
        render_display(&d, &p, &mut out),
        Err(DisplayRenderError::Unrepresentable { field: "ended" })
    );
    d.last_interrupt = InterruptReason::Completed;
    d.range_m = f64::INFINITY;
    assert_eq!(
        render_display(&d, &p, &mut out),
        Err(DisplayRenderError::Unrepresentable { field: "range_m" })
    );
    assert_eq!(out, "sentinel");
}

#[test]
fn brief_lists_public_fields_and_does_not_depend_on_seed() {
    let ep = Episode::new(Tier::Tier5, u64::MAX);
    let other = Episode::new(Tier::Tier5, 7000);
    for encoding in [Ticks, Ladder16] {
        let mut a = String::new();
        let mut b = String::new();
        assert_eq!(render_brief(ep.brief(), encoding, &mut a), Ok(()));
        assert_eq!(render_brief(other.brief(), encoding, &mut b), Ok(()));
        assert_eq!(a, b);
        assert!(a.starts_with("version 1\n") && a.ends_with('\n') && a.is_ascii());
        assert!(!a.contains("seed") && !a.contains("18446744073709551615"));
        for field in [
            "contract_version",
            "tier",
            "idealised",
            "dt_s",
            "min_pulse_ticks",
            "max_turn_ticks",
            "max_episode_ticks",
            "sensor_period_ticks",
            "nominal_mass_kg",
            "nominal_inertia_kg_m2",
            "chaser_ring_body_m",
            "target_ring_in_d_m",
            "chaser_hull_radius_m",
            "ring_capture_aperture_m",
            "station_hull_radius_m",
            "keep_out_sphere_radius_m",
            "corridor_half_angle_rad",
            "corridor_terminal_radius_m",
            "max_range_m",
            "range_m",
            "range_tol_m",
            "max_lateral_offset_m",
            "max_speed_m_s",
            "dwell_ticks",
            "initial_impulse_budget_n_s",
            "orbital_dynamics",
            "orbit_mean_motion_rad_s",
            "pos_m_quantum",
            "vel_m_s_quantum",
            "angle_deg_quantum",
            "rate_deg_s_quantum",
            "unit_vec_quantum",
            "impulse_n_s_quantum",
        ] {
            assert!(
                a.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .any(|s| s == field),
                "{field}"
            );
        }
        assert_eq!(
            a.lines()
                .filter(
                    |l| ["position", "direction", "thrust_n", "force_n", "torque_nm"]
                        .iter()
                        .all(|field| l.contains(field))
                )
                .count(),
            16
        );
    }
}

const DISPLAY_LINE_NAMES: [&str; 15] = [
    "tick",
    "range_m",
    "lateral_m",
    "closing_m_s",
    "lateral_vel_m_s",
    "attitude_deg",
    "rel_rate_deg_s",
    "gyro_deg_s",
    "hill",
    "impulse_left_n_s",
    "holds",
    "zone",
    "corridor_margin_m",
    "last_turn",
    "alarm",
];

#[test]
fn brief_frames_has_one_entry_for_every_display_line() {
    let ep = Episode::new(Tier::Tier1, 0);
    let mut brief = String::new();
    assert_eq!(render_brief(ep.brief(), Ticks, &mut brief), Ok(()));
    // reason: the contract locates the frames section between these two headers.
    let frames = brief
        .split_once("\nframes\n")
        .and_then(|(_, rest)| rest.split_once("\nthrusters\n"))
        .expect("frames section")
        .0;
    let missing: Vec<_> = DISPLAY_LINE_NAMES
        .into_iter()
        .filter(|label| {
            !frames.lines().any(|line| {
                line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .any(|word| word == *label)
            })
        })
        .collect();
    assert!(missing.is_empty(), "missing frame entries: {missing:?}");
}

#[test]
fn brief_legend_one_line_names_each_display_line() {
    let ep = Episode::new(Tier::Tier1, 0);
    let mut brief = String::new();
    assert_eq!(render_brief(ep.brief(), Ticks, &mut brief), Ok(()));
    // reason: the contract locates the one-line legend between these two headers.
    let legend = brief
        .split_once("\nlegend\n")
        .and_then(|(_, rest)| rest.split_once("\naction\n"))
        .expect("legend section")
        .0;
    assert_eq!(legend.lines().count(), 1);
    let missing: Vec<_> = DISPLAY_LINE_NAMES
        .into_iter()
        .filter(|label| {
            !legend
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .any(|word| word == *label)
        })
        .collect();
    assert!(missing.is_empty(), "missing legend entries: {missing:?}");
}
