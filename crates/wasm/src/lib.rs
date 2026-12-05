//! WebAssembly exports and shared helpers for SpaceBench determinism gates.
//!
//! The module imports nothing, so Node can load it with an empty import
//! object. The `native_hash` binary in `src/bin` shares the exact same core
//! and Dock helpers on the native target.

use spacebench_dock::events::{FailureReason, InterruptReason, TerminalOutcome, Zone};
use spacebench_dock::frames::{quat_to_euler_321, relative_ring_kinematics};
use spacebench_dock::orbit::target_pose;
use spacebench_dock::replay::{EpisodeHashes, replay_commands};
use spacebench_dock::{
    ClassicalPilot, Command, CommandError, Episode, IdssRevFRule, Pilot, Tier, TurnReport,
};
use spacebench_text::{ActionEncoding, parse_action, render_brief, render_display};
use std::sync::Mutex;

/// Fixed value that both builds return from [`spacebench_abi_probe`].
///
/// Matching it on native and in WebAssembly shows that the 64-bit return path
/// works on both targets before any physics runs.
pub const ABI_PROBE: u64 = 0xfedc_ba98_7654_3210;

/// Summary of one closed-loop or replayed Dock episode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockRunSummary {
    /// Canonical episode hashes across all five streams.
    pub hashes: EpisodeHashes,
    /// Encoded terminal outcome (`0` = none, `1` = Docked, `2..=6` = failure reasons).
    pub outcome_code: u64,
    /// Bitmask of completed hold points (`bit i` = hold `i`, `0b111 = 7` for all three).
    pub holds_mask: u64,
    /// Count of safety violations recorded during the episode.
    pub safety_violations: u64,
    /// Total simulated physics ticks elapsed.
    pub elapsed_ticks: u64,
    /// Total pilot turns accepted.
    pub turns_taken: u64,
    /// Recorded action log (empty for replayed episodes unless populated).
    pub log: Vec<Command>,
}

struct ReplaySession {
    episode: Option<Episode<IdssRevFRule>>,
    staged: Command,
}

static LAST_RESULT: Mutex<Option<DockRunSummary>> = Mutex::new(None);
static REPLAY_SESSION: Mutex<ReplaySession> = Mutex::new(ReplaySession {
    episode: None,
    staged: Command {
        on_ticks: [0; 16],
        coast_ticks: 0,
    },
});

/// Converts a 1-based tier number (`1..=6`) into [`Tier`].
pub fn tier_from_u32(tier: u32) -> Option<Tier> {
    match tier {
        1 => Some(Tier::Tier1),
        2 => Some(Tier::Tier2),
        3 => Some(Tier::Tier3),
        4 => Some(Tier::Tier4),
        5 => Some(Tier::Tier5),
        6 => Some(Tier::Tier6),
        _ => None,
    }
}

/// Encodes [`Option<TerminalOutcome>`] as a stable integer tag across the ABI.
pub fn encode_outcome(outcome: Option<TerminalOutcome>) -> u64 {
    match outcome {
        None => 0,
        Some(TerminalOutcome::Docked) => 1,
        Some(TerminalOutcome::Failed(FailureReason::ContactOutOfLimits)) => 2,
        Some(TerminalOutcome::Failed(FailureReason::HullCollision)) => 3,
        Some(TerminalOutcome::Failed(FailureReason::CorridorBreach)) => 4,
        Some(TerminalOutcome::Failed(FailureReason::FuelExhausted)) => 5,
        Some(TerminalOutcome::Failed(FailureReason::Timeout)) => 6,
    }
}

/// Formats an encoded outcome tag as its canonical label.
pub fn outcome_label(code: u64) -> &'static str {
    match code {
        0 => "InProgress",
        1 => "Docked",
        2 => "Failed(ContactOutOfLimits)",
        3 => "Failed(HullCollision)",
        4 => "Failed(CorridorBreach)",
        5 => "Failed(FuelExhausted)",
        6 => "Failed(Timeout)",
        _ => "Unknown",
    }
}

/// Builds the canonical summary of `ep`, recording `log` as its action log.
pub fn summarize_episode(ep: &Episode<IdssRevFRule>, log: Vec<Command>) -> DockRunSummary {
    let m = ep.metrics();
    let mut holds_mask = 0_u64;
    for (i, &done) in m.holds_completed.iter().enumerate() {
        if done {
            holds_mask |= 1_u64 << i;
        }
    }
    DockRunSummary {
        hashes: ep.hashes(),
        outcome_code: encode_outcome(m.outcome),
        holds_mask,
        safety_violations: u64::from(m.safety_violations),
        elapsed_ticks: m.elapsed_ticks,
        turns_taken: u64::from(m.turns_taken),
        log,
    }
}

