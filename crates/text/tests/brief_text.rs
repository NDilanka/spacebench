//! Brief text tests, for the six tiers at seed 0 unless a test says otherwise: the ASCII and
//! newline rules, the fixed section order and sizes, every field line with its units, the numbers
//! read back to the same bits, the nominal thrusters with force and torque recomputed, the frames
//! and legend words, the two action encodings, and the rule that the text depends only on the
//! public brief.

use spacebench_core::Vec3;
use spacebench_dock::scenario::ALL_TIERS;
use spacebench_dock::{Episode, PublicBrief};
use spacebench_text::{ActionEncoding, COAST_LADDER16, ON_LADDER16, TEXT_VERSION, render_brief};

/// The line starts of the `brief` section, one per field of `PublicBrief` and of `DockGeometry`
/// and `display_precision`. Each must match exactly one line of the section.
const BRIEF_PREFIXES: &[&str] = &[
    "contract_version ",
    "tier ",
    "idealised ",
    "dt_s ",
    "min_pulse_ticks ",
    "max_turn_ticks ",
    "max_episode_ticks ",
    "sensor_period_ticks ",
    "nominal_mass_kg ",
    "nominal_inertia_kg_m2 row 0 ",
    "nominal_inertia_kg_m2 row 1 ",
    "nominal_inertia_kg_m2 row 2 ",
    "nominal_thrusters ",
    "geometry chaser_ring_body_m ",
    "geometry target_ring_in_d_m ",
    "geometry chaser_hull_radius_m ",
    "geometry ring_capture_aperture_m ",
    "geometry station_hull_radius_m ",
    "geometry keep_out_sphere_radius_m ",
    "geometry corridor_half_angle_rad ",
    "geometry corridor_terminal_radius_m ",
    "geometry max_range_m ",
    "holds 0 ",
    "holds 1 ",
    "holds 2 ",
    "initial_impulse_budget_n_s ",
    "orbital_dynamics ",
    "orbit_mean_motion_rad_s ",
    "display_precision ",
];

/// The start of each line of the `frames` section, in order: one per display line, then `origin`.
const FRAME_PREFIXES: &[&str] = &[
    "tick ticks:",
    "range_m m:",
    "lateral_m y z m:",
    "closing_m_s m/s:",
    "lateral_vel_m_s y z m/s:",
    "attitude_deg roll pitch yaw deg:",
    "rel_rate_deg_s x y z deg/s:",
    "gyro_deg_s x y z deg/s:",
    "hill e_r e_n:",
    "impulse_left_n_s N s:",
    "holds:",
    "zone:",
    "corridor_margin_m m:",
    "last_turn ticks:",
    "alarm on|off:",
    "origin:",
];

/// The interrupt names of the legend, apart from `zone_changed_<zone>`.
const INTERRUPT_WORDS: &[&str] = &[
    "completed",
    "hold_acquired_250m",
    "hold_acquired_30m",
    "hold_acquired_10m",
    "actuator_alarm",
    "low_impulse",
    "docked",
    "failed_contact_out_of_limits",
    "failed_hull_collision",
    "failed_corridor_breach",
    "failed_fuel_exhausted",
    "failed_timeout",
];

/// Renders the brief with `encoding`, failing the test if the renderer fails.
fn render(brief: &PublicBrief, encoding: ActionEncoding) -> String {
    let mut text = String::new();
    match render_brief(brief, encoding, &mut text) {
        Ok(()) => text,
        Err(err) => panic!("render_brief failed: {err:?}"),
    }
}

/// Splits `text` into its lines without the `\n`. Fails if a line has no newline or is empty.
fn lines_of(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    for piece in text.split_inclusive('\n') {
        match piece.strip_suffix('\n') {
            Some(line) => {
                assert!(!line.is_empty(), "the brief text has an empty line");
                lines.push(line);
            }
            None => panic!("a line does not end with a newline: {piece:?}"),
        }
    }
    lines
}

