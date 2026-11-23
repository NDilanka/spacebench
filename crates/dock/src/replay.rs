//! Canonical, versioned whole-episode hashing and pilot-free action-log replay
//! (`DESIGN.md` section 5).

use crate::actuation::{Command, CommandError};
use crate::contact::ContactRule;
use crate::episode::{Episode, EpisodeMetrics, EpisodeTruth};
use crate::events::InterruptReason;
use crate::scenario::Scenario;
use crate::sensor::PilotDisplay;

/// Separate running FNV-1a 64-bit hashes over every replay-relevant stream so
/// cross-target parity checks distinguish dynamics, display, command, and
/// outcome divergences.
///
/// Hash chaining contract (independent of `Episode::observe` call count):
/// - `config_hash`: computed once at reset over `CONTRACT_VERSION`,
///   `REPLAY_VERSION`, `rule.rule_id()`, and all immutable [`Scenario`] fields.
/// - `truth_hash`: chained once at reset (tick 0 post-sample), once at the
///   end of every executed tick inside [`Episode::step_turn`], and once on an
///   immediate terminal `FuelExhausted` preemption (when a tick cannot be
///   funded and dynamics do not advance).
/// - `display_hash`: chained once at reset (tick-0 display) and once per
///   accepted turn report in [`Episode::step_turn`]. Never updated by
///   `observe()` calls or rejected commands.
/// - `command_hash`: chained once per accepted turn in [`Episode::step_turn`].
/// - `outcome_hash`: computed from the current [`EpisodeMetrics`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EpisodeHashes {
    /// Hash of `CONTRACT_VERSION`, `REPLAY_VERSION`, `rule_id`, and immutable scenario configuration.
    pub config_hash: u64,
    /// Chained per-tick hash of future-affecting [`EpisodeTruth`].
    pub truth_hash: u64,
    /// Chained hash of tick-0 display and every accepted turn-report [`PilotDisplay`].
    pub display_hash: u64,
    /// Chained hash of every accepted [`Command`], elapsed turn ticks, and interrupt reason.
    pub command_hash: u64,
    /// Hash of current/final [`EpisodeMetrics`] and terminal outcome.
    pub outcome_hash: u64,
}

/// Computes the versioned configuration hash committed at episode reset,
/// binding `CONTRACT_VERSION`, `REPLAY_VERSION`, `rule_id`, and `scenario`.
pub fn hash_scenario_config(scenario: &Scenario, rule_id: u64) -> u64 {
    let _ = (scenario, rule_id);
    todo!("order 2.4: implement hash_scenario_config")
}

/// Chains one tick of [`EpisodeTruth`] into `hash`, delegating `truth.state`
/// to [`spacebench_core::hash_state`] and chaining all remaining
/// future-affecting truth fields with canonical `-0.0 -> +0.0`.
pub fn hash_truth(hash: u64, truth: &EpisodeTruth) -> u64 {
    let _ = (hash, truth);
    todo!("order 2.4: implement hash_truth")
}

/// Chains one [`PilotDisplay`] into `hash` using canonical IEEE-754 little-endian bytes.
pub fn hash_display(hash: u64, display: &PilotDisplay) -> u64 {
    let _ = (hash, display);
    todo!("order 2.4: implement hash_display")
}

/// Chains one executed [`Command`], actual elapsed turn ticks, and [`InterruptReason`] into `hash`.
pub fn hash_command(
    hash: u64,
    cmd: &Command,
    elapsed_ticks: u32,
    interrupt: InterruptReason,
) -> u64 {
    let _ = (hash, cmd, elapsed_ticks, interrupt);
    todo!("order 2.4: implement hash_command")
}

/// Computes the canonical hash of [`EpisodeMetrics`].
pub fn hash_outcome(metrics: &EpisodeMetrics) -> u64 {
    let _ = metrics;
    todo!("order 2.4: implement hash_outcome")
}

/// Re-simulates a recorded action log sequentially on `episode` via
/// [`Episode::step_turn`] without any pilot attached, returning the resulting
/// [`EpisodeHashes`].
///
/// Supports both full-episode replay (when passed a fresh `Episode` at tick 0)
/// and deterministic continuation from an in-flight `Episode`. Stops and
/// returns `Err(CommandError)` on the first invalid command.
pub fn replay_commands<R: ContactRule>(
    episode: &mut Episode<R>,
    commands: &[Command],
) -> Result<EpisodeHashes, CommandError> {
    let _ = (episode, commands);
    todo!("order 2.4: implement replay_commands")
}
