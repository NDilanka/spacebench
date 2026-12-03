//! Tests of `write_replay`: the pinned flights, the replay round trip, the per-turn truth and
//! display, the record layout of the crate documentation, and the refusal paths.
//!
//! The export crate has no JSON dependency and may not gain one, so the tests read the output
//! with the small parser below. It keeps every number as its source text, which lets the tests
//! check the number form and read each float back with `str::parse::<f64>`.

use spacebench_dock::frames::relative_ring_kinematics;
use spacebench_dock::orbit::target_pose;
use spacebench_dock::replay::replay_commands;
use spacebench_dock::{
    Command, CommandError, Episode, EpisodeHashes, PilotDisplay, Tier, CONTRACT_VERSION,
    REPLAY_VERSION,
};
use spacebench_export::{
    parse_command_log, write_replay, ExportError, ReplaySource, EXPORT_VERSION,
};
use spacebench_text::{
    parse_action, parse_display, render_action, render_display, ActionEncoding, TEXT_VERSION,
};
use std::fmt::Debug;

const ALL_TIERS: [Tier; 6] = [
    Tier::Tier1,
    Tier::Tier2,
    Tier::Tier3,
    Tier::Tier4,
    Tier::Tier5,
    Tier::Tier6,
];

/// The pinned classical flights on seed 0, one row per tier in order 1 to 6, as the order
/// states them: `(ticks, turns, [config, truth, display, command, outcome])`, hashes in hex.
const PINNED: [(u64, u64, [&str; 5]); 6] = [
    (
        85529,
        332,
        [
            "7f3a9208632078b5",
            "f8b75dc385d9d9e0",
            "99a1ad9c44fed90e",
            "c0c4d7890b4dc09a",
            "7998f479f37da269",
        ],
    ),
    (
        88764,
        347,
        [
            "14543565e542a8df",
            "bbd5555ee3aee67f",
            "283f4adc73773783",
            "bf0b55def95b7d12",
            "cac6759d411314e4",
        ],
    ),
    (
        89276,
        349,
        [
            "85121f646b69a479",
            "ed1d715a8dbbb40b",
            "fe9ca6c15401ee03",
            "763a5a6f01b91a56",
            "d83e19c13ae3d0cb",
        ],
    ),
    (
        87930,
        360,
        [
            "2e39aa2bafbcb172",
            "ccc1e44a26d068d8",
            "1b77036fb0013ca0",
            "fb16e91521c6c500",
            "bcd8f340537da331",
        ],
    ),
    (
        90876,
        358,
        [
            "eb5479a1c641c89c",
            "98be11f7ad49e4f8",
            "c52e09485a1e5207",
            "1b9560ac17d36613",
            "84db01d8ffed216f",
        ],
    ),
    (
        95373,
        415,
        [
            "a0609fb41265648d",
            "fef658d54898e6b3",
            "17abe8b625560741",
            "150595d26c2569e9",
            "0116e82ef7078dbd",
        ],
    ),
];

const HASH_NAMES: [&str; 5] = ["config", "truth", "display", "command", "outcome"];

// ---------------------------------------------------------------------------------------------
// A small JSON reader for the test only.
// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
enum Json {
    Bool(bool),
    Null,
    /// A number, kept as the text it was written as.
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

fn parse_json(text: &str) -> Result<Json, String> {
    let mut reader = Reader {
        bytes: text.as_bytes(),
        pos: 0,
    };
    let value = reader.value()?;
    if reader.pos != reader.bytes.len() {
        return Err(format!("trailing bytes at {}", reader.pos));
    }
    Ok(value)
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn eat(&mut self, byte: u8) -> Result<(), String> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected {} at byte {}", byte as char, self.pos))
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => self.word("true", Json::Bool(true)),
            Some(b'f') => self.word("false", Json::Bool(false)),
            Some(b'n') => self.word("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => Ok(self.number()),
            _ => Err(format!("unexpected byte at {}", self.pos)),
        }
    }