/// The index of the one line that equals `header`.
fn header_at(lines: &[&str], header: &str) -> usize {
    let found: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| **line == header)
        .map(|(index, _)| index)
        .collect();
    match found.as_slice() {
        &[only] => only,
        _ => panic!("expected one line {header:?}, found {}", found.len()),
    }
}

/// The one line of `lines` that starts with `prefix`.
fn the_line<'a>(lines: &[&'a str], prefix: &str) -> &'a str {
    let found: Vec<&'a str> = lines
        .iter()
        .copied()
        .filter(|line| line.starts_with(prefix))
        .collect();
    match found.as_slice() {
        &[only] => only,
        _ => panic!(
            "expected one line starting with {prefix:?}, found {}",
            found.len()
        ),
    }
}

/// Reads `token` as a decimal number, failing the test with `what` if it is not one.
fn parse_f64(what: &str, token: &str) -> f64 {
    match token.parse::<f64>() {
        Ok(value) => value,
        Err(err) => panic!("{what}: {token:?} is not a number ({err})"),
    }
}

/// The token after the first token equal to `label` on `line`.
fn token_after<'a>(line: &'a str, label: &str) -> &'a str {
    let tokens: Vec<&str> = line.split(' ').collect();
    match tokens.iter().position(|token| *token == label) {
        Some(at) if at + 1 < tokens.len() => tokens[at + 1],
        _ => panic!("{label:?} is not followed by a value in {line:?}"),
    }
}

/// Asserts that `printed` reads back to exactly the bits of `value`.
fn assert_bits(what: &str, printed: &str, value: f64) {
    let read = parse_f64(what, printed);
    assert_eq!(
        read.to_bits(),
        value.to_bits(),
        "{what}: printed {printed:?} for {value:?}"
    );
}

/// The cross product `a x b`, with each product and difference as its own operation, in the order
/// the renderer uses.
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The name of an encoding, for messages.
fn encoding_name(encoding: ActionEncoding) -> &'static str {
    match encoding {
        ActionEncoding::Ticks => "ticks",
        ActionEncoding::Ladder16 => "ladder16",
    }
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
}

impl core::fmt::Write for RefuseAfter {
    fn write_str(&mut self, _text: &str) -> core::fmt::Result {
        if self.left == 0 {
            return Err(core::fmt::Error);
        }
        self.left -= 1;
        Ok(())
    }
}

#[test]
fn every_tier_text_is_ascii_with_a_newline_on_every_line() {
    for tier in ALL_TIERS {
        let brief = *Episode::new(tier, 0).brief();
        for encoding in [ActionEncoding::Ticks, ActionEncoding::Ladder16] {
            let name = encoding_name(encoding);
            let text = render(&brief, encoding);
            assert!(text.is_ascii(), "{tier:?} {name}: the text is not ASCII");
            assert!(
                text.ends_with('\n'),
                "{tier:?} {name}: the text does not end with a newline"
            );
            let lines = lines_of(&text);
            assert_eq!(lines.len(), 76, "{tier:?} {name}: the layout has 76 lines");
            for line in &lines {
                assert!(
                    !line.starts_with(' ') && !line.ends_with(' '),
                    "{tier:?} {name}: stray space in {line:?}"
                );
            }
        }
    }
}

#[test]
fn the_sections_come_in_the_fixed_order_and_sizes() {
    let brief = *Episode::new(ALL_TIERS[0], 0).brief();
    let rendered_lines = render(&brief, ActionEncoding::Ticks);
    let lines = lines_of(&rendered_lines);
    let version = format!("version {TEXT_VERSION}");
    assert_eq!(lines[0], version.as_str());
    assert_eq!(header_at(&lines, "brief"), 1, "brief header");
    assert_eq!(header_at(&lines, "frames"), 31, "frames header");
    assert_eq!(header_at(&lines, "thrusters"), 48, "thrusters header");
    assert_eq!(header_at(&lines, "legend"), 65, "legend header");
    assert_eq!(header_at(&lines, "action"), 67, "action header");
    assert_eq!(lines.len(), 76, "total lines");
}

