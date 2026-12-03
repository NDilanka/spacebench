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

use crate::actuation::{
    Command, CommandError, apply_faults, requested_mask_at, tick_impulse_n_s, validate_command,
};
use crate::contact::{
    ContactRule, ContactSample, ContactVerdict, IdssRevFRule, sample_from_kinematics,
};
use crate::events::{
    EventLatches, FailureReason, InterruptReason, PROVISIONAL_LOW_IMPULSE_FRACTION,
    TerminalOutcome, Zone, classify_zone, update_holds,
};
use crate::fault::{FaultState, active_faults_at};
use crate::frames::{relative_ring_kinematics, vec_norm, vec_sub};
use crate::geometry::{SweepHit, interpolate_state, sweep_tick};
use crate::orbit::{cw_inertial_accel, hill_frame, target_pose};
use crate::replay::{
    EpisodeHashes, hash_command, hash_display, hash_outcome, hash_scenario_config, hash_truth,
};
use crate::scenario::{
    PublicBrief, Scenario, ScenarioError, Tier, generate_scenario, validate_scenario,
};
use crate::sensor::{
    DisplayMetadata, PilotDisplay, SensorSampleInput, SensorState,
    accumulate_expected_rate_change, build_display, update_sensors,
};
use spacebench_core::{
    FNV_OFFSET, State, Vehicle, step, step_with_env, thruster_wrench,
};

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
        let scenario = generate_scenario(tier, seed);
        // reason: generate_scenario always constructs a scenario satisfying validate_scenario.
        Self::with_rule(scenario, IdssRevFRule).expect("generated scenario must be valid")
    }
}

impl<R: ContactRule> Episode<R> {
    /// Validates `scenario` via [`crate::scenario::validate_scenario`] and
    /// creates a new episode with replaceable [`ContactRule`] `rule`.
    pub fn with_rule(scenario: Scenario, rule: R) -> Result<Self, ScenarioError> {
        validate_scenario(&scenario)?;
        let dt = scenario.brief.dt_s;
        let faults = active_faults_at(&scenario.faults, 0);
        let tp0 = target_pose(&scenario.target_motion, 0, 0.0, dt);
        let hf0 = if scenario.target_motion.orbital_dynamics {
            Some(hill_frame(scenario.target_motion.mean_motion_rad_s, 0, 0.0, dt))
        } else {
            None
        };
        let kin0 = relative_ring_kinematics(
            &scenario.initial_state,
            &scenario.brief.geometry.chaser_ring_body_m,
            &tp0,
            &scenario.brief.geometry.target_ring_in_d_m,
        );
        let com_dist0 = vec_norm(&vec_sub(&scenario.initial_state.position, &tp0.position_i));
        let zone0 = classify_zone(
            &scenario.brief.geometry,
            &scenario.brief.holds,
            -kin0.d_ring_d[0],
            com_dist0,
        );

        let mut sensors = SensorState::new(scenario.sensor_seed);
        update_sensors(
            &mut sensors,
            &SensorSampleInput {
                brief: &scenario.brief,
                truth_state: &scenario.initial_state,
                target_pose: &tp0,
                hill_frame: hf0.as_ref(),
            },
        );

        let latches = EventLatches {
            hold_dwell_ticks: [0; 3],
            holds_completed: [false; 3],
            last_zone: zone0,
            low_impulse_announced: false,
            actuator_alarm_announced: false,
        };

        let truth = EpisodeTruth {
            state: scenario.initial_state,
            remaining_impulse_n_s: scenario.brief.initial_impulse_budget_n_s,
            total_impulse_n_s: 0.0,
            faults,
            sensors,
            latches,
            turns_taken: 0,
            safety_violations: 0,
            last_turn_ticks: 0,
            last_interrupt: InterruptReason::Completed,
            contact_sample: None,
            contact_verdict: None,
            outcome: None,
        };

        let mut ep = Self {
            scenario,
            truth,
            rule,
            hashes: EpisodeHashes {
                config_hash: FNV_OFFSET,
                truth_hash: FNV_OFFSET,
                display_hash: FNV_OFFSET,
                command_hash: FNV_OFFSET,
                outcome_hash: FNV_OFFSET,
            },
        };

        let disp0 = ep.observe();
        let metrics0 = ep.metrics();
        ep.hashes = EpisodeHashes {
            config_hash: hash_scenario_config(&ep.scenario, ep.rule.rule_id()),
            truth_hash: hash_truth(FNV_OFFSET, &ep.truth),
            display_hash: hash_display(FNV_OFFSET, &disp0),
            command_hash: FNV_OFFSET,
            outcome_hash: hash_outcome(&metrics0),
        };

        Ok(ep)
    }

