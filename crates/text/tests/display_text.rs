//! Display text tests: the lossless round trip on classical flights, the fifteen-line layout,
//! the parser's refusals line by line, canonical form, and the rules for writing.

use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::sensor::{DEFAULT_DISPLAY_PRECISION, DisplayPrecision, quantize};
use spacebench_dock::{
    ClassicalPilot, Episode, FailureReason, HillBasisBody, InterruptReason, Pilot, PilotDisplay,
    TerminalOutcome, Tier, Zone,
};
use spacebench_text::{
    DisplayParseError, DisplayRenderError, FieldCause, MAX_FIXED_INTEGER, PrecisionError,
    parse_display, render_display,
};

/// A valid display text under `DEFAULT_DISPLAY_PRECISION`, one entry per line, without the `\n`.
const SAMPLE: [&str; 15] = [
    "tick 12 meas_tick 10 idealised yes nav valid",
    "range_m -0.0123",
    "lateral_m y +0.0010 z -0.0002",
    "closing_m_s +0.0500",
    "lateral_vel_m_s y +0.0001 z +0.0000",
    "attitude_deg roll +1.500 pitch -0.250 yaw +0.000",
    "rel_rate_deg_s x +0.010 y +0.000 z -0.030",
    "gyro_deg_s x +0.001 y -0.002 z +0.000",
    "hill e_r +0.1000 +0.0000 -0.9999 e_n +0.0000 +1.0000 +0.0000",
    "impulse_left_n_s +120",
    "holds 250m done 30m open 10m open",
    "zone keep_out_corridor",
    "corridor_margin_m +0.0500",
    "last_turn ticks 40 ended hold_acquired_250m",
    "alarm off",
];

/// The word that starts each line of the layout.
const FIRST_WORDS: [&str; 15] = [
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

/// The fixed words of the layout (labels, enum words and field names).
const LAYOUT_WORDS: &[&str] = &[
    "tick",
    "meas_tick",
    "idealised",
    "yes",
    "no",
    "nav",
    "valid",
    "invalid",
    "range_m",
    "lateral_m",
    "y",
    "z",
    "closing_m_s",
    "lateral_vel_m_s",
    "attitude_deg",
    "roll",
    "pitch",
    "yaw",
    "rel_rate_deg_s",
    "x",
    "gyro_deg_s",
    "hill",
    "e_r",
    "e_n",
    "none",
    "impulse_left_n_s",
    "holds",
    "250m",
    "30m",
    "10m",
    "done",
    "open",
    "zone",
    "outer_approach",
    "keep_out_corridor",
    "near_field",
    "terminal",
    "corridor_margin_m",
    "last_turn",
    "ticks",
    "ended",
    "alarm",
    "on",
    "off",
];

/// Every interrupt name in the layout, with the reason it stands for.
const INTERRUPTS: [(&str, InterruptReason); 16] = [
    ("completed", InterruptReason::Completed),
    ("hold_acquired_250m", InterruptReason::HoldAcquired(0)),
    ("hold_acquired_30m", InterruptReason::HoldAcquired(1)),
    ("hold_acquired_10m", InterruptReason::HoldAcquired(2)),
    (
        "zone_changed_outer_approach",
        InterruptReason::ZoneChanged(Zone::OuterApproach),
    ),
    (
        "zone_changed_keep_out_corridor",
        InterruptReason::ZoneChanged(Zone::KeepOutCorridor),
    ),
    (
        "zone_changed_near_field",
        InterruptReason::ZoneChanged(Zone::NearField),
    ),
    (
        "zone_changed_terminal",
        InterruptReason::ZoneChanged(Zone::Terminal),
    ),
    ("actuator_alarm", InterruptReason::ActuatorAlarm),
    ("low_impulse", InterruptReason::LowImpulse),
    ("docked", InterruptReason::Terminal(TerminalOutcome::Docked)),
    (
        "failed_contact_out_of_limits",
        InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::ContactOutOfLimits)),
    ),
    (
        "failed_hull_collision",
        InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::HullCollision)),
    ),
    (
        "failed_corridor_breach",
        InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::CorridorBreach)),
    ),
    (
        "failed_fuel_exhausted",
        InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::FuelExhausted)),
    ),
    (
        "failed_timeout",
        InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::Timeout)),
    ),
];