    fn word(&mut self, text: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.pos..].starts_with(text.as_bytes()) {
            self.pos += text.len();
            Ok(value)
        } else {
            Err(format!("bad literal at byte {}", self.pos))
        }
    }

    fn number(&mut self) -> Json {
        let start = self.pos;
        while matches!(
            self.peek(),
            Some(b'-' | b'+' | b'.' | b'0'..=b'9' | b'e' | b'E')
        ) {
            self.pos += 1;
        }
        Json::Num(String::from_utf8_lossy(&self.bytes[start..self.pos]).into_owned())
    }

    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let byte = self.peek().ok_or("unterminated string")?;
            self.pos += 1;
            match byte {
                b'"' => return String::from_utf8(out).map_err(|e| e.to_string()),
                b'\\' => {
                    let esc = self.peek().ok_or("unterminated escape")?;
                    self.pos += 1;
                    let ch = match esc {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let digits = self
                                .bytes
                                .get(self.pos..self.pos + 4)
                                .ok_or("short \\u escape")?;
                            let text = std::str::from_utf8(digits).map_err(|e| e.to_string())?;
                            let code =
                                u32::from_str_radix(text, 16).map_err(|e| e.to_string())?;
                            self.pos += 4;
                            char::from_u32(code)
                                .ok_or("surrogate escape not supported by this test reader")?
                        }
                        other => return Err(format!("unknown escape {}", other as char)),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                _ => out.push(byte),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.eat(b'[')?;
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err(format!("bad array at byte {}", self.pos)),
            }
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.eat(b'{')?;
        let mut entries = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(entries));
        }
        loop {
            let key = self.string()?;
            self.eat(b':')?;
            let value = self.value()?;
            entries.push((key, value));
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Obj(entries));
                }
                _ => return Err(format!("bad object at byte {}", self.pos)),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Accessors. They panic with a message when the shape is not the one the layout promises.
// ---------------------------------------------------------------------------------------------

fn must<T, E: Debug>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{what}: {error:?}"),
    }
}

/// Parses every line of an export. The output must be ASCII and end in a newline.
fn records(text: &str) -> Vec<Json> {
    assert!(text.is_ascii(), "the output is not ASCII");
    assert!(text.ends_with('\n'), "the output does not end in a newline");
    text.split_terminator('\n')
        .map(|line| must(parse_json(line), "a line is not valid JSON"))
        .collect()
}

fn fields(json: &Json) -> &[(String, Json)] {
    match json {
        Json::Obj(entries) => entries,
        other => panic!("expected an object, found {other:?}"),
    }
}

fn keys(json: &Json) -> Vec<&str> {
    fields(json).iter().map(|(key, _)| key.as_str()).collect()
}

fn opt<'a>(json: &'a Json, name: &str) -> Option<&'a Json> {
    fields(json)
        .iter()
        .find(|(key, _)| key.as_str() == name)
        .map(|(_, value)| value)
}

fn field<'a>(json: &'a Json, name: &str) -> &'a Json {
    match opt(json, name) {
        Some(value) => value,
        None => panic!("missing key {name}"),
    }
}

fn text_of(json: &Json) -> &str {
    match json {
        Json::Str(text) => text,
        other => panic!("expected a string, found {other:?}"),
    }
}

fn int_of(json: &Json) -> u64 {
    match json {
        Json::Num(raw) => {
            assert!(
                !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()),
                "not a plain integer: {raw}"
            );
            must(raw.parse::<u64>(), "integer")
        }
        other => panic!("expected an integer, found {other:?}"),
    }
}

fn bool_of(json: &Json) -> bool {
    match json {
        Json::Bool(value) => *value,
        other => panic!("expected a boolean, found {other:?}"),
    }
}

/// Reads a float from its source text. An exponent form fails the test.
fn float_of(json: &Json) -> f64 {
    match json {
        Json::Num(raw) => {
            assert!(!raw.contains(['e', 'E']), "exponent form in {raw}");
            let value = must(raw.parse::<f64>(), "float");
            assert!(value.is_finite(), "non-finite float {raw}");
            value
        }
        other => panic!("expected a float, found {other:?}"),
    }
}

fn floats_of(json: &Json) -> Vec<f64> {
    match json {
        Json::Arr(items) => items.iter().map(float_of).collect(),
        Json::Num(_) => vec![float_of(json)],
        other => panic!("expected a float list, found {other:?}"),
    }
}