#[test]
fn the_brief_section_has_a_line_for_every_field() {
    let brief = *Episode::new(ALL_TIERS[0], 0).brief();
    let rendered_lines = render(&brief, ActionEncoding::Ticks);
    let lines = lines_of(&rendered_lines);
    let section = &lines[2..31];
    assert_eq!(section.len(), 29, "the brief section has 29 lines");
    for prefix in BRIEF_PREFIXES {
        the_line(section, prefix);
    }
}

#[test]
fn every_brief_number_reads_back_to_the_same_bits() {
    for tier in ALL_TIERS {
        let brief = *Episode::new(tier, 0).brief();
        let rendered_lines = render(&brief, ActionEncoding::Ticks);
        let lines = lines_of(&rendered_lines);
        let section = &lines[2..31];
        let tier_name = format!("{tier:?}");

        assert_eq!(
            token_after(the_line(section, "contract_version "), "contract_version").parse::<u32>(),
            Ok(brief.contract_version),
            "{tier_name}: contract_version"
        );
        let tier_line = the_line(section, "tier ");
        let expected_tier = format!("tier {} of 6", brief.tier as u8);
        assert_eq!(tier_line, expected_tier.as_str(), "{tier_name}: tier");
        let idealised = if brief.idealised {
            "idealised yes"
        } else {
            "idealised no"
        };
        assert_eq!(
            the_line(section, "idealised "),
            idealised,
            "{tier_name}: idealised"
        );
        assert_bits(
            "dt_s",
            token_after(the_line(section, "dt_s "), "dt_s"),
            brief.dt_s,
        );
        assert_eq!(
            token_after(the_line(section, "min_pulse_ticks "), "min_pulse_ticks").parse::<u32>(),
            Ok(brief.min_pulse_ticks),
            "{tier_name}: min_pulse_ticks"
        );
        assert_eq!(
            token_after(the_line(section, "max_turn_ticks "), "max_turn_ticks").parse::<u32>(),
            Ok(brief.max_turn_ticks),
            "{tier_name}: max_turn_ticks"
        );
        assert_eq!(
            token_after(the_line(section, "max_episode_ticks "), "max_episode_ticks")
                .parse::<u64>(),
            Ok(brief.max_episode_ticks),
            "{tier_name}: max_episode_ticks"
        );
        assert_eq!(
            token_after(
                the_line(section, "sensor_period_ticks "),
                "sensor_period_ticks"
            )
            .parse::<u32>(),
            Ok(brief.sensor_period_ticks),
            "{tier_name}: sensor_period_ticks"
        );
        assert_bits(
            "nominal_mass_kg",
            token_after(the_line(section, "nominal_mass_kg "), "nominal_mass_kg"),
            brief.nominal_mass_kg,
        );
        for (row, values) in brief.nominal_inertia_kg_m2.iter().enumerate() {
            let tokens: Vec<&str> = the_line(section, &format!("nominal_inertia_kg_m2 row {row} "))
                .split(' ')
                .collect();
            for (col, value) in values.iter().enumerate() {
                assert_bits("nominal_inertia_kg_m2", tokens[3 + col], *value);
            }
            assert_eq!(&tokens[6..8], ["kg", "m^2"], "{tier_name}: inertia unit");
        }
        let thruster_count = format!(
            "nominal_thrusters {} see thrusters section",
            brief.nominal_thrusters.len()
        );
        assert_eq!(
            the_line(section, "nominal_thrusters "),
            thruster_count.as_str()
        );

        let g = &brief.geometry;
        for (label, value) in [
            ("chaser_ring_body_m", g.chaser_ring_body_m),
            ("target_ring_in_d_m", g.target_ring_in_d_m),
        ] {
            let tokens: Vec<&str> = the_line(section, &format!("geometry {label} "))
                .split(' ')
                .collect();
            for (axis, component) in value.iter().enumerate() {
                assert_bits(label, tokens[2 + axis], *component);
            }
            assert_eq!(tokens[5], "m", "{tier_name}: {label} unit");
        }
        for (label, value, unit) in [
            ("chaser_hull_radius_m", g.chaser_hull_radius_m, "m"),
            ("ring_capture_aperture_m", g.ring_capture_aperture_m, "m"),
            ("station_hull_radius_m", g.station_hull_radius_m, "m"),
            ("keep_out_sphere_radius_m", g.keep_out_sphere_radius_m, "m"),
            ("corridor_half_angle_rad", g.corridor_half_angle_rad, "rad"),
            (
                "corridor_terminal_radius_m",
                g.corridor_terminal_radius_m,
                "m",
            ),
            ("max_range_m", g.max_range_m, "m"),
        ] {
            let tokens: Vec<&str> = the_line(section, &format!("geometry {label} "))
                .split(' ')
                .collect();
            assert_bits(label, tokens[2], value);
            assert_eq!(tokens[3], unit, "{tier_name}: {label} unit");
        }

        for (index, hold) in brief.holds.iter().enumerate() {
            let line = the_line(section, &format!("holds {index} "));
            assert_bits("range_m", token_after(line, "range_m"), hold.range_m);
            assert_bits(
                "range_tol_m",
                token_after(line, "range_tol_m"),
                hold.range_tol_m,
            );
            assert_bits(
                "max_lateral_offset_m",
                token_after(line, "max_lateral_offset_m"),
                hold.max_lateral_offset_m,
            );
            assert_bits(
                "max_speed_m_s",
                token_after(line, "max_speed_m_s"),
                hold.max_speed_m_s,
            );
            assert_eq!(
                token_after(line, "dwell_ticks").parse::<u32>(),
                Ok(hold.dwell_ticks),
                "{tier_name}: holds {index} dwell_ticks"
            );
        }

        assert_bits(
            "initial_impulse_budget_n_s",
            token_after(
                the_line(section, "initial_impulse_budget_n_s "),
                "initial_impulse_budget_n_s",
            ),
            brief.initial_impulse_budget_n_s,
        );
        let orbital = if brief.orbital_dynamics {
            "orbital_dynamics yes"
        } else {
            "orbital_dynamics no"
        };
        assert_eq!(
            the_line(section, "orbital_dynamics "),
            orbital,
            "{tier_name}: orbital_dynamics"
        );
        assert_bits(
            "orbit_mean_motion_rad_s",
            token_after(
                the_line(section, "orbit_mean_motion_rad_s "),
                "orbit_mean_motion_rad_s",
            ),
            brief.orbit_mean_motion_rad_s,
        );

        let precision_line = the_line(section, "display_precision ");
        let p = &brief.display_precision;
        assert_bits(
            "pos_m_quantum",
            token_after(precision_line, "pos_m_quantum"),
            p.pos_m_quantum,
        );
        assert_bits(
            "vel_m_s_quantum",
            token_after(precision_line, "vel_m_s_quantum"),
            p.vel_m_s_quantum,
        );
        assert_bits(
            "angle_deg_quantum",
            token_after(precision_line, "angle_deg_quantum"),
            p.angle_deg_quantum,
        );
        assert_bits(
            "rate_deg_s_quantum",
            token_after(precision_line, "rate_deg_s_quantum"),
            p.rate_deg_s_quantum,
        );
        assert_bits(
            "unit_vec_quantum",
            token_after(precision_line, "unit_vec_quantum"),
            p.unit_vec_quantum,
        );
        assert_bits(
            "impulse_n_s_quantum",
            token_after(precision_line, "impulse_n_s_quantum"),
            p.impulse_n_s_quantum,
        );
    }
}