/// Joins lines into a text, adding the `\n` that ends each one.
fn lines_text(lines: &[&str]) -> String {
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    text
}

fn sample_text() -> String {
    lines_text(&SAMPLE)
}

/// The sample with line `number` (1-based) replaced by `line`.
fn sample_with(number: usize, line: &str) -> String {
    let mut lines: Vec<&str> = SAMPLE.to_vec();
    lines[number - 1] = line;
    lines_text(&lines)
}

fn parse_sample(text: &str) -> Result<PilotDisplay, DisplayParseError> {
    parse_display(text, &DEFAULT_DISPLAY_PRECISION)
}

fn render(
    display: &PilotDisplay,
    precision: &DisplayPrecision,
) -> Result<String, DisplayRenderError> {
    let mut text = String::new();
    render_display(display, precision, &mut text)?;
    Ok(text)
}

fn expect_ok<T, E: core::fmt::Debug>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(err) => panic!("{what}: {err:?}"),
    }
}

fn bad(line: u8, field: &'static str, cause: FieldCause) -> DisplayParseError {
    DisplayParseError::BadField { line, field, cause }
}

/// A display with every field at zero, `valid` set and no hill basis.
fn blank_display() -> PilotDisplay {
    PilotDisplay {
        tick: 0,
        measurement_tick: 0,
        idealised: false,
        valid: true,
        range_m: 0.0,
        lateral_offset_d_m: [0.0; 2],
        closing_speed_m_s: 0.0,
        lateral_velocity_d_m_s: [0.0; 2],
        roll_deg: 0.0,
        pitch_deg: 0.0,
        yaw_deg: 0.0,
        rel_rate_body_deg_s: [0.0; 3],
        body_gyro_deg_s: [0.0; 3],
        hill_basis_in_body: None,
        remaining_impulse_n_s: 0.0,
        holds_completed: [false; 3],
        zone: Zone::OuterApproach,
        measured_corridor_margin_m: 0.0,
        last_turn_ticks: 0,
        last_interrupt: InterruptReason::Completed,
        actuator_alarm: false,
    }
}

/// Whether `token` is a number in the layout: an optional sign, digits, and at most one point.
fn is_number(token: &str) -> bool {
    let body = token
        .strip_prefix('+')
        .or_else(|| token.strip_prefix('-'))
        .unwrap_or(token);
    body.bytes().any(|b| b.is_ascii_digit())
        && body.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && body.bytes().filter(|&b| b == b'.').count() <= 1
}

fn is_layout_token(token: &str) -> bool {
    LAYOUT_WORDS.contains(&token)
        || INTERRUPTS.iter().any(|(name, _)| *name == token)
        || is_number(token)
}

/// Asserts the text is exactly fifteen lines in the layout: each line ends with `\n`, starts with
/// its layout word, and has only layout words and field values as tokens.
fn assert_layout(text: &str) {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    assert_eq!(lines.len(), 15, "the text has {} lines", lines.len());
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        let Some(body) = line.strip_suffix('\n') else {
            panic!("line {number} does not end with a line end");
        };
        let tokens: Vec<&str> = body.split(' ').collect();
        assert_eq!(
            tokens[0], FIRST_WORDS[index],
            "line {number} starts with its label"
        );
        for token in tokens {
            assert!(
                is_layout_token(token),
                "line {number}: token {token:?} is neither a layout word nor a field value"
            );
        }
    }
}

fn assert_same_bits(label: &str, a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len(), "{label}: length");
    for (index, (x, y)) in a.iter().zip(b).enumerate() {
        assert_eq!(
            x.to_bits(),
            y.to_bits(),
            "{label}[{index}]: {x:?} against {y:?}"
        );
    }
}