fn ints_of(json: &Json) -> Vec<u64> {
    match json {
        Json::Arr(items) => items.iter().map(int_of).collect(),
        other => panic!("expected an integer list, found {other:?}"),
    }
}

/// Reads a hash string. It must be 16 lowercase hexadecimal digits.
fn hash_of(json: &Json) -> &str {
    let text = text_of(json);
    assert!(
        text.len() == 16 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "not 16 lowercase hex digits: {text}"
    );
    text
}

fn hex(hash: u64) -> String {
    format!("{hash:016x}")
}

/// Compares the bits of every float read from `json` with the bits of the values it was written
/// from.
fn assert_bits(json: &Json, expected: &[f64], what: &str) {
    let got = floats_of(json);
    assert_eq!(got.len(), expected.len(), "{what}: list length");
    for (read, wrote) in got.iter().zip(expected) {
        assert_eq!(
            read.to_bits(),
            wrote.to_bits(),
            "{what}: read {read:?}, wrote {wrote:?}"
        );
    }
}

fn header_keys(random: bool) -> Vec<&'static str> {
    let mut list = vec![
        "record",
        "export_version",
        "contract_version",
        "replay_version",
        "text_version",
        "tier",
        "seed",
        "config_hash",
        "source",
    ];
    if random {
        list.push("random_seed");
    }
    list.push("brief");
    list
}

fn turn_keys(with_action: bool) -> Vec<&'static str> {
    let mut list = vec!["record", "turn", "tick"];
    if with_action {
        list.push("action");
    }
    list.extend([
        "elapsed_turn_ticks",
        "interrupt",
        "display",
        "chaser",
        "ring_range_m",
        "ring_lateral_m",
        "target",
        "on_ticks",
        "remaining_impulse_n_s",
        "total_impulse_n_s",
        "hashes",
    ]);
    list
}

// ---------------------------------------------------------------------------------------------
// Checks shared by the tests.
// ---------------------------------------------------------------------------------------------

/// Writes a replay into memory and returns the text with the hashes that `write_replay` gave.
fn export(tier: Tier, seed: u64, source: ReplaySource<'_>) -> (String, EpisodeHashes) {
    let mut buf: Vec<u8> = Vec::new();
    let hashes = must(write_replay(tier, seed, source, &mut buf), "write_replay");
    (must(String::from_utf8(buf), "utf8"), hashes)
}

/// The commands of the `action` keys of a parsed export, parsed with `parse_action`.
fn commands_of(recs: &[Json]) -> Vec<Command> {
    recs.iter()
        .filter_map(|rec| opt(rec, "action"))
        .map(|action| must(parse_action(text_of(action), ActionEncoding::Ticks), "parse_action"))
        .collect()
}

fn expect_refusal(result: Result<EpisodeHashes, ExportError>) -> ExportError {
    match result {
        Err(error) => error,
        Ok(hashes) => panic!("expected a refusal, got hashes {hashes:?}"),
    }
}

fn check_hashes(json: &Json, expected: &EpisodeHashes) {
    assert_eq!(keys(json), HASH_NAMES);
    assert_eq!(hash_of(field(json, "config")), hex(expected.config_hash));
    assert_eq!(hash_of(field(json, "truth")), hex(expected.truth_hash));
    assert_eq!(hash_of(field(json, "display")), hex(expected.display_hash));
    assert_eq!(hash_of(field(json, "command")), hex(expected.command_hash));
    assert_eq!(hash_of(field(json, "outcome")), hex(expected.outcome_hash));
}

/// The display text parses to the display the pilot sees after the turn, and it renders back to
/// the same text.
fn check_display(json: &Json, shown: &PilotDisplay, ep: &Episode) {
    let text = text_of(json);
    let precision = &ep.brief().display_precision;
    let parsed = must(parse_display(text, precision), "parse_display");
    assert_eq!(&parsed, shown, "parsed display differs from the display shown");
    let mut again = String::new();
    must(render_display(&parsed, precision, &mut again), "render_display");
    assert_eq!(again, text, "display does not render back to its own text");
}