    /// Returns the public, non-privileged mission brief.
    pub fn brief(&self) -> &PublicBrief {
        &self.scenario.brief
    }

    /// Pure read returning the quantized [`PilotDisplay`] at the current tick.
    /// Never advances sensor RNG, mutates state, or alters any hash regardless
    /// of how many times it is called.
    pub fn observe(&self) -> PilotDisplay {
        let meta = DisplayMetadata {
            tick: self.truth.state.tick,
            remaining_impulse_n_s: self.truth.remaining_impulse_n_s,
            holds_completed: self.truth.latches.holds_completed,
            zone: self.truth.latches.last_zone,
            last_turn_ticks: self.truth.last_turn_ticks,
            last_interrupt: self.truth.last_interrupt,
        };
        build_display(&self.truth.sensors, &self.scenario.brief, &meta)
    }

    /// Validates and executes one pulse-and-coast [`Command`].
    ///
    /// Malformed commands return `Err(CommandError)` without advancing time,
    /// modifying truth, or generating fresh sensor draws.
    pub fn step_turn(&mut self, cmd: Command) -> Result<TurnReport, CommandError> {
        if self.truth.outcome.is_some() {
            return Err(CommandError::EpisodeAlreadyEnded);
        }
        let total_ticks = validate_command(
            &cmd,
            self.scenario.brief.min_pulse_ticks,
            self.scenario.brief.max_turn_ticks,
        )?;
        let mut pulse_end_tick: u32 = 0;
        for &t in &cmd.on_ticks {
            if t > pulse_end_tick {
                pulse_end_tick = t;
            }
        }

        let dt = self.scenario.brief.dt_s;
        let vehicle = Vehicle {
            mass: self.scenario.vehicle.mass_kg,
            inertia: self.scenario.vehicle.inertia_kg_m2,
            thrusters: &self.scenario.vehicle.thrusters,
        };

        let mut elapsed_turn_ticks: u32 = 0;
        let mut interrupt = InterruptReason::Completed;
        let mut pending_alarm = false;
        let mut pending_low_impulse = false;
        let mut pending_hold: Option<u8> = None;
        let mut pending_zone: Option<Zone> = None;

        for offset_tick in 0..total_ticks {
            let prev_state = self.truth.state;
            let faults = active_faults_at(&self.scenario.faults, prev_state.tick);
            self.truth.faults = faults;
            let req_mask = requested_mask_at(&cmd, offset_tick);
            let actual_mask = apply_faults(req_mask, &faults);
            let tick_imp = tick_impulse_n_s(&self.scenario.vehicle.thrusters, actual_mask, dt);

            if tick_imp > 0.0 && self.truth.remaining_impulse_n_s < tick_imp {
                let outcome = TerminalOutcome::Failed(FailureReason::FuelExhausted);
                self.truth.outcome = Some(outcome);
                self.hashes.truth_hash = hash_truth(self.hashes.truth_hash, &self.truth);
                interrupt = InterruptReason::Terminal(outcome);
                break;
            }

            let rem = self.truth.remaining_impulse_n_s - tick_imp;
            self.truth.remaining_impulse_n_s = if rem <= 0.0 { 0.0 } else { rem };
            self.truth.total_impulse_n_s += tick_imp;

            accumulate_expected_rate_change(
                &mut self.truth.sensors,
                &self.scenario.brief,
                req_mask,
                dt,
            );

            let wrench = thruster_wrench(&self.scenario.vehicle.thrusters, actual_mask);
            let next_state = if self.scenario.target_motion.orbital_dynamics {
                let n = self.scenario.target_motion.mean_motion_rad_s;
                step_with_env(&vehicle, &prev_state, &wrench, dt, |tick, frac, x, _| {
                    cw_inertial_accel(n, tick, frac, dt, x)
                })
            } else {
                step(&vehicle, &prev_state, &wrench, dt)
            };
            self.truth.state = next_state;
            elapsed_turn_ticks = elapsed_turn_ticks.saturating_add(1);

            match sweep_tick(
                &self.scenario.brief.geometry,
                &prev_state,
                &next_state,
                &self.scenario.target_motion,
                dt,
            ) {
                SweepHit::HullCollision { .. } => {
                    self.truth.safety_violations = self.truth.safety_violations.saturating_add(1);
                    self.truth.outcome = Some(TerminalOutcome::Failed(FailureReason::HullCollision));
                }
                SweepHit::CorridorBreach { .. } => {
                    self.truth.safety_violations = self.truth.safety_violations.saturating_add(1);
                    self.truth.outcome =
                        Some(TerminalOutcome::Failed(FailureReason::CorridorBreach));
                }
                SweepHit::RingContact { fraction } => {
                    let hit_state = interpolate_state(&prev_state, &next_state, fraction);
                    let hit_tp = target_pose(&self.scenario.target_motion, prev_state.tick, fraction, dt);
                    let hit_kin = relative_ring_kinematics(
                        &hit_state,
                        &self.scenario.brief.geometry.chaser_ring_body_m,
                        &hit_tp,
                        &self.scenario.brief.geometry.target_ring_in_d_m,
                    );
                    let sample = sample_from_kinematics(prev_state.tick, fraction, &hit_kin);
                    let verdict = self.rule.evaluate(&sample);
                    self.truth.contact_sample = Some(sample);
                    self.truth.contact_verdict = Some(verdict);
                    if verdict.passed {
                        self.truth.outcome = Some(TerminalOutcome::Docked);
                    } else {
                        self.truth.safety_violations =
                            self.truth.safety_violations.saturating_add(1);
                        self.truth.outcome =
                            Some(TerminalOutcome::Failed(FailureReason::ContactOutOfLimits));
                    }
                }
                SweepHit::None => {}
            }

            if self.truth.outcome.is_none()
                && next_state.tick >= self.scenario.brief.max_episode_ticks
            {
                self.truth.outcome = Some(TerminalOutcome::Failed(FailureReason::Timeout));
            }

            let tp = target_pose(&self.scenario.target_motion, next_state.tick, 0.0, dt);
            let kin = relative_ring_kinematics(
                &next_state,
                &self.scenario.brief.geometry.chaser_ring_body_m,
                &tp,
                &self.scenario.brief.geometry.target_ring_in_d_m,
            );
            let range = -kin.d_ring_d[0];
            let lat_off = libm::hypot(kin.d_ring_d[1], kin.d_ring_d[2]);
            let speed = vec_norm(&kin.u_ring_d);
            let com_dist = vec_norm(&vec_sub(&next_state.position, &tp.position_i));

            if let Some(hold_idx) = update_holds(
                &mut self.truth.latches,
                &self.scenario.brief.holds,
                range,
                lat_off,
                speed,
            ) && pending_hold.is_none_or(|prev| hold_idx < prev)
            {
                pending_hold = Some(hold_idx);
            }

            let new_zone = classify_zone(
                &self.scenario.brief.geometry,
                &self.scenario.brief.holds,
                range,
                com_dist,
            );
            if new_zone != self.truth.latches.last_zone {
                self.truth.latches.last_zone = new_zone;
                pending_zone = Some(new_zone);
            }

            let init_imp = self.scenario.brief.initial_impulse_budget_n_s;
            if !self.truth.latches.low_impulse_announced
                && init_imp > 0.0
                && self.truth.remaining_impulse_n_s <= PROVISIONAL_LOW_IMPULSE_FRACTION * init_imp
            {
                self.truth.latches.low_impulse_announced = true;
                pending_low_impulse = true;
            }

            if next_state
                .tick
                .is_multiple_of(u64::from(self.scenario.brief.sensor_period_ticks))
            {
                let hf = if self.scenario.target_motion.orbital_dynamics {
                    Some(hill_frame(
                        self.scenario.target_motion.mean_motion_rad_s,
                        next_state.tick,
                        0.0,
                        dt,
                    ))
                } else {
                    None
                };
                update_sensors(
                    &mut self.truth.sensors,
                    &SensorSampleInput {
                        brief: &self.scenario.brief,
                        truth_state: &next_state,
                        target_pose: &tp,
                        hill_frame: hf.as_ref(),
                    },
                );
                if !self.truth.latches.actuator_alarm_announced
                    && self.truth.sensors.cached_nav.actuator_alarm
                {
                    self.truth.latches.actuator_alarm_announced = true;
                    pending_alarm = true;
                }
            }

            self.hashes.truth_hash = hash_truth(self.hashes.truth_hash, &self.truth);

            if let Some(outcome) = self.truth.outcome {
                interrupt = InterruptReason::Terminal(outcome);
                break;
            }

            if offset_tick + 1 >= pulse_end_tick {
                if pending_alarm {
                    interrupt = InterruptReason::ActuatorAlarm;
                    break;
                }
                if pending_low_impulse {
                    interrupt = InterruptReason::LowImpulse;
                    break;
                }
                if let Some(idx) = pending_hold {
                    interrupt = InterruptReason::HoldAcquired(idx);
                    break;
                }
                if let Some(z) = pending_zone {
                    interrupt = InterruptReason::ZoneChanged(z);
                    break;
                }
            }
        }

        self.truth.turns_taken = self.truth.turns_taken.saturating_add(1);
        self.truth.last_turn_ticks = elapsed_turn_ticks;
        self.truth.last_interrupt = interrupt;

        let display = self.observe();
        self.hashes.command_hash =
            hash_command(self.hashes.command_hash, &cmd, elapsed_turn_ticks, interrupt);
        self.hashes.display_hash = hash_display(self.hashes.display_hash, &display);
        self.hashes.outcome_hash = hash_outcome(&self.metrics());

        Ok(TurnReport {
            elapsed_turn_ticks,
            interrupt,
            display,
            outcome: self.truth.outcome,
        })
    }