/// Asserts two displays are equal field for field, with every `f64` equal in its bits.
fn assert_bit_equal(a: &PilotDisplay, b: &PilotDisplay) {
    assert_eq!(a.tick, b.tick, "tick");
    assert_eq!(a.measurement_tick, b.measurement_tick, "measurement_tick");
    assert_eq!(a.idealised, b.idealised, "idealised");
    assert_eq!(a.valid, b.valid, "valid");
    assert_same_bits("range_m", &[a.range_m], &[b.range_m]);
    assert_same_bits(
        "lateral_offset_d_m",
        &a.lateral_offset_d_m,
        &b.lateral_offset_d_m,
    );
    assert_same_bits(
        "closing_speed_m_s",
        &[a.closing_speed_m_s],
        &[b.closing_speed_m_s],
    );
    assert_same_bits(
        "lateral_velocity_d_m_s",
        &a.lateral_velocity_d_m_s,
        &b.lateral_velocity_d_m_s,
    );
    assert_same_bits(
        "attitude_deg",
        &[a.roll_deg, a.pitch_deg, a.yaw_deg],
        &[b.roll_deg, b.pitch_deg, b.yaw_deg],
    );
    assert_same_bits(
        "rel_rate_body_deg_s",
        &a.rel_rate_body_deg_s,
        &b.rel_rate_body_deg_s,
    );
    assert_same_bits("body_gyro_deg_s", &a.body_gyro_deg_s, &b.body_gyro_deg_s);
    match (&a.hill_basis_in_body, &b.hill_basis_in_body) {
        (None, None) => {}
        (Some(x), Some(y)) => {
            assert_same_bits("e_r_body", &x.e_r_body, &y.e_r_body);
            assert_same_bits("e_n_body", &x.e_n_body, &y.e_n_body);
        }
        _ => panic!("the hill basis is present in one display and absent in the other"),
    }
    assert_same_bits(
        "remaining_impulse_n_s",
        &[a.remaining_impulse_n_s],
        &[b.remaining_impulse_n_s],
    );
    assert_eq!(a.holds_completed, b.holds_completed, "holds_completed");
    assert_eq!(a.zone, b.zone, "zone");
    assert_same_bits(
        "measured_corridor_margin_m",
        &[a.measured_corridor_margin_m],
        &[b.measured_corridor_margin_m],
    );
    assert_eq!(a.last_turn_ticks, b.last_turn_ticks, "last_turn_ticks");
    assert_eq!(a.last_interrupt, b.last_interrupt, "last_interrupt");
    assert_eq!(a.actuator_alarm, b.actuator_alarm, "actuator_alarm");
}

/// Checks one display: its text is the fifteen-line layout, parsing the text gives the same bits,
/// and rendering the parsed display gives the same text back (canonical form).
fn check_display(display: &PilotDisplay, precision: &DisplayPrecision) {
    let text = expect_ok(render(display, precision), "render");
    assert_layout(&text);
    let parsed = expect_ok(parse_display(&text, precision), "parse the rendered text");
    assert_bit_equal(display, &parsed);
    let again = expect_ok(render(&parsed, precision), "render the parsed display");
    assert_eq!(again, text, "canonical form");
}

/// Flies the classical pilot on `tier` from `seed`. Calls `visit` with the display observed before
/// each turn and with the display in each turn report. Returns the episode and the turn count.
fn fly(tier: Tier, seed: u64, mut visit: impl FnMut(&PilotDisplay)) -> (Episode, u32) {
    let mut episode = Episode::new(tier, seed);
    let mut pilot = ClassicalPilot::new(episode.brief());
    let mut turns = 0u32;
    while episode.outcome().is_none() {
        let observed = episode.observe();
        visit(&observed);
        let command = pilot.decide(episode.brief(), &observed);
        let report = expect_ok(
            episode.step_turn(command),
            "the classical command is accepted",
        );
        visit(&report.display);
        turns += 1;
        assert!(turns < 10_000, "the flight did not end within 10000 turns");
    }
    (episode, turns)
}

/// A sink that refuses every write.
struct RefuseEveryWrite;

impl core::fmt::Write for RefuseEveryWrite {
    fn write_str(&mut self, _text: &str) -> core::fmt::Result {
        Err(core::fmt::Error)
    }
}

/// A sink that accepts `left` writes and refuses the rest.
struct RefuseAfter {
    left: usize,
    written: String,
}

impl core::fmt::Write for RefuseAfter {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        if self.left == 0 {
            return Err(core::fmt::Error);
        }
        self.left -= 1;
        self.written.push_str(text);
        Ok(())
    }
}