/// The true quantities of a turn record, computed with the referee's own functions on the
/// episode after that turn.
fn check_floats(rec: &Json, ep: &Episode) {
    let truth = ep.truth();
    let state = &truth.state;
    let brief = ep.brief();
    let target = target_pose(&ep.scenario().target_motion, state.tick, 0.0, brief.dt_s);
    let kin = relative_ring_kinematics(
        state,
        &brief.geometry.chaser_ring_body_m,
        &target,
        &brief.geometry.target_ring_in_d_m,
    );
    let chaser = field(rec, "chaser");
    assert_bits(field(chaser, "pos_i"), &state.position, "chaser pos_i");
    assert_bits(field(chaser, "quat_i"), &state.attitude, "chaser quat_i");
    assert_bits(field(chaser, "vel_i"), &state.velocity, "chaser vel_i");
    assert_bits(field(chaser, "ang_vel_b"), &state.angular_velocity, "chaser ang_vel_b");
    assert_bits(field(rec, "ring_range_m"), &[-kin.d_ring_d[0]], "ring_range_m");
    assert_bits(
        field(rec, "ring_lateral_m"),
        &[kin.d_ring_d[1], kin.d_ring_d[2]],
        "ring_lateral_m",
    );
    let pose = field(rec, "target");
    assert_bits(field(pose, "pos_i"), &target.position_i, "target pos_i");
    assert_bits(field(pose, "quat_d_to_i"), &target.attitude_d_to_i, "target quat_d_to_i");
    assert_bits(field(pose, "omega_d_in_d"), &target.omega_d_in_d, "target omega_d_in_d");
    assert_bits(
        field(rec, "remaining_impulse_n_s"),
        &[truth.remaining_impulse_n_s],
        "remaining_impulse_n_s",
    );
    assert_bits(
        field(rec, "total_impulse_n_s"),
        &[truth.total_impulse_n_s],
        "total_impulse_n_s",
    );
}

/// One turn record against the episode after that turn: tick, display, hashes and floats.
fn check_state(rec: &Json, ep: &Episode) {
    assert_eq!(int_of(field(rec, "tick")), ep.truth().state.tick, "tick");
    check_display(field(rec, "display"), &ep.observe(), ep);
    check_hashes(field(rec, "hashes"), &ep.hashes());
    check_floats(rec, ep);
}

