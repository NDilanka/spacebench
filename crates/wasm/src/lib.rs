//! WebAssembly exports and shared helpers for SpaceBench determinism gates.
//!
//! The module imports nothing, so Node can load it with an empty import
//! object. The `native_hash` binary in `src/bin` shares the exact same core
//! and Dock helpers on the native target.

use spacebench_dock::events::{FailureReason, TerminalOutcome};
use spacebench_dock::replay::{EpisodeHashes, replay_commands};
use spacebench_dock::{ClassicalPilot, Command, CommandError, Episode, IdssRevFRule, Pilot, Tier};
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

/// Text-driven episode and the count of actions it has accepted.
struct TextSession {
    episode: Episode<IdssRevFRule>,
    accepted: u64,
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
    let Ok(cmd) = parse_action(text, ActionEncoding::Ticks) else {
        return 6;
    };
    if sess.episode.step_turn(cmd).is_err() {
        return 7;
    }
    sess.accepted += 1;
    0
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