#[test]
fn sample_parses_and_renders_back_to_itself() {
    let text = sample_text();
    let display = expect_ok(parse_sample(&text), "the sample parses");
    assert_eq!(display.tick, 12);
    assert_eq!(display.measurement_tick, 10);
    assert!(display.idealised);
    assert!(display.valid);
    assert_eq!(display.range_m.to_bits(), (-(123.0f64 * 1e-4)).to_bits());
    assert_eq!(display.remaining_impulse_n_s, 120.0);
    assert_eq!(display.holds_completed, [true, false, false]);
    assert_eq!(display.zone, Zone::KeepOutCorridor);
    assert_eq!(display.last_turn_ticks, 40);
    assert_eq!(display.last_interrupt, InterruptReason::HoldAcquired(0));
    assert!(!display.actuator_alarm);
    assert_eq!(
        expect_ok(
            render(&display, &DEFAULT_DISPLAY_PRECISION),
            "render the sample"
        ),
        text
    );
}

#[test]
fn six_tiers_seed0_display_is_lossless_at_every_turn() {
    for tier in ALL_TIERS {
        let precision = Episode::new(tier, 0).brief().display_precision;
        let mut displays = 0usize;
        let (episode, turns) = fly(tier, 0, |display| {
            check_display(display, &precision);
            displays += 1;
        });
        assert_eq!(displays, 2 * turns as usize, "two displays per turn");
        println!(
            "{tier:?} seed 0: turns={turns} displays={displays} outcome={:?}",
            episode.outcome()
        );
    }
}

#[test]
#[ignore = "180 flights (six tiers x seeds 0..=29); run with: cargo test --release --locked -p spacebench-text -- --ignored"]
fn all_tiers_and_seeds_display_is_lossless_at_every_turn() {
    let mut flights = 0usize;
    let mut displays = 0usize;
    let mut turn_total = 0usize;
    let mut docked = 0usize;
    for tier in ALL_TIERS {
        let precision = Episode::new(tier, 0).brief().display_precision;
        for seed in 0..30u64 {
            let (episode, turns) = fly(tier, seed, |display| {
                check_display(display, &precision);
                displays += 1;
            });
            flights += 1;
            turn_total += turns as usize;
            if episode.outcome() == Some(TerminalOutcome::Docked) {
                docked += 1;
            }
        }
    }
    assert_eq!(flights, 180, "six tiers times thirty seeds");
    assert_eq!(displays, 2 * turn_total, "two displays per turn");
    println!(
        "display lossless: flights={flights} docked={docked} turns={turn_total} displays={displays}"
    );
}

#[test]
fn a_missing_line_is_refused_at_its_number() {
    for number in 1..=15usize {
        let text = lines_text(&SAMPLE[..number - 1]);
        assert_eq!(
            parse_sample(&text),
            Err(DisplayParseError::MissingLine { line: number as u8 }),
            "text with the first {} lines",
            number - 1
        );
    }
}

#[test]
fn a_missing_final_newline_is_a_missing_line_fifteen() {
    let text = sample_text();
    assert_eq!(
        parse_sample(&text[..text.len() - 1]),
        Err(DisplayParseError::MissingLine { line: 15 })
    );
}

#[test]
fn text_after_the_fifteenth_line_is_refused() {
    let mut extra = sample_text();
    extra.push_str("x\n");
    assert_eq!(
        parse_sample(&extra),
        Err(DisplayParseError::TrailingText { line: 16 })
    );

    let mut blank = sample_text();
    blank.push('\n');
    assert_eq!(
        parse_sample(&blank),
        Err(DisplayParseError::TrailingText { line: 16 })
    );

    let mut partial = sample_text();
    partial.push_str("tick 13");
    assert_eq!(
        parse_sample(&partial),
        Err(DisplayParseError::TrailingText { line: 16 })
    );
}

#[test]
fn text_after_the_last_field_of_any_line_is_refused_at_that_line() {
    for number in 1..=15usize {
        let text = sample_with(number, &format!("{} extra", SAMPLE[number - 1]));
        assert_eq!(
            parse_sample(&text),
            Err(DisplayParseError::TrailingText { line: number as u8 }),
            "line {number}"
        );
    }
}