/// Checks the layout of one export: record order, key order, value kinds and the footer.
fn check_layout(text: &str, tier: Tier, seed: u64, source: &str, random_seed: Option<u64>) {
    let recs = records(text);
    assert!(recs.len() >= 3, "{source}: too few records");

    let header = &recs[0];
    assert_eq!(keys(header), header_keys(random_seed.is_some()));
    assert_eq!(text_of(field(header, "record")), "header");
    assert_eq!(int_of(field(header, "export_version")), u64::from(EXPORT_VERSION));
    assert_eq!(int_of(field(header, "contract_version")), u64::from(CONTRACT_VERSION));
    assert_eq!(int_of(field(header, "replay_version")), u64::from(REPLAY_VERSION));
    assert_eq!(int_of(field(header, "text_version")), u64::from(TEXT_VERSION));
    assert_eq!(int_of(field(header, "tier")), tier as u64);
    assert_eq!(text_of(field(header, "seed")), seed.to_string());
    assert_eq!(hash_of(field(header, "config_hash")).len(), 16);
    assert_eq!(text_of(field(header, "source")), source);
    match random_seed {
        Some(pilot_seed) => assert_eq!(
            text_of(field(header, "random_seed")),
            pilot_seed.to_string()
        ),
        None => assert!(opt(header, "random_seed").is_none(), "random_seed only for random"),
    }
    assert!(!text_of(field(header, "brief")).is_empty());

    let footer = &recs[recs.len() - 1];
    assert_eq!(
        keys(footer),
        [
            "record",
            "outcome",
            "holds_completed",
            "safety_violations",
            "turns",
            "ticks",
            "total_impulse_n_s",
            "hashes",
        ]
    );
    assert_eq!(text_of(field(footer, "record")), "footer");
    let outcome = text_of(field(footer, "outcome"));
    assert!(
        [
            "in_flight",
            "docked",
            "contact_out_of_limits",
            "hull_collision",
            "corridor_breach",
            "fuel_exhausted",
            "timeout",
        ]
        .contains(&outcome),
        "unknown outcome {outcome}"
    );
    match field(footer, "holds_completed") {
        Json::Arr(items) => {
            assert_eq!(items.len(), 3, "three holds");
            for item in items {
                bool_of(item);
            }
        }
        other => panic!("holds_completed is not a list: {other:?}"),
    }
    int_of(field(footer, "safety_violations"));
    float_of(field(footer, "total_impulse_n_s"));

    let body = &recs[1..recs.len() - 1];
    for (index, rec) in body.iter().enumerate() {
        assert_eq!(text_of(field(rec, "record")), "turn");
        assert_eq!(int_of(field(rec, "turn")), index as u64, "turn numbers run 0, 1, 2");
        if index == 0 {
            assert_eq!(keys(rec), turn_keys(false), "turn 0 keys");
            assert!(opt(rec, "action").is_none(), "turn 0 has no action");
            assert_eq!(int_of(field(rec, "tick")), 0, "reset tick");
            assert_eq!(text_of(field(rec, "interrupt")), "none");
            assert_eq!(int_of(field(rec, "elapsed_turn_ticks")), 0);
            assert_eq!(ints_of(field(rec, "on_ticks")), vec![0u64; 16]);
        } else {
            assert_eq!(keys(rec), turn_keys(true), "turn keys");
            assert!(!text_of(field(rec, "action")).is_empty());
            assert_ne!(text_of(field(rec, "interrupt")), "none");
            assert_eq!(ints_of(field(rec, "on_ticks")).len(), 16);
        }
        int_of(field(rec, "tick"));
        int_of(field(rec, "elapsed_turn_ticks"));
        text_of(field(rec, "display"));
        float_of(field(rec, "ring_range_m"));
        assert_eq!(floats_of(field(rec, "ring_lateral_m")).len(), 2);
        float_of(field(rec, "remaining_impulse_n_s"));
        float_of(field(rec, "total_impulse_n_s"));

        let chaser = field(rec, "chaser");
        assert_eq!(keys(chaser), ["pos_i", "quat_i", "vel_i", "ang_vel_b"]);
        assert_eq!(floats_of(field(chaser, "pos_i")).len(), 3);
        assert_eq!(floats_of(field(chaser, "quat_i")).len(), 4);
        assert_eq!(floats_of(field(chaser, "vel_i")).len(), 3);
        assert_eq!(floats_of(field(chaser, "ang_vel_b")).len(), 3);

        let pose = field(rec, "target");
        assert_eq!(keys(pose), ["pos_i", "quat_d_to_i", "omega_d_in_d"]);
        assert_eq!(floats_of(field(pose, "pos_i")).len(), 3);
        assert_eq!(floats_of(field(pose, "quat_d_to_i")).len(), 4);
        assert_eq!(floats_of(field(pose, "omega_d_in_d")).len(), 3);

        let hashes = field(rec, "hashes");
        assert_eq!(keys(hashes), HASH_NAMES);
        for name in HASH_NAMES {
            hash_of(field(hashes, name));
        }
    }

    // The footer repeats the final state: its counts and hashes are those of the last turn.
    let last = &body[body.len() - 1];
    assert_eq!(int_of(field(footer, "turns")), int_of(field(last, "turn")));
    assert_eq!(int_of(field(footer, "ticks")), int_of(field(last, "tick")));
    for name in HASH_NAMES {
        assert_eq!(
            hash_of(field(field(footer, "hashes"), name)),
            hash_of(field(field(last, "hashes"), name)),
            "footer hash {name} differs from the last turn"
        );
    }
}

/// An output sink that always fails.
struct ClosedSink;

