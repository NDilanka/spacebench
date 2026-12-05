use spacebench_dock::{
    ClassicalPilot, Command, CommandError, Episode, EpisodeHashes, FailureReason, Pilot,
    RandomPilot, TerminalOutcome, Tier, TurnReport, frames::relative_ring_kinematics,
    orbit::target_pose, scenario::ALL_TIERS,
};
use spacebench_export::{ExportError, ReplaySource, parse_command_log, write_replay};
use spacebench_text::{
    ActionEncoding::Ticks, ActionParseError, parse_action, render_brief, render_display,
};
use std::collections::BTreeMap;

// Small, dependency-free ASCII JSON reader. Keep number lexemes so floats, -0,
// unsigned integers, and strings can be checked without lossy conversions.
#[derive(Debug, PartialEq)]
enum Json<'a> {
    Object(BTreeMap<String, Json<'a>>),
    Array(Vec<Json<'a>>),
    String(String),
    Number(&'a str),
    Bool(bool),
}

struct Reader<'a>(&'a str);
impl<'a> Reader<'a> {
    fn take(&mut self, c: char) -> bool {
        self.0 = self.0.trim_start_matches([' ', '\t', '\r']);
        if let Some(rest) = self.0.strip_prefix(c) {
            self.0 = rest;
            true
        } else {
            false
        }
    }
    fn byte(&mut self) -> u8 {
        let b = self.0.as_bytes()[0];
        assert!(b.is_ascii());
        self.0 = &self.0[1..];
        b
    }
    fn string(&mut self) -> String {
        assert!(self.take('"'));
        let mut result = String::new();
        loop {
            let c = match self.byte() {
                b'"' => return result,
                b'\\' => match self.byte() {
                    b'"' => '"',
                    b'\\' => '\\',
                    b'/' => '/',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'b' => '\x08',
                    b'f' => '\x0c',
                    b'u' => {
                        // reason: a JSON unicode escape supplies exactly four hex digits.
                        let scalar =
                            u32::from_str_radix(&self.0[..4], 16).expect("four hex digits");
                        self.0 = &self.0[4..];
                        assert!(scalar <= 127, "replay content is ASCII");
                        // reason: ASCII code points are unicode scalars.
                        char::from_u32(scalar).expect("ASCII scalar")
                    }
                    b => panic!("invalid JSON escape {b:#x}"),
                },
                b @ 32..=126 => char::from(b),
                b => panic!("unescaped JSON string byte {b:#x}"),
            };
            result.push(c);
        }
    }
    fn value(&mut self) -> Json<'a> {
        if self.take('{') {
            let mut fields = BTreeMap::new();
            if !self.take('}') {
                loop {
                    let key = self.string();
                    assert!(self.take(':'));
                    assert!(fields.insert(key, self.value()).is_none(), "duplicate key");
                    if self.take('}') {
                        break;
                    }
                    assert!(self.take(','));
                }
            }
            Json::Object(fields)
        } else if self.take('[') {
            let mut items = Vec::new();
            if !self.take(']') {
                loop {
                    items.push(self.value());
                    if self.take(']') {
                        break;
                    }
                    assert!(self.take(','));
                }
            }
            Json::Array(items)
        } else if self.0.starts_with('"') {
            Json::String(self.string())
        } else if let Some(rest) = self.0.strip_prefix("true") {
            self.0 = rest;
            Json::Bool(true)
        } else if let Some(rest) = self.0.strip_prefix("false") {
            self.0 = rest;
            Json::Bool(false)
        } else {
            let n = self
                .0
                .bytes()
                .take_while(|b| b.is_ascii_digit() || b"-.".contains(b))
                .count();
            let (lexeme, tail) = self.0.split_at(n);
            let absolute = lexeme.strip_prefix('-').unwrap_or(lexeme);
            let whole = absolute
                .split_once('.')
                .map_or(absolute, |(whole, fraction)| {
                    assert!(!fraction.is_empty() && fraction.bytes().all(|b| b.is_ascii_digit()));
                    whole
                });
            assert!(
                whole == "0"
                    || (!whole.is_empty()
                        && !whole.starts_with('0')
                        && whole.bytes().all(|b| b.is_ascii_digit())),
                "{lexeme:?}"
            );
            self.0 = tail;
            Json::Number(lexeme)
        }
    }
}

fn records(bytes: &[u8]) -> Vec<Json<'_>> {
    assert!(bytes.is_ascii() && bytes.ends_with(b"\n"));
    // reason: ASCII is UTF-8.
    let text = std::str::from_utf8(bytes).expect("ASCII replay");
    text.split_terminator('\n')
        .map(|line| {
            let mut reader = Reader(line);
            let record = reader.value();
            assert!(reader.0.trim().is_empty(), "{:?}", reader.0);
            assert!(matches!(record, Json::Object(_)));
            record
        })
        .collect()
}