#[test]
fn a_wrong_label_is_refused_with_the_label_it_expected() {
    assert_eq!(
        parse_sample(&sample_with(1, "tick 12 meas 10 idealised yes nav valid")),
        Err(bad(1, "meas_tick", FieldCause::Label))
    );
    assert_eq!(
        parse_sample(&sample_with(2, "range_mm -0.0123")),
        Err(bad(2, "range_m", FieldCause::Label))
    );
    assert_eq!(
        parse_sample(&sample_with(3, "lateral_m y +0.0010 q -0.0002")),
        Err(bad(3, "z", FieldCause::Label))
    );
    assert_eq!(
        parse_sample(&sample_with(12, "Zone keep_out_corridor")),
        Err(bad(12, "zone", FieldCause::Label))
    );
    assert_eq!(
        parse_sample(&sample_with(11, "holds 250m done 30m open 10 open")),
        Err(bad(11, "10m", FieldCause::Label))
    );
}

#[test]
fn a_wrong_enum_word_is_refused_as_enum() {
    assert_eq!(
        parse_sample(&sample_with(
            1,
            "tick 12 meas_tick 10 idealised maybe nav valid"
        )),
        Err(bad(1, "idealised", FieldCause::Enum))
    );
    assert_eq!(
        parse_sample(&sample_with(1, "tick 12 meas_tick 10 idealised yes nav up")),
        Err(bad(1, "nav", FieldCause::Enum))
    );
    assert_eq!(
        parse_sample(&sample_with(1, "tick 12 meas_tick 10 idealised yes nav")),
        Err(bad(1, "nav", FieldCause::Enum)),
        "a missing token reads as the empty word"
    );
    assert_eq!(
        parse_sample(&sample_with(11, "holds 250m half 30m open 10m open")),
        Err(bad(11, "250m", FieldCause::Enum))
    );
    assert_eq!(
        parse_sample(&sample_with(12, "zone moon")),
        Err(bad(12, "zone", FieldCause::Enum))
    );
    assert_eq!(
        parse_sample(&sample_with(15, "alarm on1")),
        Err(bad(15, "alarm", FieldCause::Enum))
    );
}

#[test]
fn a_wrong_number_of_decimals_or_a_missing_point_is_refused_as_fixed() {
    assert_eq!(
        parse_sample(&sample_with(2, "range_m -0.012")),
        Err(bad(2, "range_m", FieldCause::Fixed))
    );
    assert_eq!(
        parse_sample(&sample_with(2, "range_m -0.01234")),
        Err(bad(2, "range_m", FieldCause::Fixed))
    );
    assert_eq!(
        parse_sample(&sample_with(2, "range_m -0")),
        Err(bad(2, "range_m", FieldCause::Fixed))
    );
    assert_eq!(
        parse_sample(&sample_with(2, "range_m 0.0123")),
        Err(bad(2, "range_m", FieldCause::Fixed)),
        "no sign"
    );
    assert_eq!(
        parse_sample(&sample_with(2, "range_m +0123")),
        Err(bad(2, "range_m", FieldCause::Fixed)),
        "no point"
    );
    assert_eq!(
        parse_sample(&sample_with(4, "closing_m_s +0.05")),
        Err(bad(4, "closing_m_s", FieldCause::Fixed))
    );
    assert_eq!(
        parse_sample(&sample_with(
            6,
            "attitude_deg roll +1.5 pitch -0.250 yaw +0.000"
        )),
        Err(bad(6, "roll", FieldCause::Fixed))
    );
    assert_eq!(
        parse_sample(&sample_with(10, "impulse_left_n_s +120.0")),
        Err(bad(10, "impulse_left_n_s", FieldCause::Fixed)),
        "the impulse quantum has no decimal places"
    );
    assert_eq!(
        parse_sample(&sample_with(
            9,
            "hill e_r +0.100 +0.0000 -0.9999 e_n +0.0000 +1.0000 +0.0000"
        )),
        Err(bad(9, "e_r", FieldCause::Fixed))
    );
}

#[test]
fn a_negative_zero_is_refused_as_negative_zero() {
    assert_eq!(
        parse_sample(&sample_with(2, "range_m -0.0000")),
        Err(bad(2, "range_m", FieldCause::NegativeZero))
    );
    assert_eq!(
        parse_sample(&sample_with(10, "impulse_left_n_s -0")),
        Err(bad(10, "impulse_left_n_s", FieldCause::NegativeZero))
    );
    assert_eq!(
        parse_sample(&sample_with(3, "lateral_m y -0.0000 z +0.0000")),
        Err(bad(3, "y", FieldCause::NegativeZero))
    );
}