    /// Returns raw recorded metrics for the episode so far.
    pub fn metrics(&self) -> EpisodeMetrics {
        EpisodeMetrics {
            elapsed_ticks: self.truth.state.tick,
            turns_taken: self.truth.turns_taken,
            total_impulse_n_s: self.truth.total_impulse_n_s,
            holds_completed: self.truth.latches.holds_completed,
            safety_violations: self.truth.safety_violations,
            contact_sample: self.truth.contact_sample,
            contact_verdict: self.truth.contact_verdict,
            outcome: self.truth.outcome,
        }
    }

    /// Returns the running canonical hashes across config, truth, displays,
    /// commands, and outcome.
    pub fn hashes(&self) -> EpisodeHashes {
        self.hashes
    }

    /// Returns the terminal outcome, or `None` if the episode is still active.
    pub fn outcome(&self) -> Option<TerminalOutcome> {
        self.truth.outcome
    }

    /// Referee-side read access to the complete truth state. Never pass the result, or anything
    /// derived from it, to a `Pilot`.
    ///
    /// Contract: a pure read of the state as of the end of the last accepted turn (tick 0 before
    /// the first turn). It changes no state and no hash. Frames and units are those in the crate
    /// documentation of `spacebench_dock`.
    pub fn truth(&self) -> &EpisodeTruth {
        &self.truth
    }