impl<'a> Json<'a> {
    fn object(&self) -> &BTreeMap<String, Self> {
        let Self::Object(v) = self else {
            panic!("expected JSON object, got {self:?}");
        };
        v
    }
    fn field(&self, key: &str) -> &Self {
        &self.object()[key]
    }
    fn string(&self) -> &str {
        let Self::String(v) = self else {
            panic!("expected JSON string, got {self:?}");
        };
        v
    }
    fn number(&self) -> &'a str {
        let Self::Number(v) = self else {
            panic!("expected JSON number, got {self:?}");
        };
        v
    }
    fn array(&self) -> &[Self] {
        let Self::Array(v) = self else {
            panic!("expected JSON array, got {self:?}");
        };
        v
    }
    fn unsigned(&self, n: u64) {
        assert_eq!(self.number(), n.to_string());
    }
    fn float(&self, f: f64) {
        // reason: the reader checked the JSON number's decimal syntax.
        assert_eq!(
            self.number().parse::<f64>().expect("float").to_bits(),
            f.to_bits()
        );
        assert!(f.is_finite());
        if f.to_bits() == (-0.0_f64).to_bits() {
            assert_eq!(self.number(), "-0");
        }
    }
    fn floats(&self, f: &[f64]) {
        let array = self.array();
        assert_eq!(array.len(), f.len());
        for (value, expected) in array.iter().zip(f) {
            value.float(*expected);
        }
    }
}

fn check_hash(json: &Json<'_>, h: u64) {
    let s = json.string();
    assert_eq!(s.len(), 16);
    assert!(
        s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    );
    assert_eq!(u64::from_str_radix(s, 16), Ok(h));
}

fn check_hashes(json: &Json<'_>, h: EpisodeHashes) {
    for (name, hash) in [
        ("config", h.config_hash),
        ("truth", h.truth_hash),
        ("display", h.display_hash),
        ("command", h.command_hash),
        ("outcome", h.outcome_hash),
    ] {
        check_hash(json.field(name), hash);
    }
}

fn check_turn(row: &Json<'_>, ep: &Episode, cmd: Option<Command>, report: Option<TurnReport>) {
    assert_eq!(row.field("record").string(), "turn");
    let truth = ep.truth();
    let state = truth.state;
    let brief = ep.brief();
    let target = target_pose(&ep.scenario().target_motion, state.tick, 0.0, brief.dt_s);
    let ring = relative_ring_kinematics(
        &state,
        &brief.geometry.chaser_ring_body_m,
        &target,
        &brief.geometry.target_ring_in_d_m,
    );
    row.field("turn")
        .unsigned(u64::from(ep.metrics().turns_taken));
    row.field("tick").unsigned(state.tick);
    row.field("elapsed_turn_ticks")
        .unsigned(u64::from(report.map_or(0, |r| r.elapsed_turn_ticks)));
    let obs = ep.observe();
    let mut display = String::new();
    assert_eq!(
        render_display(&obs, &brief.display_precision, &mut display),
        Ok(())
    );
    assert_eq!(row.field("display").string(), display);
    if let Some(cmd) = cmd {
        assert_eq!(parse_action(row.field("action").string(), Ticks), Ok(cmd));
        // reason: line 14 of this canonical display ends in the interrupt name.
        let name = display
            .lines()
            .nth(13)
            .and_then(|l| l.rsplit_once(' '))
            .expect("interrupt")
            .1;
        assert_eq!(row.field("interrupt").string(), name);
    } else {
        assert!(!row.object().contains_key("action"));
        assert_eq!(row.field("interrupt").string(), "none");
    }
    let ticks = row.field("on_ticks").array();
    assert_eq!(ticks.len(), 16);
    for (value, expected) in ticks.iter().zip(cmd.unwrap_or_default().on_ticks) {
        value.unsigned(u64::from(expected));
    }
    let chaser = row.field("chaser");
    chaser.field("pos_i").floats(&state.position);
    chaser.field("quat_i").floats(&state.attitude);
    chaser.field("vel_i").floats(&state.velocity);
    chaser.field("ang_vel_b").floats(&state.angular_velocity);
    row.field("ring_range_m").float(-ring.d_ring_d[0]);
    row.field("ring_lateral_m").floats(&ring.d_ring_d[1..]);
    let target_row = row.field("target");
    target_row.field("pos_i").floats(&target.position_i);
    target_row
        .field("quat_d_to_i")
        .floats(&target.attitude_d_to_i);
    target_row
        .field("omega_d_in_d")
        .floats(&target.omega_d_in_d);
    row.field("remaining_impulse_n_s")
        .float(truth.remaining_impulse_n_s);
    row.field("total_impulse_n_s")
        .float(truth.total_impulse_n_s);
    check_hashes(row.field("hashes"), ep.hashes());
}