#[test]
fn leading_zeros_and_signed_unsigned_integers_are_refused() {
    assert_eq!(
        parse_sample(&sample_with(2, "range_m +00.0123")),
        Err(bad(2, "range_m", FieldCause::Fixed))
    );
    assert_eq!(
        parse_sample(&sample_with(
            1,
            "tick 012 meas_tick 10 idealised yes nav valid"
        )),
        Err(bad(1, "tick", FieldCause::Unsigned))
    );
    assert_eq!(
        parse_sample(&sample_with(
            1,
            "tick 12 meas_tick 010 idealised yes nav valid"
        )),
        Err(bad(1, "meas_tick", FieldCause::Unsigned))
    );
    assert_eq!(
        parse_sample(&sample_with(
            1,
            "tick +12 meas_tick 10 idealised yes nav valid"
        )),
        Err(bad(1, "tick", FieldCause::Unsigned))
    );
    assert_eq!(
        parse_sample(&sample_with(14, "last_turn ticks 040 ended completed")),
        Err(bad(14, "ticks", FieldCause::Unsigned))
    );
}

#[test]
fn a_double_space_or_a_trailing_space_is_refused() {
    assert_eq!(
        parse_sample(&sample_with(2, "range_m  -0.0123")),
        Err(bad(2, "range_m", FieldCause::Fixed))
    );
    assert_eq!(
        parse_sample(&sample_with(
            1,
            "tick 12  meas_tick 10 idealised yes nav valid"
        )),
        Err(bad(1, "meas_tick", FieldCause::Label))
    );
    assert_eq!(
        parse_sample(&sample_with(15, "alarm off ")),
        Err(DisplayParseError::TrailingText { line: 15 })
    );
}

#[test]
fn a_value_too_large_for_its_type_is_refused_as_overflow() {
    assert_eq!(
        parse_sample(&sample_with(
            1,
            "tick 18446744073709551616 meas_tick 10 idealised yes nav valid"
        )),
        Err(bad(1, "tick", FieldCause::Overflow))
    );
    assert_eq!(
        parse_sample(&sample_with(
            14,
            "last_turn ticks 4294967296 ended completed"
        )),
        Err(bad(14, "ticks", FieldCause::Overflow))
    );
    assert_eq!(
        parse_sample(&sample_with(2, "range_m +112589990684.2625")),
        Err(bad(2, "range_m", FieldCause::Overflow)),
        "the digits without the point are 1125899906842625, above MAX_FIXED_INTEGER"
    );
    assert_eq!(
        parse_sample(&sample_with(10, "impulse_left_n_s +1125899906842625")),
        Err(bad(10, "impulse_left_n_s", FieldCause::Overflow))
    );
}

#[test]
fn the_largest_fixed_integer_is_accepted_and_written_back() {
    // reason: 112589990684.2624 with four decimals is the integer 1125899906842624 = 2^50, the
    // largest accepted magnitude.
    let text = sample_with(2, "range_m +112589990684.2624");
    let display = expect_ok(parse_sample(&text), "2^50 is accepted");
    assert_eq!(
        expect_ok(render(&display, &DEFAULT_DISPLAY_PRECISION), "render"),
        text
    );
}

#[test]
fn every_interrupt_name_parses_to_its_reason_and_renders_back() {
    for (name, reason) in INTERRUPTS {
        let text = sample_with(14, &format!("last_turn ticks 40 ended {name}"));
        let display = expect_ok(parse_sample(&text), name);
        assert_eq!(display.last_interrupt, reason, "{name}");
        assert_eq!(
            expect_ok(render(&display, &DEFAULT_DISPLAY_PRECISION), name),
            text,
            "{name}"
        );
    }
}

#[test]
fn unknown_interrupt_names_are_refused_as_enum() {
    for name in [
        "hold_acquired_3m",
        "zone_changed_moon",
        "zone_changed_",
        "Completed",
        "failed_unknown",
    ] {
        assert_eq!(
            parse_sample(&sample_with(
                14,
                &format!("last_turn ticks 40 ended {name}")
            )),
            Err(bad(14, "ended", FieldCause::Enum)),
            "{name}"
        );
    }
}