impl std::io::Write for ClosedSink {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("sink closed"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Tests.
// ---------------------------------------------------------------------------------------------

/// Test 1: the classical pilot on six tiers, seed 0. The footer hashes, turns and ticks equal the
/// pinned lines, and `write_replay` returns the same hashes.
#[test]
fn classical_flights_match_the_pinned_footers() {
    for (tier, (ticks, turns, pins)) in ALL_TIERS.into_iter().zip(PINNED) {
        let (text, hashes) = export(tier, 0, ReplaySource::Classical);
        let recs = records(&text);
        let footer = &recs[recs.len() - 1];
        assert_eq!(text_of(field(footer, "record")), "footer", "{tier:?}");
        assert_eq!(text_of(field(footer, "outcome")), "docked", "{tier:?}");
        assert_eq!(int_of(field(footer, "ticks")), ticks, "{tier:?} ticks");
        assert_eq!(int_of(field(footer, "turns")), turns, "{tier:?} turns");
        let footer_hashes = field(footer, "hashes");
        for (name, pin) in HASH_NAMES.iter().zip(pins) {
            assert_eq!(hash_of(field(footer_hashes, name)), pin, "{tier:?} footer {name}");
        }
        let returned = [
            hashes.config_hash,
            hashes.truth_hash,
            hashes.display_hash,
            hashes.command_hash,
            hashes.outcome_hash,
        ];
        for (value, pin) in returned.into_iter().zip(pins) {
            assert_eq!(hex(value), pin, "{tier:?} returned hash");
        }
    }
}

/// Test 2: the action strings of an export, fed back as a command log, give the same file apart
/// from the header's `source`. `replay_commands` gives the same five hashes.
#[test]
fn commands_round_trip_to_the_same_bytes() {
    for tier in ALL_TIERS {
        let (first, _) = export(tier, 0, ReplaySource::Classical);
        let recs = records(&first);
        let cmds = commands_of(&recs);
        assert_eq!(cmds.len(), recs.len() - 3, "{tier:?}: one action per accepted turn");

        let (second, second_hashes) = export(tier, 0, ReplaySource::Commands(&cmds));
        let expected = first.replacen("\"source\":\"classical\"", "\"source\":\"commands\"", 1);
        assert_eq!(second, expected, "{tier:?}: round trip differs beyond the header source");

        let mut ep = Episode::new(tier, 0);
        let replayed = must(replay_commands(&mut ep, &cmds), "replay_commands");
        assert_eq!(replayed, second_hashes, "{tier:?}: replay_commands hashes");
        check_hashes(field(&recs[recs.len() - 1], "hashes"), &replayed);
    }
}

/// Test 3: every turn record's hashes equal `Episode::hashes()` after that turn, every display
/// parses to the display the pilot sees, and every float reads back to the bits it was written
/// from. The reference is a fresh episode driven by the parsed action strings.
#[test]
fn every_turn_record_matches_the_referee() {
    for tier in ALL_TIERS {
        let (text, _) = export(tier, 0, ReplaySource::Classical);
        let recs = records(&text);
        let cmds = commands_of(&recs);
        let mut ep = Episode::new(tier, 0);

        let reset = &recs[1];
        assert_eq!(int_of(field(reset, "turn")), 0, "{tier:?}");
        check_state(reset, &ep);

        for (index, cmd) in cmds.iter().enumerate() {
            let report = must(ep.step_turn(*cmd), "step_turn");
            let rec = &recs[index + 2];
            assert_eq!(int_of(field(rec, "turn")), index as u64 + 1, "{tier:?}");
            assert_eq!(
                int_of(field(rec, "elapsed_turn_ticks")),
                u64::from(report.elapsed_turn_ticks),
                "{tier:?} turn {}",
                index + 1
            );
            let on_ticks: Vec<u64> = cmd.on_ticks.iter().map(|&t| u64::from(t)).collect();
            assert_eq!(ints_of(field(rec, "on_ticks")), on_ticks, "{tier:?} on_ticks");
            check_state(rec, &ep);
        }
    }
}

/// Test 4: layout. The classical source has no `random_seed`; the random source has one.
#[test]
fn layout_keys_order_and_value_kinds() {
    for tier in ALL_TIERS {
        let (text, _) = export(tier, 0, ReplaySource::Classical);
        check_layout(&text, tier, 0, "classical", None);
    }
    let (text, _) = export(Tier::Tier1, 5, ReplaySource::Random { seed: 99 });
    check_layout(&text, Tier::Tier1, 5, "random", Some(99));
}

/// Test 5a: commands that run out before the end give `in_flight`, with the footer written.
#[test]
fn commands_that_run_out_give_in_flight() {
    let cmds = [Command {
        on_ticks: [0; 16],
        coast_ticks: 10,
    }];
    let (text, _) = export(Tier::Tier1, 0, ReplaySource::Commands(&cmds));
    let recs = records(&text);
    assert_eq!(recs.len(), 4, "header, reset, one turn, footer");
    let turn = &recs[2];
    assert_eq!(int_of(field(turn, "turn")), 1);
    assert_eq!(int_of(field(turn, "elapsed_turn_ticks")), 10);
    let footer = &recs[3];
    assert_eq!(text_of(field(footer, "outcome")), "in_flight");
    assert_eq!(int_of(field(footer, "turns")), 1);
    assert_eq!(int_of(field(footer, "ticks")), 10);
}

/// Test 5b: a command after the end is refused with `EpisodeAlreadyEnded`, names the 1-based
/// attempted turn, and leaves no footer.
#[test]
fn command_after_the_end_is_refused_without_a_footer() {
    let (text, _) = export(Tier::Tier1, 0, ReplaySource::Classical);
    let recs = records(&text);
    let accepted = recs.len() - 3;
    let mut cmds = commands_of(&recs);
    cmds.push(Command {
        on_ticks: [0; 16],
        coast_ticks: 1,
    });
    let mut partial: Vec<u8> = Vec::new();
    let error = expect_refusal(write_replay(
        Tier::Tier1,
        0,
        ReplaySource::Commands(&cmds),
        &mut partial,
    ));
    assert_eq!(
        error,
        ExportError::Command {
            turn: accepted as u32 + 1,
            error: CommandError::EpisodeAlreadyEnded,
        }
    );
    let kept = records(&must(String::from_utf8(partial), "utf8"));
    assert_eq!(kept.len(), accepted + 2, "header, reset and the accepted turns only");
    assert!(
        kept.iter().all(|rec| text_of(field(rec, "record")) != "footer"),
        "no footer after a refused command"
    );
}

/// Test 5c: a refused command reports its 1-based attempted turn, and the records before it stay
/// in the output with no footer.
#[test]
fn refused_command_reports_its_attempted_turn() {
    let coast = Command {
        on_ticks: [0; 16],
        coast_ticks: 10,
    };
    let cmds = [coast, coast, Command::default()];
    let mut partial: Vec<u8> = Vec::new();
    let error = expect_refusal(write_replay(
        Tier::Tier1,
        0,
        ReplaySource::Commands(&cmds),
        &mut partial,
    ));
    assert_eq!(
        error,
        ExportError::Command {
            turn: 3,
            error: CommandError::ZeroDuration,
        }
    );
    let kept = records(&must(String::from_utf8(partial), "utf8"));
    assert_eq!(kept.len(), 4, "header, reset and two accepted turns");
    assert!(kept.iter().all(|rec| text_of(field(rec, "record")) != "footer"));
}

/// A sink that fails gives `ExportError::Io`.
#[test]
fn a_failing_sink_gives_io() {
    let error = expect_refusal(write_replay(
        Tier::Tier1,
        0,
        ReplaySource::Classical,
        &mut ClosedSink,
    ));
    assert_eq!(error, ExportError::Io);
}

/// The action strings of a real flight, joined into one log, parse to the commands that the
/// turn records were written from, and each command renders back to its own action string.
#[test]
fn parse_command_log_agrees_with_the_action_strings() {
    let (text, _) = export(Tier::Tier1, 0, ReplaySource::Classical);
    let recs = records(&text);
    let actions: Vec<&str> = recs
        .iter()
        .filter_map(|rec| opt(rec, "action"))
        .map(text_of)
        .collect();
    assert_eq!(actions.len(), recs.len() - 3, "one action per accepted turn");
    let mut log = String::new();
    for action in &actions {
        log.push_str(action);
        log.push('\n');
    }
    let from_log = must(parse_command_log(&log), "parse_command_log");
    assert_eq!(from_log, commands_of(&recs));
    for (action, cmd) in actions.iter().zip(&from_log) {
        let mut rendered = String::new();
        must(render_action(cmd, ActionEncoding::Ticks, &mut rendered), "render_action");
        assert_eq!(rendered.as_str(), *action, "an action string is the canonical rendering");
    }
}