    /// Referee-side read access to the complete scenario, seed and fault schedule included.
    /// Never pass the result, or anything derived from it, to a `Pilot`.
    ///
    /// Contract: a pure read of the immutable scenario fixed at construction. It changes no state
    /// and no hash.
    pub fn scenario(&self) -> &Scenario {
        &self.scenario
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actuation::NUM_THRUSTERS;
    use crate::pilot::{ClassicalPilot, Pilot};
    use crate::replay::replay_commands;
    use crate::scenario::ALL_TIERS;

    #[test]
    fn observe_call_count_and_rejected_commands_never_alter_hashes() {
        let mut ep_a = Episode::new(Tier::Tier3, 11);
        let mut ep_b = Episode::new(Tier::Tier3, 11);

        // Call observe repeatedly on ep_a, never on ep_b before step.
        let d1 = ep_a.observe();
        let d2 = ep_a.observe();
        assert_eq!(d1, d2);

        // Submit malformed command on ep_a.
        let bad = Command {
            on_ticks: [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            coast_ticks: 0,
        };
        assert!(ep_a.step_turn(bad).is_err());

        let valid_cmds = [
            Command {
                on_ticks: [0; NUM_THRUSTERS],
                coast_ticks: 40,
            },
            Command {
                on_ticks: [10, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                coast_ticks: 60,
            },
        ];
        for &c in &valid_cmds {
            let _ = ep_a.step_turn(c);
            let _ = ep_a.observe();
        }
        let replayed = replay_commands(&mut ep_b, &valid_cmds);
        assert_eq!(replayed, Ok(ep_a.hashes()));
    }

    #[test]
    fn zero_fuel_coast_succeeds_while_unfunded_thrust_preempts() {
        let mut sc = generate_scenario(Tier::Tier1, 3);
        sc.brief.initial_impulse_budget_n_s = 1.0; // less than one 400 N * 0.005 s = 2.0 N s tick
        // reason: generated Tier 1 scenario with 1.0 N s budget is valid by construction.
        let mut ep = Episode::with_rule(sc, IdssRevFRule).expect("valid test scenario");

        // Pure coast with remaining < 2.0 N s must succeed.
        let coast = Command {
            on_ticks: [0; NUM_THRUSTERS],
            coast_ticks: 20,
        };
        // reason: positive coast duration within turn cap is valid.
        let r1 = ep.step_turn(coast).expect("coast should succeed");
        assert_eq!(r1.elapsed_turn_ticks, 20);
        assert_eq!(r1.outcome, None);

        // Firing a jet when remaining < tick_impulse preempts immediately without advancing ticks.
        let mut burn = Command::default();
        burn.on_ticks[0] = 7;
        // reason: minimum-width burn command is syntactically valid before fuel preemption.
        let r2 = ep.step_turn(burn).expect("valid command preempted by fuel");
        assert_eq!(r2.elapsed_turn_ticks, 0);
        assert_eq!(
            r2.outcome,
            Some(TerminalOutcome::Failed(FailureReason::FuelExhausted))
        );
    }

    #[test]
    fn tier4_stuck_on_triggers_measurement_only_actuator_alarm() {
        let mut ep = Episode::new(Tier::Tier4, 5);
        let coast = Command {
            on_ticks: [0; NUM_THRUSTERS],
            coast_ticks: 400,
        };
        // reason: 400-tick coast command is strictly within turn cap.
        let report = ep.step_turn(coast).expect("coast command valid");
        assert_eq!(report.interrupt, InterruptReason::ActuatorAlarm);
        assert!(report.display.actuator_alarm);
    }

    /// Asserts that every `EpisodeTruth` field which `metrics()` or `outcome()` also exposes
    /// agrees with those public reads. Float fields are compared by bit pattern.
    fn assert_truth_matches_public_reads<R: ContactRule>(ep: &Episode<R>) {
        let t = ep.truth();
        let m = ep.metrics();
        assert_eq!(t.state.tick, m.elapsed_ticks);
        assert_eq!(t.turns_taken, m.turns_taken);
        assert_eq!(t.total_impulse_n_s.to_bits(), m.total_impulse_n_s.to_bits());
        assert_eq!(t.latches.holds_completed, m.holds_completed);
        assert_eq!(t.safety_violations, m.safety_violations);
        assert_eq!(t.contact_sample, m.contact_sample);
        assert_eq!(t.contact_verdict, m.contact_verdict);
        assert_eq!(t.outcome, m.outcome);
        assert_eq!(t.outcome, ep.outcome());
    }

    #[test]
    fn truth_fields_agree_with_public_reads_on_fresh_and_mid_flight_episodes() {
        // reason: Tier 1 seed 0 is the classical pilot's docking flight (tests/step2_pilots.rs).
        let mut ep = Episode::new(Tier::Tier1, 0);
        let brief = *ep.brief();

        // Fresh episode: tick 0, no turns, no contact, full impulse budget.
        assert_truth_matches_public_reads(&ep);
        assert_eq!(ep.truth().state.tick, 0);
        assert_eq!(ep.truth().turns_taken, 0);
        assert_eq!(ep.truth().last_turn_ticks, 0);
        assert_eq!(ep.truth().last_interrupt, InterruptReason::Completed);
        assert_eq!(
            ep.truth().remaining_impulse_n_s.to_bits(),
            brief.initial_impulse_budget_n_s.to_bits()
        );
        assert_eq!(ep.truth().total_impulse_n_s.to_bits(), 0.0_f64.to_bits());
        assert!(ep.truth().contact_sample.is_none());
        assert!(ep.truth().contact_verdict.is_none());

        // Mid-flight: 20 accepted classical-pilot turns.
        let mut pilot = ClassicalPilot::new(&brief);
        let mut last_report = None;
        for _ in 0..20 {
            assert!(ep.outcome().is_none(), "flight ended before turn 20");
            let cmd = pilot.decide(&brief, &ep.observe());
            // reason: the classical pilot emits only commands that pass validation.
            last_report = Some(
                ep.step_turn(cmd)
                    .expect("classical pilot emits valid commands"),
            );
        }
        // reason: the loop above ran 20 times, so a report exists.
        let report = last_report.expect("20 turns were executed");
        assert_eq!(ep.truth().turns_taken, 20);
        assert_eq!(ep.truth().last_turn_ticks, report.elapsed_turn_ticks);
        assert_eq!(ep.truth().last_interrupt, report.interrupt);
        assert!(ep.truth().state.tick > 0);
        assert_truth_matches_public_reads(&ep);

        // Finish the flight: docking captures the first-contact sample and verdict.
        while ep.outcome().is_none() {
            let cmd = pilot.decide(&brief, &ep.observe());
            // reason: the classical pilot emits only commands that pass validation.
            let _ = ep
                .step_turn(cmd)
                .expect("classical pilot emits valid commands");
        }
        assert_eq!(ep.outcome(), Some(TerminalOutcome::Docked));
        assert_truth_matches_public_reads(&ep);
        assert!(ep.truth().contact_sample.is_some());
        assert!(ep.truth().contact_verdict.is_some());
        assert_eq!(ep.truth().latches.holds_completed, [true, true, true]);
        assert_eq!(ep.truth().safety_violations, 0);
    }

    #[test]
    fn scenario_reads_back_the_generated_scenario_for_every_tier() {
        for tier in ALL_TIERS {
            for seed in [0_u64, 7] {
                let generated = generate_scenario(tier, seed);
                // reason: generate_scenario always satisfies validate_scenario.
                let from_scenario = Episode::with_rule(generated, IdssRevFRule)
                    .expect("generated scenario is valid");
                assert_eq!(*from_scenario.scenario(), generated);

                let ep = Episode::new(tier, seed);
                assert_eq!(ep.scenario().tier, tier);
                assert_eq!(ep.scenario().seed, seed);
                assert_eq!(*ep.scenario(), generate_scenario(tier, seed));
            }
        }
    }

    #[test]
    fn truth_and_scenario_reads_between_turns_change_no_hash() {
        // reason: Tier 1 seed 0 docks, so the flight runs to a terminal outcome.
        let mut with_reads = Episode::new(Tier::Tier1, 0);
        let mut without_reads = Episode::new(Tier::Tier1, 0);
        let brief = *with_reads.brief();
        let mut pilot = ClassicalPilot::new(&brief);
        let mut turns = 0_u32;

        while without_reads.outcome().is_none() {
            // Referee reads on one episode between turns, before the next command.
            let truth_now = *with_reads.truth();
            let scenario_now = *with_reads.scenario();
            assert_eq!(truth_now, *without_reads.truth());
            assert_eq!(scenario_now, *without_reads.scenario());

            let cmd = pilot.decide(&brief, &without_reads.observe());
            // reason: the classical pilot emits only commands that pass validation.
            let r_with = with_reads
                .step_turn(cmd)
                .expect("classical pilot emits valid commands");
            // reason: the same command was just accepted by with_reads, so it is valid here too.
            let r_without = without_reads
                .step_turn(cmd)
                .expect("same command, already accepted");
            assert_eq!(r_with, r_without);
            assert_eq!(with_reads.hashes(), without_reads.hashes());
            turns += 1;
        }

        assert!(turns > 0);
        assert_eq!(with_reads.outcome(), Some(TerminalOutcome::Docked));
        assert_eq!(*with_reads.truth(), *without_reads.truth());
        assert_eq!(*with_reads.scenario(), *without_reads.scenario());
    }
}