#[test]
fn hill_none_and_the_hill_vectors_parse_and_render_back() {
    let none_line = "hill none";
    let text = sample_with(9, none_line);
    let display = expect_ok(parse_sample(&text), "hill none parses");
    assert_eq!(display.hill_basis_in_body, None);
    assert_eq!(
        expect_ok(render(&display, &DEFAULT_DISPLAY_PRECISION), "render"),
        text
    );

    let vectors = expect_ok(parse_sample(&sample_text()), "the sample parses");
    let basis = expect_ok(
        vectors.hill_basis_in_body.ok_or(()),
        "the sample carries a hill basis",
    );
    assert_eq!(basis.e_r_body[0].to_bits(), (1000.0 * 1e-4f64).to_bits());
    assert_eq!(basis.e_r_body[2].to_bits(), (-(9999.0 * 1e-4f64)).to_bits());
    assert_eq!(basis.e_n_body[1].to_bits(), (10000.0 * 1e-4f64).to_bits());

    assert_eq!(
        parse_sample(&sample_with(
            9,
            "hill e_x +0.1000 +0.0000 -0.9999 e_n +0.0000 +1.0000 +0.0000"
        )),
        Err(bad(9, "e_r", FieldCause::Label))
    );
    assert_eq!(
        parse_sample(&sample_with(
            9,
            "hill e_r +0.1000 +0.0000 -0.9999 e_x +0.0000 +1.0000 +0.0000"
        )),
        Err(bad(9, "e_n", FieldCause::Label))
    );
    assert_eq!(
        parse_sample(&sample_with(9, "hill")),
        Err(bad(9, "e_r", FieldCause::Label))
    );
    assert_eq!(
        parse_sample(&sample_with(9, "hill none extra")),
        Err(DisplayParseError::TrailingText { line: 9 })
    );
}

#[test]
fn the_first_failing_line_is_the_one_reported() {
    let mut lines: Vec<&str> = SAMPLE.to_vec();
    lines[1] = "range_m -0.012";
    lines[8] = "hill e_x +0.1000 +0.0000 -0.9999 e_n +0.0000 +1.0000 +0.0000";
    assert_eq!(
        parse_sample(&lines_text(&lines)),
        Err(bad(2, "range_m", FieldCause::Fixed))
    );
}

#[test]
fn lines_out_of_order_are_refused_at_the_first_wrong_line() {
    let mut swapped = SAMPLE;
    swapped.swap(1, 2);
    assert_eq!(
        parse_sample(&lines_text(&swapped)),
        Err(bad(2, "range_m", FieldCause::Label))
    );
}

#[test]
fn values_without_text_are_refused_before_any_byte_is_written() {
    let base = expect_ok(parse_sample(&sample_text()), "the sample parses");

    let mut nan_range = base;
    nan_range.range_m = f64::NAN;
    let mut inf_closing = base;
    inf_closing.closing_speed_m_s = f64::INFINITY;
    let mut nan_roll = base;
    nan_roll.roll_deg = f64::NAN;
    let mut over_bound = base;
    over_bound.range_m = (MAX_FIXED_INTEGER + 1) as f64 * 1e-4;
    let mut hold_three = base;
    hold_three.last_interrupt = InterruptReason::HoldAcquired(3);
    let mut nan_margin = base;
    nan_margin.measured_corridor_margin_m = f64::NAN;

    let cases = [
        (
            nan_range,
            DisplayRenderError::Unrepresentable { field: "range_m" },
        ),
        (
            inf_closing,
            DisplayRenderError::Unrepresentable {
                field: "closing_m_s",
            },
        ),
        (
            nan_roll,
            DisplayRenderError::Unrepresentable { field: "roll" },
        ),
        (
            over_bound,
            DisplayRenderError::Unrepresentable { field: "range_m" },
        ),
        (
            hold_three,
            DisplayRenderError::Unrepresentable { field: "ended" },
        ),
        (
            nan_margin,
            DisplayRenderError::Unrepresentable {
                field: "corridor_margin_m",
            },
        ),
    ];
    for (display, expected) in cases {
        let mut out = String::new();
        assert_eq!(
            render_display(&display, &DEFAULT_DISPLAY_PRECISION, &mut out),
            Err(expected)
        );
        assert!(out.is_empty(), "nothing is written before {expected:?}");
    }
}