/// Runs a full closed-loop episode with [`ClassicalPilot`] and records the action log.
pub fn run_dock_closed_loop(tier: Tier, seed: u64) -> DockRunSummary {
    let mut ep = Episode::new(tier, seed);
    let brief = *ep.brief();
    let mut pilot = ClassicalPilot::new(&brief);
    let mut log = Vec::new();
    while ep.outcome().is_none() {
        let obs = ep.observe();
        let cmd = pilot.decide(&brief, &obs);
        log.push(cmd);
        // reason: ClassicalPilot always emits commands valid under brief timing limits.
        let _ = ep.step_turn(cmd).expect("pilot emitted invalid command");
    }
    summarize_episode(&ep, log)
}

/// Replays a recorded command log on a fresh episode for `(tier, seed)`.
pub fn run_dock_replay(
    tier: Tier,
    seed: u64,
    commands: &[Command],
) -> Result<DockRunSummary, CommandError> {
    let mut ep = Episode::new(tier, seed);
    let _ = replay_commands(&mut ep, commands)?;
    Ok(summarize_episode(&ep, Vec::new()))
}

/// Formats a [`DockRunSummary`] into the single-line canonical gate string.
pub fn format_dock_summary(s: &DockRunSummary) -> String {
    format!(
        "outcome={} holds={} violations={} ticks={} turns={} config={:016x} truth={:016x} display={:016x} command={:016x} outcome_hash={:016x}",
        outcome_label(s.outcome_code),
        s.holds_mask,
        s.safety_violations,
        s.elapsed_ticks,
        s.turns_taken,
        s.hashes.config_hash,
        s.hashes.truth_hash,
        s.hashes.display_hash,
        s.hashes.command_hash,
        s.hashes.outcome_hash,
    )
}

/// Runs the scripted flight for `seed` and `ticks` and returns its chained hash.
///
/// The run is defined by `spacebench_core::scripted_run`.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_scripted_run(seed: u32, ticks: u32) -> u64 {
    spacebench_core::scripted_run(seed, ticks)
}

/// Returns [`ABI_PROBE`]. The host calls it before any run to check the export path.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_abi_probe() -> u64 {
    ABI_PROBE
}

/// Runs a full closed-loop Dock flight with [`ClassicalPilot`] for `tier` (`1..=6`)
/// and `seed`, storing hashes, metadata, and the recorded action log for readout.
/// Returns `1` on success and `0` if `tier` is out of range.
// reason: fixed Wasm export symbol required by scripts/wasm_hash.mjs.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_dock_run(tier: u32, seed: u64) -> u32 {
    let Some(t) = tier_from_u32(tier) else {
        return 0;
    };
    let summary = run_dock_closed_loop(t, seed);
    // reason: single-threaded Wasm host never poisons LAST_RESULT.
    let mut slot = LAST_RESULT.lock().expect("last result lock");
    *slot = Some(summary);
    1
}

/// Reads one of the five canonical 64-bit hashes from the last Dock run or replay:
/// `0 = config`, `1 = truth`, `2 = display`, `3 = command`, `4 = outcome`.
// reason: fixed Wasm export symbol required by scripts/wasm_hash.mjs.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_dock_result_hash(index: u32) -> u64 {
    // reason: single-threaded Wasm host never poisons LAST_RESULT.
    let slot = LAST_RESULT.lock().expect("last result lock");
    let Some(res) = slot.as_ref() else {
        return 0;
    };
    match index {
        0 => res.hashes.config_hash,
        1 => res.hashes.truth_hash,
        2 => res.hashes.display_hash,
        3 => res.hashes.command_hash,
        4 => res.hashes.outcome_hash,
        _ => 0,
    }
}

/// Reads one metadata scalar from the last Dock run or replay:
/// `0 = outcome_code`, `1 = holds_mask`, `2 = safety_violations`,
/// `3 = elapsed_ticks`, `4 = turns_taken`, `5 = log_len`.
// reason: fixed Wasm export symbol required by scripts/wasm_hash.mjs.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_dock_result_meta(index: u32) -> u64 {
    // reason: single-threaded Wasm host never poisons LAST_RESULT.
    let slot = LAST_RESULT.lock().expect("last result lock");
    let Some(res) = slot.as_ref() else {
        return 0;
    };
    match index {
        0 => res.outcome_code,
        1 => res.holds_mask,
        2 => res.safety_violations,
        3 => res.elapsed_ticks,
        4 => res.turns_taken,
        5 => res.log.len() as u64,
        _ => 0,
    }
}

/// Reads field `field_idx` (`0..16` = `on_ticks[field_idx]`, `16` = `coast_ticks`)
/// from command `cmd_idx` in the last closed-loop Dock run's action log.
// reason: fixed Wasm export symbol required by scripts/wasm_hash.mjs.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_dock_log_word(cmd_idx: u32, field_idx: u32) -> u32 {
    // reason: single-threaded Wasm host never poisons LAST_RESULT.
    let slot = LAST_RESULT.lock().expect("last result lock");
    let Some(res) = slot.as_ref() else {
        return 0;
    };
    let Some(cmd) = res.log.get(cmd_idx as usize) else {
        return 0;
    };
    if (field_idx as usize) < 16 {
        cmd.on_ticks[field_idx as usize]
    } else if field_idx == 16 {
        cmd.coast_ticks
    } else {
        0
    }
}