#[test]
fn the_thruster_lines_hold_the_nominal_values_with_force_and_torque_recomputed() {
    for tier in ALL_TIERS {
        let brief = *Episode::new(tier, 0).brief();
        let rendered_lines = render(&brief, ActionEncoding::Ticks);
        let lines = lines_of(&rendered_lines);
        let start = header_at(&lines, "thrusters") + 1;
        let thrusters = &lines[start..start + 16];
        for (jet, line) in thrusters.iter().enumerate() {
            let t: Vec<&str> = line.split(' ').collect();
            assert_eq!(t.len(), 20, "{tier:?} jet {jet}: token count");
            assert_eq!(t[0], "thruster");
            assert_eq!(t[1], jet.to_string().as_str());
            assert_eq!(t[2], "position_m");
            assert_eq!(t[6], "direction");
            assert_eq!(t[10], "thrust_n");
            assert_eq!(t[12], "force_n");
            assert_eq!(t[16], "torque_nm");

            let thruster = &brief.nominal_thrusters[jet];
            let p = thruster.position;
            let d = thruster.direction;
            let thrust = thruster.force;
            let force = [thrust * d[0], thrust * d[1], thrust * d[2]];
            let torque = cross(p, force);

            assert_bits("thrust_n", t[11], thrust);
            for (axis, value) in p.iter().enumerate() {
                assert_bits("position_m", t[3 + axis], *value);
            }
            for (axis, value) in d.iter().enumerate() {
                assert_bits("direction", t[7 + axis], *value);
            }
            for (axis, value) in force.iter().enumerate() {
                assert_bits("force_n", t[13 + axis], *value);
            }
            for (axis, value) in torque.iter().enumerate() {
                assert_bits("torque_nm", t[17 + axis], *value);
            }
        }
    }
}