#[test]
fn quanta_that_are_not_decimal_are_refused_for_render_and_parse() {
    let cases = [
        (
            DisplayPrecision {
                pos_m_quantum: 0.5,
                ..DEFAULT_DISPLAY_PRECISION
            },
            "pos_m_quantum",
        ),
        (
            DisplayPrecision {
                rate_deg_s_quantum: 1e-10,
                ..DEFAULT_DISPLAY_PRECISION
            },
            "rate_deg_s_quantum",
        ),
        (
            DisplayPrecision {
                unit_vec_quantum: f64::from_bits(1e-4f64.to_bits() + 1),
                ..DEFAULT_DISPLAY_PRECISION
            },
            "unit_vec_quantum",
        ),
        (
            DisplayPrecision {
                impulse_n_s_quantum: 0.0,
                ..DEFAULT_DISPLAY_PRECISION
            },
            "impulse_n_s_quantum",
        ),
    ];
    for (precision, field) in cases {
        let display = blank_display();
        let mut out = String::new();
        assert_eq!(
            render_display(&display, &precision, &mut out),
            Err(DisplayRenderError::Precision(
                PrecisionError::NotDecimalQuantum { field }
            )),
            "{field}"
        );
        assert!(out.is_empty(), "{field}: nothing is written");
        assert_eq!(
            parse_display(&sample_text(), &precision),
            Err(DisplayParseError::Precision(
                PrecisionError::NotDecimalQuantum { field }
            )),
            "{field}"
        );
    }
}

#[test]
fn a_sink_that_refuses_gives_fmt() {
    let display = expect_ok(parse_sample(&sample_text()), "the sample parses");
    let mut refuse = RefuseEveryWrite;
    assert_eq!(
        render_display(&display, &DEFAULT_DISPLAY_PRECISION, &mut refuse),
        Err(DisplayRenderError::Fmt)
    );
    let mut partial = RefuseAfter {
        left: 40,
        written: String::new(),
    };
    assert_eq!(
        render_display(&display, &DEFAULT_DISPLAY_PRECISION, &mut partial),
        Err(DisplayRenderError::Fmt)
    );
}

#[test]
fn lossless_for_every_decimal_quantum_up_to_the_integer_bound() {
    let quanta: [f64; 10] = [1e0, 1e-1, 1e-2, 1e-3, 1e-4, 1e-5, 1e-6, 1e-7, 1e-8, 1e-9];
    let bound = MAX_FIXED_INTEGER as i64;
    let integers = [
        0,
        1,
        -1,
        123_456_789,
        -987_654_321,
        bound - 1,
        bound,
        -bound,
    ];
    let mut checked = 0usize;
    for quantum in quanta {
        let precision = DisplayPrecision {
            pos_m_quantum: quantum,
            vel_m_s_quantum: quantum,
            angle_deg_quantum: quantum,
            rate_deg_s_quantum: quantum,
            unit_vec_quantum: quantum,
            impulse_n_s_quantum: quantum,
        };
        for &n in &integers {
            let value = quantize(n as f64 * quantum, quantum);
            let mut display = blank_display();
            display.range_m = value;
            display.lateral_offset_d_m = [value; 2];
            display.closing_speed_m_s = value;
            display.lateral_velocity_d_m_s = [value; 2];
            display.roll_deg = value;
            display.pitch_deg = value;
            display.yaw_deg = value;
            display.rel_rate_body_deg_s = [value; 3];
            display.body_gyro_deg_s = [value; 3];
            display.hill_basis_in_body = Some(HillBasisBody {
                e_r_body: [value; 3],
                e_n_body: [value; 3],
            });
            display.remaining_impulse_n_s = value;
            display.measured_corridor_margin_m = value;
            check_display(&display, &precision);
            checked += 1;
        }
        let mut over = blank_display();
        over.range_m = quantize((bound + 1) as f64 * quantum, quantum);
        assert_eq!(
            render(&over, &precision),
            Err(DisplayRenderError::Unrepresentable { field: "range_m" }),
            "quantum {quantum:e}: 2^50 + 1 is above the bound"
        );
    }
    assert_eq!(checked, quanta.len() * integers.len());
    println!(
        "lossless sweep: quanta={} integers={} checked={checked}",
        quanta.len(),
        integers.len()
    );
}
// @end