/// Initializes a fresh pilot-free replay session for `(tier, seed)`.
/// Returns `1` on valid tier, `0` otherwise.
// reason: fixed Wasm export symbol required by scripts/wasm_hash.mjs.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_dock_replay_begin(tier: u32, seed: u64) -> u32 {
    let Some(t) = tier_from_u32(tier) else {
        return 0;
    };
    // reason: single-threaded Wasm host never poisons REPLAY_SESSION.
    let mut sess = REPLAY_SESSION.lock().expect("replay lock");
    sess.episode = Some(Episode::new(t, seed));
    sess.staged = Command::default();
    1
}

/// Stages `on_ticks[jet] = ticks` for the next replay command.
// reason: fixed Wasm export symbol required by scripts/wasm_hash.mjs.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_dock_replay_set_on(jet: u32, ticks: u32) {
    if (jet as usize) >= 16 {
        return;
    }
    // reason: single-threaded Wasm host never poisons REPLAY_SESSION.
    let mut sess = REPLAY_SESSION.lock().expect("replay lock");
    sess.staged.on_ticks[jet as usize] = ticks;
}

/// Executes the staged replay command with `coast_ticks` and resets the staged command.
/// Returns `1` if the command was accepted, `0` if invalid or no session is active.
// reason: fixed Wasm export symbol required by scripts/wasm_hash.mjs.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_dock_replay_step(coast_ticks: u32) -> u32 {
    // reason: single-threaded Wasm host never poisons REPLAY_SESSION.
    let mut sess = REPLAY_SESSION.lock().expect("replay lock");
    let mut cmd = sess.staged;
    cmd.coast_ticks = coast_ticks;
    sess.staged = Command::default();
    let Some(ep) = sess.episode.as_mut() else {
        return 0;
    };
    u32::from(ep.step_turn(cmd).is_ok())
}

/// Finalizes the active replay session and stores its summary in `LAST_RESULT`.
/// Returns `1` if a session was active, `0` otherwise.
// reason: fixed Wasm export symbol required by scripts/wasm_hash.mjs.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_dock_replay_finish() -> u32 {
    // reason: single-threaded Wasm host never poisons REPLAY_SESSION.
    let mut sess = REPLAY_SESSION.lock().expect("replay lock");
    let Some(ep) = sess.episode.take() else {
        return 0;
    };
    let summary = summarize_episode(&ep, Vec::new());
    drop(sess);
    // reason: single-threaded Wasm host never poisons LAST_RESULT.
    let mut slot = LAST_RESULT.lock().expect("last result lock");
    *slot = Some(summary);
    1
}

/// Capacity in bytes of the action scratch buffer. The longest canonical Ticks action fits.
const TEXT_ACTION_CAP: usize = 256;

/// Capacity in bytes of the shared output buffer, sized above the brief and display texts.
const TEXT_OUT_CAP: usize = 16_384;

/// Text-driven episode, accepted action count, and last executed turn metadata for viewer readouts.
struct TextSession {
    episode: Episode<IdssRevFRule>,
    accepted: u64,
    last_cmd: Command,
    last_report: Option<TurnReport>,
}

/// Shared output buffer that the display and brief exports write into.
struct TextOut {
    bytes: [u8; TEXT_OUT_CAP],
}

/// Writes into a fixed byte slice. Once the slice is full, writes fail and the caller reports no text.
struct FixedWriter<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl core::fmt::Write for FixedWriter<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.len.checked_add(s.len()).ok_or(core::fmt::Error)?;
        let dst = self.buf.get_mut(self.len..end).ok_or(core::fmt::Error)?;
        dst.copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

static TEXT_SESSION: Mutex<Option<TextSession>> = Mutex::new(None);
static TEXT_ACTION: Mutex<[u8; TEXT_ACTION_CAP]> = Mutex::new([0; TEXT_ACTION_CAP]);
static TEXT_OUT: Mutex<TextOut> = Mutex::new(TextOut {
    bytes: [0; TEXT_OUT_CAP],
});

/// Runs `render` into the shared output buffer and returns the byte length it wrote.
///
/// Returns `0` when `render` reports failure, so the host reads no text.
fn write_text_out(render: impl FnOnce(&mut dyn core::fmt::Write) -> bool) -> u32 {
    // reason: single-threaded Wasm host never poisons TEXT_OUT.
    let mut out = TEXT_OUT.lock().expect("text out lock");
    let mut sink = FixedWriter {
        buf: &mut out.bytes[..],
        len: 0,
    };
    if !render(&mut sink) {
        return 0;
    }
    u32::try_from(sink.len).unwrap_or(0)
}