#[test]
fn the_frames_section_names_each_display_quantity_in_order() {
    let brief = *Episode::new(ALL_TIERS[0], 0).brief();
    let rendered_lines = render(&brief, ActionEncoding::Ticks);
    let lines = lines_of(&rendered_lines);
    let start = header_at(&lines, "frames") + 1;
    let frames = &lines[start..start + FRAME_PREFIXES.len()];
    for (line, prefix) in frames.iter().zip(FRAME_PREFIXES) {
        assert!(
            line.starts_with(prefix),
            "frames line {line:?} does not start with {prefix:?}"
        );
    }
    assert_eq!(
        lines[start + FRAME_PREFIXES.len()],
        "thrusters",
        "the frames section is followed by the thrusters header"
    );
}

#[test]
fn the_legend_names_every_allowed_word() {
    for tier in ALL_TIERS {
        let brief = *Episode::new(tier, 0).brief();
        let rendered_lines = render(&brief, ActionEncoding::Ticks);
        let lines = lines_of(&rendered_lines);
        let legend = lines[header_at(&lines, "legend") + 1];
        let words: Vec<&str> = legend
            .split([' ', '|', ';'])
            .filter(|word| !word.is_empty())
            .collect();
        for word in [
            "zone",
            "outer_approach",
            "keep_out_corridor",
            "near_field",
            "terminal",
            "holds",
            "done",
            "open",
            "alarm",
            "on",
            "off",
            "interrupt",
            "zone_changed_<zone>",
        ] {
            assert!(words.contains(&word), "{tier:?}: legend lacks {word:?}");
        }
        for word in INTERRUPT_WORDS {
            assert!(words.contains(word), "{tier:?}: legend lacks {word:?}");
        }
    }
}

#[test]
fn the_action_section_states_the_total_cap_and_the_ticks_encoding() {
    for tier in ALL_TIERS {
        let brief = *Episode::new(tier, 0).brief();
        let rendered_lines = render(&brief, ActionEncoding::Ticks);
        let lines = lines_of(&rendered_lines);
        let action = header_at(&lines, "action");
        assert_eq!(action, 67, "{tier:?}: action header index");
        assert!(
            lines[action + 1].starts_with("grammar coast <ticks> | fire <jet>:<ticks>"),
            "{tier:?}: grammar line"
        );
        let total = format!(
            "total is the longest pulse plus the coast, at most {} ticks",
            brief.max_turn_ticks
        );
        assert_eq!(lines[action + 5], total.as_str(), "{tier:?}: total line");
        assert_eq!(lines[action + 6], "encoding ticks", "{tier:?}: encoding");
        let pulse = format!(
            "pulse at least {} ticks, or not written",
            brief.min_pulse_ticks
        );
        assert_eq!(lines[action + 7], pulse.as_str(), "{tier:?}: pulse line");
        assert_eq!(
            lines[action + 8],
            "coast any count from 0 ticks",
            "{tier:?}: coast line"
        );
        assert_eq!(lines.len(), action + 9, "{tier:?}: the action section ends");
    }
}

