//! Referee-owned episode execution, opaque truth state, turn stepping, and
//! raw metrics recording (`DESIGN.md` sections 4.3, 4.5, and 11).
//!
//! # Frozen Execution & Hashing Order
//!
//! - **Reset (tick 0):** validate scenario, initialize `EpisodeTruth` with
//!   active faults at tick 0, initial zone via [`crate::events::classify_zone`],
//!   and call [`crate::sensor::update_sensors`] at tick 0 (even if `observe()`
//!   is never called). Compute `config_hash` (including `rule.rule_id()`),
//!   chain `truth_hash` once with tick-0 post-sample truth, chain `display_hash`
//!   once with tick-0 display, and compute initial `outcome_hash`.
//! - **Per tick inside `step_turn` (`offset_tick = 0..total_ticks`):**
//!   1. Resolve `faults = active_faults_at(&scenario.faults, prev_state.tick)`,
//!      `requested_mask = requested_mask_at(&cmd, offset_tick)`,
//!      `actual_mask = apply_faults(requested_mask, &faults)`, and
//!      `tick_impulse = tick_impulse_n_s(&scenario.vehicle.thrusters, actual_mask, dt)`.
//!   2. **Fuel check:** if `tick_impulse > 0.0` and `remaining_impulse_n_s < tick_impulse`,
//!      no partial-tick thrust is applied and dynamics do not advance; set
//!      `outcome = Some(TerminalOutcome::Failed(FailureReason::FuelExhausted))`,
//!      update `truth_hash` for the terminal state, and end the turn immediately
//!      (`elapsed_turn_ticks` equals ticks completed before this tick). If
//!      `tick_impulse == 0.0`, a zero-fuel tick is a legal coast and does not fail.
//!   3. Deduct `remaining_impulse_n_s -= tick_impulse` (clamping tiny negative
//!      rounding only if exact equality left `-0.0`), add `total_impulse_n_s += tick_impulse`,
//!      and accumulate nominal expected angular-rate change strictly from
//!      `requested_mask` via [`crate::sensor::accumulate_expected_rate_change`].
//!   4. **Integrator selection:** compute body wrench from `actual_mask` and
//!      realized thrusters. When `!scenario.target_motion.orbital_dynamics`
//!      (Tiers 1–5), call [`spacebench_core::step`]. When `orbital_dynamics`
//!      is `true` (Tier 6), call [`spacebench_core::step_with_env`] with
//!      [`crate::orbit::cw_inertial_accel`].
//!   5. **Swept boundary check:** call [`crate::geometry::sweep_tick`] on
//!      `[prev_state, next_state]`. Geometric terminal outcomes beat `Timeout`:
//!      - `HullCollision`: set `Failed(HullCollision)`, increment `safety_violations`.
//!      - `CorridorBreach`: set `Failed(CorridorBreach)`, increment `safety_violations`.
//!      - `RingContact { fraction }`: evaluate [`crate::geometry::interpolate_state`]
//!        and [`crate::orbit::target_pose`] at `fraction`, compute
//!        [`crate::contact::sample_from_kinematics`], evaluate `rule.evaluate(&sample)`,
//!        save `contact_sample` and `contact_verdict`, and set `Docked` or
//!        `Failed(ContactOutOfLimits)` (incrementing `safety_violations` on failure).
//!   6. **Timeout check:** if no geometric terminal outcome occurred and
//!      `next_state.tick >= brief.max_episode_ticks`, set `Failed(Timeout)`.
//!   7. **Hold, zone, and sensor cadence update:** advance `update_holds`,
//!      classify new `zone`, check low-impulse threshold, and if
//!      `next_state.tick % brief.sensor_period_ticks as u64 == 0` call
//!      [`crate::sensor::update_sensors`].
//!   8. **Truth hash:** chain `truth_hash = hash_truth(truth_hash, &truth)` once
//!      per executed tick on the finalized post-tick `EpisodeTruth`.
//!   9. **Interrupt check:** if terminal, stop immediately. Otherwise, if the
//!      pulse phase has finished (`offset_tick + 1 >= pulse_end_tick`) and any
//!      one-shot advisory triggered during the pulse or this tick, stop with the
//!      highest-priority triggered advisory (`ActuatorAlarm > LowImpulse >
//!      HoldAcquired(lowest) > ZoneChanged`).
//! - **Turn end (accepted turn):** increment `turns_taken`, store `last_turn_ticks`
//!   and `last_interrupt`, assemble the turn-report [`PilotDisplay`] via
//!   [`crate::sensor::build_display`], chain `command_hash` once, chain
//!   `display_hash` once with the turn-report display, and refresh `outcome_hash`.
//! - **Purity:** [`Episode::observe(&self)`] is a pure read that never mutates
//!   truth, sensors, or hashes. Rejected commands return `Err(CommandError)`
//!   without mutating truth, sensors, or hashes.

use crate::actuation::{Command, CommandError};
use crate::contact::{ContactRule, ContactSample, ContactVerdict, IdssRevFRule};
use crate::events::{EventLatches, InterruptReason, TerminalOutcome};
use crate::fault::FaultState;
use crate::replay::EpisodeHashes;
use crate::scenario::{PublicBrief, Scenario, ScenarioError, Tier};
use crate::sensor::{PilotDisplay, SensorState};
use spacebench_core::State;