/// Starts a text-driven episode for `(tier, seed)`, replacing any text session.
///
/// Returns `1` on success and `0` if `tier` is out of range. The session drives the same
/// `Episode` as the FFI crate, so a flight typed as `Ticks` action text gives the same hashes as
/// the native path.
// reason: fixed Wasm export symbol required by the browser viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_text_begin(tier: u32, seed: u64) -> u32 {
    let Some(t) = tier_from_u32(tier) else {
        return 0;
    };
    // reason: single-threaded Wasm host never poisons TEXT_SESSION.
    let mut slot = TEXT_SESSION.lock().expect("text session lock");
    *slot = Some(TextSession {
        episode: Episode::new(t, seed),
        accepted: 0,
        last_cmd: Command::default(),
        last_report: None,
    });
    1
}

/// Pointer to the static scratch buffer the host writes one action into (`Ticks` text, no NUL).
///
/// The pointer does not move for the life of the module.
// reason: fixed Wasm export symbol required by the browser viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_text_action_ptr() -> *mut u8 {
    // reason: single-threaded Wasm host never poisons TEXT_ACTION.
    let mut scratch = TEXT_ACTION.lock().expect("text action lock");
    scratch.as_mut_ptr()
}

/// Capacity in bytes of the scratch buffer, at least `256`, which holds the longest canonical
/// action. A `len` above it is refused with `4`.
// reason: fixed Wasm export symbol required by the browser viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_text_action_cap() -> u32 {
    u32::try_from(TEXT_ACTION_CAP).unwrap_or(0)
}

fn step_text_session(len: u32, encoding: ActionEncoding) -> u32 {
    // reason: single-threaded Wasm host never poisons TEXT_SESSION.
    let mut slot = TEXT_SESSION.lock().expect("text session lock");
    let Some(sess) = slot.as_mut() else {
        return 1;
    };
    let len = usize::try_from(len).unwrap_or(usize::MAX);
    if len > TEXT_ACTION_CAP {
        return 4;
    }
    let mut action = [0_u8; TEXT_ACTION_CAP];
    {
        // reason: single-threaded Wasm host never poisons TEXT_ACTION.
        let scratch = TEXT_ACTION.lock().expect("text action lock");
        action[..len].copy_from_slice(&scratch[..len]);
    }
    let Ok(text) = core::str::from_utf8(&action[..len]) else {
        return 5;
    };
    let Ok(cmd) = parse_action(text, encoding) else {
        return 6;
    };
    let Ok(report) = sess.episode.step_turn(cmd) else {
        return 7;
    };
    sess.accepted += 1;
    sess.last_cmd = cmd;
    sess.last_report = Some(report);
    0
}

/// Parses and executes the first `len` bytes of the scratch buffer as one `Ticks` action.
///
/// Returns `0` on success. Otherwise returns the FFI status code negated (see `crates/ffi`):
/// `1` for no session (`SB_ERR_BAD_HANDLE`), `4` for `len` above the capacity
/// (`SB_ERR_BAD_ARGUMENT`), `5` for invalid UTF-8 (`SB_ERR_NOT_UTF8`), `6` for
/// `SB_ERR_ACTION_PARSE`, `7` for `SB_ERR_COMMAND`. A rejected action advances nothing. The
/// detail number of those two errors is not exported by this symbol set.
// reason: fixed Wasm export symbol required by the browser viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_text_step(len: u32) -> u32 {
    step_text_session(len, ActionEncoding::Ticks)
}

/// Parses and executes the first `len` bytes of the scratch buffer using `encoding`
/// (`0` = `Ticks`, `1` = `Ladder16`). Returns `4` for an unknown encoding code.
// reason: fixed Wasm export symbol required by the browser replay viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_text_step_encoded(len: u32, encoding: u32) -> u32 {
    let enc = match encoding {
        0 => ActionEncoding::Ticks,
        1 => ActionEncoding::Ladder16,
        _ => return 4,
    };
    step_text_session(len, enc)
}

/// Renders the current display into the shared output buffer, at the brief's precision.
///
/// Returns the byte length, or `0` without a session. Overwrites the output buffer.
// reason: fixed Wasm export symbol required by the browser viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_text_display() -> u32 {
    // reason: single-threaded Wasm host never poisons TEXT_SESSION.
    let slot = TEXT_SESSION.lock().expect("text session lock");
    let Some(sess) = slot.as_ref() else {
        return 0;
    };
    let display = sess.episode.observe();
    let precision = &sess.episode.brief().display_precision;
    write_text_out(|sink| render_display(&display, precision, sink).is_ok())
}

/// Renders the brief into the shared output buffer, with the action grammar in `Ticks`.
///
/// Returns the byte length, or `0` without a session. Overwrites the output buffer.
// reason: fixed Wasm export symbol required by the browser viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_text_brief() -> u32 {
    // reason: single-threaded Wasm host never poisons TEXT_SESSION.
    let slot = TEXT_SESSION.lock().expect("text session lock");
    let Some(sess) = slot.as_ref() else {
        return 0;
    };
    let brief = sess.episode.brief();
    write_text_out(|sink| render_brief(brief, ActionEncoding::Ticks, sink).is_ok())
}