fn footer_name(outcome: Option<TerminalOutcome>) -> &'static str {
    use FailureReason::*;
    match outcome {
        None => "in_flight",
        Some(TerminalOutcome::Docked) => "docked",
        Some(TerminalOutcome::Failed(ContactOutOfLimits)) => "contact_out_of_limits",
        Some(TerminalOutcome::Failed(HullCollision)) => "hull_collision",
        Some(TerminalOutcome::Failed(CorridorBreach)) => "corridor_breach",
        Some(TerminalOutcome::Failed(FuelExhausted)) => "fuel_exhausted",
        Some(TerminalOutcome::Failed(Timeout)) => "timeout",
    }
}

fn validate(
    tier: Tier,
    tier_number: u64,
    seed: u64,
    source: ReplaySource<'_>,
) -> (Episode, Vec<Command>) {
    let mut bytes = Vec::new();
    // reason: each fixture uses either a valid generated pilot or legal commands.
    let final_hashes = write_replay(tier, seed, source, &mut bytes).expect("write replay");
    let rows = records(&bytes);
    assert!(rows.len() >= 3);
    let mut ep = Episode::new(tier, seed);
    let header = &rows[0];
    assert_eq!(header.field("record").string(), "header");
    for vers in [
        "export_version",
        "contract_version",
        "replay_version",
        "text_version",
    ] {
        header.field(vers).unsigned(1);
    }
    header.field("tier").unsigned(tier_number);
    assert_eq!(header.field("seed").string(), seed.to_string());
    check_hash(header.field("config_hash"), ep.hashes().config_hash);
    let (name, random_seed) = match source {
        ReplaySource::Classical => ("classical", None),
        ReplaySource::Random { seed } => ("random", Some(seed)),
        ReplaySource::Commands(_) => ("commands", None),
    };
    assert_eq!(header.field("source").string(), name);
    assert_eq!(
        header
            .object()
            .get("random_seed")
            .map(Json::string)
            .map(str::to_owned),
        random_seed.map(|s| s.to_string())
    );
    let mut brief = String::new();
    assert_eq!(render_brief(ep.brief(), Ticks, &mut brief), Ok(()));
    assert_eq!(header.field("brief").string(), brief);
    check_turn(&rows[1], &ep, None, None);

    let mut classical = ClassicalPilot::new(ep.brief());
    let mut random = RandomPilot::new(random_seed.unwrap_or(0));
    let mut actions = Vec::new();
    for (i, row) in rows[2..rows.len() - 1].iter().enumerate() {
        let expected = match source {
            ReplaySource::Classical => classical.decide(ep.brief(), &ep.observe()),
            ReplaySource::Random { .. } => random.decide(ep.brief(), &ep.observe()),
            ReplaySource::Commands(cmds) => cmds[i],
        };
        // reason: an emitted replay action must be legal Ticks action text.
        let cmd = parse_action(row.field("action").string(), Ticks).expect("replay action");
        assert_eq!(cmd, expected);
        // reason: the preceding independently determined command is legal.
        let report = ep.step_turn(expected).expect("valid turn");
        check_turn(row, &ep, Some(expected), Some(report));
        actions.push(cmd);
    }
    let footer = &rows[rows.len() - 1];
    let m = ep.metrics();
    assert_eq!(footer.field("record").string(), "footer");
    assert_eq!(footer.field("outcome").string(), footer_name(m.outcome));
    assert_eq!(
        footer.field("holds_completed").array(),
        &m.holds_completed.map(Json::Bool)
    );
    footer
        .field("safety_violations")
        .unsigned(u64::from(m.safety_violations));
    footer.field("turns").unsigned(u64::from(m.turns_taken));
    footer.field("ticks").unsigned(m.elapsed_ticks);
    footer.field("total_impulse_n_s").float(m.total_impulse_n_s);
    check_hashes(footer.field("hashes"), ep.hashes());
    assert_eq!(ep.hashes(), final_hashes);
    match source {
        ReplaySource::Commands(cmds) => assert_eq!(actions, cmds),
        _ => assert!(ep.outcome().is_some()),
    }
    (ep, actions)
}

#[test]
fn command_log_counts_physical_lines_and_does_not_trim_before_comment_check() {
    let mut firing = Command {
        coast_ticks: 21,
        ..Command::default()
    };
    firing.on_ticks[15] = 7;
    assert_eq!(
        parse_command_log("\r\n# heading\r\n \t\r\n coast 5\r\nfire\t15:7 coast 21"),
        Ok(vec![
            Command {
                coast_ticks: 5,
                ..Command::default()
            },
            firing
        ])
    );
    for (input, line, error) in [
        (
            "# heading\n\ncoast 7\r\nfire 0:7:1\ncoast 0",
            4,
            ActionParseError::BadTicks,
        ),
        (
            "# heading\n \t# not a comment\n",
            2,
            ActionParseError::UnknownKeyword,
        ),
    ] {
        assert_eq!(
            parse_command_log(input),
            Err(ExportError::CommandLog { line, error })
        );
    }
}