/// Raw episode metrics recorded for scoring and reporting.
/// Secondary 0 to 100 score weights are intentionally deferred past Build Step 2.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EpisodeMetrics {
    /// Total simulation ticks executed.
    pub elapsed_ticks: u64,
    /// Number of accepted pilot turns.
    pub turns_taken: u32,
    /// Total actual delivered impulse across all thrusters (N s).
    pub total_impulse_n_s: f64,
    /// Hold-point settled achievements for `[250 m, 30 m, 10 m]`.
    pub holds_completed: [bool; 3],
    /// Count of recorded safety violations (corridor/hull/contact-limit breaches).
    pub safety_violations: u32,
    /// True kinematic sample captured at first ring contact, if contact occurred.
    pub contact_sample: Option<ContactSample>,
    /// Verdict produced by the active [`ContactRule`], if contact occurred.
    pub contact_verdict: Option<ContactVerdict>,
    /// Terminal outcome once ended, or `None` while still in flight.
    pub outcome: Option<TerminalOutcome>,
}

/// Summary returned to the host after executing one accepted [`Command`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnReport {
    /// Number of simulation ticks actually executed before completion or interrupt.
    pub elapsed_turn_ticks: u32,
    /// Reason the turn stopped.
    pub interrupt: InterruptReason,
    /// Quantized [`PilotDisplay`] at the end of the turn.
    pub display: PilotDisplay,
    /// Terminal outcome if the episode ended during this turn.
    pub outcome: Option<TerminalOutcome>,
}

/// Complete referee-owned truth state hashed every tick.
/// Never exposed to [`crate::pilot::Pilot`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EpisodeTruth {
    /// True inertial chaser rigid-body state.
    pub state: State,
    /// Remaining impulse budget (N s).
    pub remaining_impulse_n_s: f64,
    /// Cumulative actual delivered impulse (N s).
    pub total_impulse_n_s: f64,
    /// Currently active physical actuator faults.
    pub faults: FaultState,
    /// Sensor RNG, cached observation, and causal navigation filter state.
    pub sensors: SensorState,
    /// One-shot hold and advisory event latches.
    pub latches: EventLatches,
    /// Number of accepted turns executed so far.
    pub turns_taken: u32,
    /// Count of recorded safety violations (corridor/hull/contact-limit breaches).
    pub safety_violations: u32,
    /// Ticks executed in the previous turn.
    pub last_turn_ticks: u32,
    /// Interrupt reason from the previous turn.
    pub last_interrupt: InterruptReason,
    /// Saved first-contact sample, if ring contact occurred.
    pub contact_sample: Option<ContactSample>,
    /// Saved contact verdict, if ring contact occurred.
    pub contact_verdict: Option<ContactVerdict>,
    /// Terminal outcome, if the episode has ended.
    pub outcome: Option<TerminalOutcome>,
}

/// Deterministic SpaceBench Dock episode parameterized by a replaceable
/// [`ContactRule`] (defaulting to [`IdssRevFRule`]).
///
/// The pilot information boundary is a **host guarantee**: keep `Episode`
/// (including its `Debug` representation, `metrics()`, and `hashes()`) on the
/// host/referee side and pass only `&PublicBrief` and `&PilotDisplay` to any
/// [`crate::pilot::Pilot`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Episode<R: ContactRule = IdssRevFRule> {
    scenario: Scenario,
    truth: EpisodeTruth,
    rule: R,
    hashes: EpisodeHashes,
}

impl Episode<IdssRevFRule> {
    /// Creates a new episode for `(tier, seed)` using [`IdssRevFRule`].
    pub fn new(tier: Tier, seed: u64) -> Self {
        let _ = (tier, seed);
        todo!("order 2.4: implement Episode::new")
    }
}

impl<R: ContactRule> Episode<R> {
    /// Validates `scenario` via [`crate::scenario::validate_scenario`] and
    /// creates a new episode with replaceable [`ContactRule`] `rule`.
    pub fn with_rule(scenario: Scenario, rule: R) -> Result<Self, ScenarioError> {
        let _ = (scenario, rule);
        todo!("order 2.4: implement Episode::with_rule")
    }

    /// Returns the public, non-privileged mission brief.
    pub fn brief(&self) -> &PublicBrief {
        let _ = (&self.scenario, &self.truth, &self.rule, &self.hashes);
        todo!("order 2.4: implement Episode::brief")
    }

    /// Pure read returning the quantized [`PilotDisplay`] at the current tick.
    /// Never advances sensor RNG, mutates state, or alters any hash regardless
    /// of how many times it is called.
    pub fn observe(&self) -> PilotDisplay {
        let _ = self;
        todo!("order 2.4: implement Episode::observe")
    }

    /// Validates and executes one pulse-and-coast [`Command`].
    ///
    /// Malformed commands return `Err(CommandError)` without advancing time,
    /// modifying truth, or generating fresh sensor draws.
    pub fn step_turn(&mut self, cmd: Command) -> Result<TurnReport, CommandError> {
        let _ = (self, cmd);
        todo!("order 2.4: implement Episode::step_turn")
    }

    /// Returns raw recorded metrics for the episode so far.
    pub fn metrics(&self) -> EpisodeMetrics {
        let _ = self;
        todo!("order 2.4: implement Episode::metrics")
    }

    /// Returns the running canonical hashes across config, truth, displays,
    /// commands, and outcome.
    pub fn hashes(&self) -> EpisodeHashes {
        let _ = self;
        todo!("order 2.4: implement Episode::hashes")
    }

    /// Returns the terminal outcome, or `None` if the episode is still active.
    pub fn outcome(&self) -> Option<TerminalOutcome> {
        let _ = self;
        todo!("order 2.4: implement Episode::outcome")
    }
}