/// Pointer to the shared output buffer that `spacebench_text_display` and
/// `spacebench_text_brief` write into.
///
/// Read the byte length those calls return. The text has no NUL terminator.
// reason: fixed Wasm export symbol required by the browser viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_text_out_ptr() -> *const u8 {
    // reason: single-threaded Wasm host never poisons TEXT_OUT.
    let out = TEXT_OUT.lock().expect("text out lock");
    out.bytes.as_ptr()
}

/// Hash `index` (`0` config .. `4` outcome) of the text-driven episode.
///
/// Returns `0` for any other index or without a session.
// reason: fixed Wasm export symbol required by the browser viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_text_hash(index: u32) -> u64 {
    // reason: single-threaded Wasm host never poisons TEXT_SESSION.
    let slot = TEXT_SESSION.lock().expect("text session lock");
    let Some(sess) = slot.as_ref() else {
        return 0;
    };
    let h = sess.episode.hashes();
    match index {
        0 => h.config_hash,
        1 => h.truth_hash,
        2 => h.display_hash,
        3 => h.command_hash,
        4 => h.outcome_hash,
        _ => 0,
    }
}

/// Meta word `index` of the text-driven episode, same layout as `spacebench_dock_result_meta`.
///
/// `0` outcome_code .. `5` log_len, where log_len is the number of accepted actions. Returns
/// `0` for any other index or without a session.
// reason: fixed Wasm export symbol required by the browser viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_text_meta(index: u32) -> u64 {
    // reason: single-threaded Wasm host never poisons TEXT_SESSION.
    let slot = TEXT_SESSION.lock().expect("text session lock");
    let Some(sess) = slot.as_ref() else {
        return 0;
    };
    let s = summarize_episode(&sess.episode, Vec::new());
    match index {
        0 => s.outcome_code,
        1 => s.holds_mask,
        2 => s.safety_violations,
        3 => s.elapsed_ticks,
        4 => s.turns_taken,
        5 => sess.accepted,
        _ => 0,
    }
}

const RAD_TO_DEG: f64 = 180.0 / core::f64::consts::PI;

fn viewer_outcome_slug(outcome: Option<TerminalOutcome>) -> &'static str {
    match outcome {
        None => "in_flight",
        Some(TerminalOutcome::Docked) => "docked",
        Some(TerminalOutcome::Failed(FailureReason::ContactOutOfLimits)) => "contact_out_of_limits",
        Some(TerminalOutcome::Failed(FailureReason::HullCollision)) => "hull_collision",
        Some(TerminalOutcome::Failed(FailureReason::CorridorBreach)) => "corridor_breach",
        Some(TerminalOutcome::Failed(FailureReason::FuelExhausted)) => "fuel_exhausted",
        Some(TerminalOutcome::Failed(FailureReason::Timeout)) => "timeout",
    }
}

fn viewer_zone_slug(zone: Zone) -> &'static str {
    match zone {
        Zone::OuterApproach => "outer_approach",
        Zone::KeepOutCorridor => "keep_out_corridor",
        Zone::NearField => "near_field",
        Zone::Terminal => "terminal",
    }
}

fn viewer_interrupt_slug(reason: InterruptReason) -> &'static str {
    match reason {
        InterruptReason::Completed => "completed",
        InterruptReason::Terminal(TerminalOutcome::Docked) => "docked",
        InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::ContactOutOfLimits)) => {
            "failed_contact_out_of_limits"
        }
        InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::HullCollision)) => {
            "failed_hull_collision"
        }
        InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::CorridorBreach)) => {
            "failed_corridor_breach"
        }
        InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::FuelExhausted)) => {
            "failed_fuel_exhausted"
        }
        InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::Timeout)) => {
            "failed_timeout"
        }
        InterruptReason::HoldAcquired(0) => "hold_acquired_250m",
        InterruptReason::HoldAcquired(1) => "hold_acquired_30m",
        InterruptReason::HoldAcquired(2) => "hold_acquired_10m",
        InterruptReason::HoldAcquired(_) => "hold_acquired",
        InterruptReason::ZoneChanged(Zone::OuterApproach) => "zone_changed_outer_approach",
        InterruptReason::ZoneChanged(Zone::KeepOutCorridor) => "zone_changed_keep_out_corridor",
        InterruptReason::ZoneChanged(Zone::NearField) => "zone_changed_near_field",
        InterruptReason::ZoneChanged(Zone::Terminal) => "zone_changed_terminal",
        InterruptReason::ActuatorAlarm => "actuator_alarm",
        InterruptReason::LowImpulse => "low_impulse",
    }
}