#[test]
fn commands_source_early_footer_and_rejected_turn_leave_prior_records() {
    let command = Command {
        coast_ticks: 19,
        ..Command::default()
    };
    let (ep, _) = validate(Tier::Tier6, 6, u64::MAX, ReplaySource::Commands(&[command]));
    assert_eq!(ep.outcome(), None);
    let mut bytes = Vec::new();
    assert_eq!(
        write_replay(
            Tier::Tier6,
            u64::MAX,
            ReplaySource::Commands(&[command, Command::default()]),
            &mut bytes
        ),
        Err(ExportError::Command {
            turn: 2,
            error: CommandError::ZeroDuration
        })
    );
    let rows = records(&bytes);
    assert_eq!(
        rows.iter()
            .map(|row| row.field("record").string())
            .collect::<Vec<_>>(),
        ["header", "turn", "turn"]
    );
    check_hashes(rows[2].field("hashes"), ep.hashes());
    assert_eq!(
        write_replay(
            Tier::Tier1,
            0,
            ReplaySource::Commands(&[]),
            &mut std::io::sink()
        ),
        Ok(Episode::new(Tier::Tier1, 0).hashes())
    );
}

#[test]
fn random_source_roundtrips_full_record_layout_and_actions() {
    let (random, cmds) = validate(
        Tier::Tier1,
        1,
        7000,
        ReplaySource::Random { seed: u64::MAX },
    );
    let (replay, _) = validate(Tier::Tier1, 1, 7000, ReplaySource::Commands(&cmds));
    assert_eq!(replay.hashes(), random.hashes());
}

#[test]
#[ignore = "full per-record validation and cross-replay for six tiers exceed the debug budget"]
fn classical_replay_actions_refly_to_pinned_hashes_in_all_tiers() {
    let pins = [
        (
            85529,
            332,
            [
                0x7f3a9208632078b5,
                0xf8b75dc385d9d9e0,
                0x99a1ad9c44fed90e,
                0xc0c4d7890b4dc09a,
                0x7998f479f37da269,
            ],
        ),
        (
            88764,
            347,
            [
                0x14543565e542a8df,
                0xbbd5555ee3aee67f,
                0x283f4adc73773783,
                0xbf0b55def95b7d12,
                0xcac6759d411314e4,
            ],
        ),
        (
            89276,
            349,
            [
                0x85121f646b69a479,
                0xed1d715a8dbbb40b,
                0xfe9ca6c15401ee03,
                0x763a5a6f01b91a56,
                0xd83e19c13ae3d0cb,
            ],
        ),
        (
            87930,
            360,
            [
                0x2e39aa2bafbcb172,
                0xccc1e44a26d068d8,
                0x1b77036fb0013ca0,
                0xfb16e91521c6c500,
                0xbcd8f340537da331,
            ],
        ),
        (
            90876,
            358,
            [
                0xeb5479a1c641c89c,
                0x98be11f7ad49e4f8,
                0xc52e09485a1e5207,
                0x1b9560ac17d36613,
                0x84db01d8ffed216f,
            ],
        ),
        (
            95373,
            415,
            [
                0xa0609fb41265648d,
                0xfef658d54898e6b3,
                0x17abe8b625560741,
                0x150595d26c2569e9,
                0x0116e82ef7078dbd,
            ],
        ),
    ];
    for ((number, tier), (ticks, turns, hashes)) in (1..).zip(ALL_TIERS).zip(pins) {
        let (classical, actions) = validate(tier, number, 0, ReplaySource::Classical);
        let (replay, _) = validate(tier, number, 0, ReplaySource::Commands(&actions));
        assert_eq!(replay.hashes(), classical.hashes());
        assert_eq!(
            (replay.metrics().elapsed_ticks, replay.metrics().turns_taken),
            (ticks, turns)
        );
        let h = replay.hashes();
        assert_eq!(
            [
                h.config_hash,
                h.truth_hash,
                h.display_hash,
                h.command_hash,
                h.outcome_hash
            ],
            hashes
        );
        let mut too_many = actions;
        too_many.push(Command {
            coast_ticks: 1,
            ..Command::default()
        });
        assert_eq!(
            write_replay(
                tier,
                0,
                ReplaySource::Commands(&too_many),
                &mut std::io::sink()
            ),
            Err(ExportError::Command {
                turn: turns + 1,
                error: CommandError::EpisodeAlreadyEnded
            })
        );
    }
}