#[test]
fn the_ladder16_encoding_lists_the_ladder_values() {
    let brief = *Episode::new(ALL_TIERS[0], 0).brief();
    let rendered_lines = render(&brief, ActionEncoding::Ladder16);
    let lines = lines_of(&rendered_lines);
    let action = header_at(&lines, "action");
    assert_eq!(lines[action + 6], "encoding ladder16", "encoding line");
    assert_eq!(ON_LADDER16.len(), 16, "the pulse ladder has 16 values");
    assert_eq!(COAST_LADDER16.len(), 16, "the coast ladder has 16 values");
    let pulses: Vec<String> = ON_LADDER16.iter().map(|ticks| ticks.to_string()).collect();
    let coasts: Vec<String> = COAST_LADDER16
        .iter()
        .map(|ticks| ticks.to_string())
        .collect();
    let pulse_line = format!("pulse one of {} ticks, or not written", pulses.join(" "));
    let coast_line = format!("coast one of {} ticks", coasts.join(" "));
    assert_eq!(lines[action + 7], pulse_line.as_str(), "pulse line");
    assert_eq!(lines[action + 8], coast_line.as_str(), "coast line");
    assert_eq!(lines.len(), action + 9, "the action section ends");
}

#[test]
fn the_two_encodings_differ_only_in_their_encoding_lines() {
    for tier in ALL_TIERS {
        let brief = *Episode::new(tier, 0).brief();
        let rendered_ticks = render(&brief, ActionEncoding::Ticks);
        let ticks = lines_of(&rendered_ticks);
        let rendered_ladder = render(&brief, ActionEncoding::Ladder16);
        let ladder = lines_of(&rendered_ladder);
        assert_eq!(
            ticks.len(),
            ladder.len(),
            "{tier:?}: the same number of lines"
        );
        let encoding_at = header_at(&ticks, "action") + 6;
        assert_eq!(
            &ticks[..encoding_at],
            &ladder[..encoding_at],
            "{tier:?}: every line before the encoding is the same"
        );
        assert_ne!(
            &ticks[encoding_at..],
            &ladder[encoding_at..],
            "{tier:?}: the encoding lines differ"
        );
        assert_eq!(ticks.len(), encoding_at + 3, "{tier:?}: encoding lines");
    }
}

#[test]
fn the_text_depends_only_on_the_public_brief() {
    let mut texts = Vec::new();
    for tier in ALL_TIERS {
        let first = *Episode::new(tier, 0).brief();
        let first_text = render(&first, ActionEncoding::Ticks);
        let mut equal_briefs = 0usize;
        for seed in 1..=5u64 {
            let other = *Episode::new(tier, seed).brief();
            if other == first {
                equal_briefs += 1;
                assert_eq!(
                    render(&other, ActionEncoding::Ticks),
                    first_text,
                    "{tier:?} seed {seed}: equal briefs gave different text"
                );
            }
        }
        println!("{tier:?}: seeds 1..=5 with the same PublicBrief as seed 0: {equal_briefs} of 5");
        texts.push(first_text);
    }
    for i in 0..texts.len() {
        for j in i + 1..texts.len() {
            assert_ne!(
                texts[i],
                texts[j],
                "tiers {} and {} give different text",
                i + 1,
                j + 1
            );
        }
    }
}

#[test]
fn a_sink_that_refuses_a_write_makes_the_render_fail() {
    let brief = *Episode::new(ALL_TIERS[0], 0).brief();
    let mut refuse = RefuseEveryWrite;
    assert_eq!(
        render_brief(&brief, ActionEncoding::Ticks, &mut refuse),
        Err(core::fmt::Error)
    );
    let mut partial = RefuseAfter { left: 50 };
    assert_eq!(
        render_brief(&brief, ActionEncoding::Ladder16, &mut partial),
        Err(core::fmt::Error)
    );
}