fn write_f64_json(w: &mut dyn core::fmt::Write, v: f64) -> core::fmt::Result {
    if v.is_finite() {
        let clean = if v == 0.0 { 0.0 } else { v };
        write!(w, "{clean}")
    } else {
        w.write_str("0")
    }
}

fn write_f64_slice_json(w: &mut dyn core::fmt::Write, vals: &[f64]) -> core::fmt::Result {
    w.write_char('[')?;
    for (i, &v) in vals.iter().enumerate() {
        if i > 0 {
            w.write_char(',')?;
        }
        write_f64_json(w, v)?;
    }
    w.write_char(']')
}

fn write_u32_slice_json(w: &mut dyn core::fmt::Write, vals: &[u32]) -> core::fmt::Result {
    w.write_char('[')?;
    for (i, &v) in vals.iter().enumerate() {
        if i > 0 {
            w.write_char(',')?;
        }
        write!(w, "{v}")?;
    }
    w.write_char(']')
}

fn write_viewer_brief_json(
    ep: &Episode<IdssRevFRule>,
    w: &mut dyn core::fmt::Write,
) -> core::fmt::Result {
    let brief = ep.brief();
    let g = &brief.geometry;
    let sc = ep.scenario();
    write!(
        w,
        "{{\"tier\":{},\"idealised\":{},\"orbital_dynamics\":{},\"dt_s\":",
        brief.tier as u8, brief.idealised, sc.target_motion.orbital_dynamics
    )?;
    write_f64_json(w, brief.dt_s)?;
    write!(
        w,
        ",\"min_pulse_ticks\":{},\"max_turn_ticks\":{},\"max_episode_ticks\":{},\"initial_impulse_n_s\":",
        brief.min_pulse_ticks, brief.max_turn_ticks, brief.max_episode_ticks
    )?;
    write_f64_json(w, brief.initial_impulse_budget_n_s)?;
    w.write_str(",\"geometry\":{\"chaser_ring_body_m\":")?;
    write_f64_slice_json(w, &g.chaser_ring_body_m)?;
    w.write_str(",\"target_ring_in_d_m\":")?;
    write_f64_slice_json(w, &g.target_ring_in_d_m)?;
    w.write_str(",\"chaser_hull_radius_m\":")?;
    write_f64_json(w, g.chaser_hull_radius_m)?;
    w.write_str(",\"ring_capture_aperture_m\":")?;
    write_f64_json(w, g.ring_capture_aperture_m)?;
    w.write_str(",\"station_hull_radius_m\":")?;
    write_f64_json(w, g.station_hull_radius_m)?;
    w.write_str(",\"keep_out_sphere_radius_m\":")?;
    write_f64_json(w, g.keep_out_sphere_radius_m)?;
    w.write_str(",\"corridor_half_angle_rad\":")?;
    write_f64_json(w, g.corridor_half_angle_rad)?;
    w.write_str(",\"corridor_terminal_radius_m\":")?;
    write_f64_json(w, g.corridor_terminal_radius_m)?;
    w.write_str(",\"max_range_m\":")?;
    write_f64_json(w, g.max_range_m)?;
    w.write_str("},\"holds\":[")?;
    for (i, h) in brief.holds.iter().enumerate() {
        if i > 0 {
            w.write_char(',')?;
        }
        w.write_str("{\"range_m\":")?;
        write_f64_json(w, h.range_m)?;
        w.write_str(",\"range_tol_m\":")?;
        write_f64_json(w, h.range_tol_m)?;
        w.write_str(",\"max_lateral_offset_m\":")?;
        write_f64_json(w, h.max_lateral_offset_m)?;
        w.write_str(",\"max_speed_m_s\":")?;
        write_f64_json(w, h.max_speed_m_s)?;
        write!(w, ",\"dwell_ticks\":{}}}", h.dwell_ticks)?;
    }
    w.write_str("],\"thrusters\":[")?;
    for (i, th) in brief.nominal_thrusters.iter().enumerate() {
        if i > 0 {
            w.write_char(',')?;
        }
        w.write_str("{\"pos\":")?;
        write_f64_slice_json(w, &th.position)?;
        w.write_str(",\"dir\":")?;
        write_f64_slice_json(w, &th.direction)?;
        w.write_str(",\"force\":")?;
        write_f64_json(w, th.force)?;
        w.write_char('}')?;
    }
    w.write_str("]}")
}

fn write_viewer_frame_json(
    sess: &TextSession,
    w: &mut dyn core::fmt::Write,
) -> core::fmt::Result {
    let ep = &sess.episode;
    let truth = ep.truth();
    let brief = ep.brief();
    let state = &truth.state;
    let target = target_pose(&ep.scenario().target_motion, state.tick, 0.0, brief.dt_s);
    let kin = relative_ring_kinematics(
        state,
        &brief.geometry.chaser_ring_body_m,
        &target,
        &brief.geometry.target_ring_in_d_m,
    );
    let euler = quat_to_euler_321(&kin.q_rel_body_to_d);
    let display = ep.observe();
    let m = ep.metrics();
    let h = ep.hashes();
    let strict_success = matches!(m.outcome, Some(TerminalOutcome::Docked))
        && m.safety_violations == 0
        && m.holds_completed.iter().all(|&ok| ok);
    let (elapsed_turn_ticks, interrupt_str) = match &sess.last_report {
        Some(rep) => (rep.elapsed_turn_ticks, viewer_interrupt_slug(rep.interrupt)),
        None => (0, "none"),
    };

    write!(
        w,
        "{{\"turn\":{},\"tick\":{},\"elapsed_turn_ticks\":{},\"interrupt\":\"{}\",\"chaser\":{{\"pos_i\":",
        truth.turns_taken, state.tick, elapsed_turn_ticks, interrupt_str
    )?;
    write_f64_slice_json(w, &state.position)?;
    w.write_str(",\"quat_i\":")?;
    write_f64_slice_json(w, &state.attitude)?;
    w.write_str(",\"vel_i\":")?;
    write_f64_slice_json(w, &state.velocity)?;
    w.write_str(",\"ang_vel_b\":")?;
    write_f64_slice_json(w, &state.angular_velocity)?;
    w.write_str("},\"target\":{\"pos_i\":")?;
    write_f64_slice_json(w, &target.position_i)?;
    w.write_str(",\"quat_d_to_i\":")?;
    write_f64_slice_json(w, &target.attitude_d_to_i)?;
    w.write_str(",\"omega_d_in_d\":")?;
    write_f64_slice_json(w, &target.omega_d_in_d)?;
    w.write_str("},\"ring\":{\"d_ring_d\":")?;
    write_f64_slice_json(w, &kin.d_ring_d)?;
    w.write_str(",\"u_ring_d\":")?;
    write_f64_slice_json(w, &kin.u_ring_d)?;
    w.write_str(",\"range_m\":")?;
    write_f64_json(w, -kin.d_ring_d[0])?;
    w.write_str(",\"lateral_m\":")?;
    write_f64_slice_json(w, &[kin.d_ring_d[1], kin.d_ring_d[2]])?;
    w.write_str(",\"closing_m_s\":")?;
    write_f64_json(w, kin.u_ring_d[0])?;
    w.write_str(",\"roll_deg\":")?;
    write_f64_json(w, euler.roll_rad * RAD_TO_DEG)?;
    w.write_str(",\"pitch_deg\":")?;
    write_f64_json(w, euler.pitch_rad * RAD_TO_DEG)?;
    w.write_str(",\"yaw_deg\":")?;
    write_f64_json(w, euler.yaw_rad * RAD_TO_DEG)?;
    w.write_str(",\"rel_rate_deg_s\":")?;
    write_f64_slice_json(
        w,
        &[
            kin.omega_rel_body[0] * RAD_TO_DEG,
            kin.omega_rel_body[1] * RAD_TO_DEG,
            kin.omega_rel_body[2] * RAD_TO_DEG,
        ],
    )?;
    write!(
        w,
        "}},\"display\":{{\"tick\":{},\"meas_tick\":{},\"idealised\":{},\"valid\":{},\"range_m\":",
        display.tick, display.measurement_tick, display.idealised, display.valid
    )?;
    write_f64_json(w, display.range_m)?;
    w.write_str(",\"lateral_m\":")?;
    write_f64_slice_json(w, &display.lateral_offset_d_m)?;
    w.write_str(",\"closing_m_s\":")?;
    write_f64_json(w, display.closing_speed_m_s)?;
    w.write_str(",\"lateral_vel_m_s\":")?;
    write_f64_slice_json(w, &display.lateral_velocity_d_m_s)?;
    w.write_str(",\"roll_deg\":")?;
    write_f64_json(w, display.roll_deg)?;
    w.write_str(",\"pitch_deg\":")?;
    write_f64_json(w, display.pitch_deg)?;
    w.write_str(",\"yaw_deg\":")?;
    write_f64_json(w, display.yaw_deg)?;
    w.write_str(",\"rel_rate_deg_s\":")?;
    write_f64_slice_json(w, &display.rel_rate_body_deg_s)?;
    w.write_str(",\"body_gyro_deg_s\":")?;
    write_f64_slice_json(w, &display.body_gyro_deg_s)?;
    w.write_str(",\"corridor_margin_m\":")?;
    write_f64_json(w, display.measured_corridor_margin_m)?;
    w.write_str(",\"remaining_impulse_n_s\":")?;
    write_f64_json(w, display.remaining_impulse_n_s)?;
    write!(
        w,
        ",\"zone\":\"{}\",\"actuator_alarm\":{}}},\"fuel\":{{\"initial_n_s\":",
        viewer_zone_slug(display.zone),
        display.actuator_alarm
    )?;
    write_f64_json(w, brief.initial_impulse_budget_n_s)?;
    w.write_str(",\"remaining_n_s\":")?;
    write_f64_json(w, truth.remaining_impulse_n_s)?;
    w.write_str(",\"total_n_s\":")?;
    write_f64_json(w, truth.total_impulse_n_s)?;
    w.write_str("},\"on_ticks\":")?;
    write_u32_slice_json(w, &sess.last_cmd.on_ticks)?;
    write!(
        w,
        ",\"coast_ticks\":{},\"outcome\":\"{}\",\"outcome_code\":{},\"strict_success\":{},\"safety_violations\":{},\"holds_completed\":[{},{},{}],\"hashes\":{{\"config\":\"{:016x}\",\"truth\":\"{:016x}\",\"display\":\"{:016x}\",\"command\":\"{:016x}\",\"outcome\":\"{:016x}\"}}",
        sess.last_cmd.coast_ticks,
        viewer_outcome_slug(m.outcome),
        encode_outcome(m.outcome),
        strict_success,
        m.safety_violations,
        m.holds_completed[0],
        m.holds_completed[1],
        m.holds_completed[2],
        h.config_hash,
        h.truth_hash,
        h.display_hash,
        h.command_hash,
        h.outcome_hash,
    )?;
    if let (Some(sample), Some(verdict)) = (m.contact_sample, m.contact_verdict) {
        w.write_str(",\"contact\":{\"closing_m_s\":")?;
        write_f64_json(w, sample.closing_speed_m_s)?;
        w.write_str(",\"ring_lat_speed_m_s\":")?;
        write_f64_json(w, sample.ring_lateral_speed_m_s)?;
        w.write_str(",\"cg_lat_speed_m_s\":")?;
        write_f64_json(w, sample.cg_lateral_speed_m_s)?;
        w.write_str(",\"lat_offset_m\":")?;
        write_f64_json(w, sample.ring_lateral_offset_m)?;
        w.write_str(",\"pitch_deg\":")?;
        write_f64_json(w, sample.pitch_deg)?;
        w.write_str(",\"yaw_deg\":")?;
        write_f64_json(w, sample.yaw_deg)?;
        w.write_str(",\"roll_deg\":")?;
        write_f64_json(w, sample.roll_deg)?;
        w.write_str(",\"pitch_rate_deg_s\":")?;
        write_f64_json(w, sample.pitch_rate_deg_s)?;
        w.write_str(",\"yaw_rate_deg_s\":")?;
        write_f64_json(w, sample.yaw_rate_deg_s)?;
        w.write_str(",\"roll_rate_deg_s\":")?;
        write_f64_json(w, sample.roll_rate_deg_s)?;
        write!(w, ",\"passed\":{},\"failed\":[", verdict.passed)?;
        let f = &verdict.failed;
        let checks = [
            (f.closing_too_slow, "closing_too_slow"),
            (f.closing_too_fast, "closing_too_fast"),
            (f.ring_lateral_speed, "ring_lateral_speed"),
            (f.cg_lateral_speed, "cg_lateral_speed"),
            (f.lateral_offset, "lateral_offset"),
            (f.pitch_yaw_angle, "pitch_yaw_angle"),
            (f.roll_angle, "roll_angle"),
            (f.pitch_yaw_rate, "pitch_yaw_rate"),
            (f.roll_rate, "roll_rate"),
        ];
        let mut first = true;
        for (failed, name) in checks {
            if failed {
                if !first {
                    w.write_char(',')?;
                }
                write!(w, "\"{name}\"")?;
                first = false;
            }
        }
        w.write_str("]}")?;
    } else {
        w.write_str(",\"contact\":null")?;
    }
    w.write_char('}')
}

/// Renders the active text session's static scenario geometry and brief metadata as JSON into the
/// shared output buffer (`spacebench_text_out_ptr`). Returns byte length, or `0` without a session.
// reason: fixed Wasm export symbol required by the browser replay viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_viewer_brief_json() -> u32 {
    // reason: single-threaded Wasm host never poisons TEXT_SESSION.
    let slot = TEXT_SESSION.lock().expect("text session lock");
    let Some(sess) = slot.as_ref() else {
        return 0;
    };
    write_text_out(|sink| write_viewer_brief_json(&sess.episode, sink).is_ok())
}

/// Renders the active text session's current 6-DOF pose, telemetry, fuel, thruster command,
/// contact verdict, and canonical hashes as JSON into `spacebench_text_out_ptr`.
/// Returns byte length, or `0` without a session.
// reason: fixed Wasm export symbol required by the browser replay viewer.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_viewer_frame_json() -> u32 {
    // reason: single-threaded Wasm host never poisons TEXT_SESSION.
    let slot = TEXT_SESSION.lock().expect("text session lock");
    let Some(sess) = slot.as_ref() else {
        return 0;
    };
    write_text_out(|sink| write_viewer_frame_json(sess, sink).is_ok())
}
