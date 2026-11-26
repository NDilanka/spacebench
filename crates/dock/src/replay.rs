//! Canonical, versioned whole-episode hashing and pilot-free action-log replay
//! (`DESIGN.md` section 5).

use crate::actuation::{Command, CommandError};
use crate::contact::{ContactRule, ContactSample, ContactVerdict};
use crate::episode::{Episode, EpisodeMetrics, EpisodeTruth};
use crate::events::{FailureReason, InterruptReason, TerminalOutcome, Zone};
use crate::fault::FaultKind;
use crate::scenario::Scenario;
use crate::sensor::{CachedNavMeasurement, HillBasisBody, PilotDisplay};
use crate::{CONTRACT_VERSION, REPLAY_VERSION};
use spacebench_core::{FNV_OFFSET, Mat3, Thruster, Vec3, fnv1a64, hash_state};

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

fn canonical_zero(x: f64) -> f64 {
    if x == 0.0 { 0.0 } else { x }
}

fn h_u8(h: u64, v: u8) -> u64 {
    fnv1a64(h, &[v])
}

fn h_bool(h: u64, v: bool) -> u64 {
    h_u8(h, u8::from(v))
}

fn h_u32(h: u64, v: u32) -> u64 {
    fnv1a64(h, &v.to_le_bytes())
}

fn h_u64(h: u64, v: u64) -> u64 {
    fnv1a64(h, &v.to_le_bytes())
}

fn h_f64(h: u64, v: f64) -> u64 {
    fnv1a64(h, &canonical_zero(v).to_bits().to_le_bytes())
}

fn h_vec3(mut h: u64, v: &Vec3) -> u64 {
    for &c in v {
        h = h_f64(h, c);
    }
    h
}

fn h_mat3(mut h: u64, m: &Mat3) -> u64 {
    for row in m {
        h = h_vec3(h, row);
    }
    h
}

fn h_thruster(mut h: u64, t: &Thruster) -> u64 {
    h = h_vec3(h, &t.position);
    h = h_vec3(h, &t.direction);
    h_f64(h, t.force)
}

fn h_zone(h: u64, z: Zone) -> u64 {
    let tag = match z {
        Zone::OuterApproach => 0,
        Zone::KeepOutCorridor => 1,
        Zone::NearField => 2,
        Zone::Terminal => 3,
    };
    h_u8(h, tag)
}

fn h_failure_reason(h: u64, r: FailureReason) -> u64 {
    let tag = match r {
        FailureReason::ContactOutOfLimits => 0,
        FailureReason::HullCollision => 1,
        FailureReason::CorridorBreach => 2,
        FailureReason::FuelExhausted => 3,
        FailureReason::Timeout => 4,
    };
    h_u8(h, tag)
}

fn h_outcome(h: u64, o: TerminalOutcome) -> u64 {
    match o {
        TerminalOutcome::Docked => h_u8(h, 1),
        TerminalOutcome::Failed(r) => h_failure_reason(h_u8(h, 2), r),
    }
}

fn h_opt_outcome(h: u64, o: Option<TerminalOutcome>) -> u64 {
    match o {
        None => h_u8(h, 0),
        Some(v) => h_outcome(h_u8(h, 1), v),
    }
}

fn h_interrupt(h: u64, i: InterruptReason) -> u64 {
    match i {
        InterruptReason::Completed => h_u8(h, 0),
        InterruptReason::Terminal(o) => h_outcome(h_u8(h, 1), o),
        InterruptReason::HoldAcquired(idx) => h_u8(h_u8(h, 2), idx),
        InterruptReason::ZoneChanged(z) => h_zone(h_u8(h, 3), z),
        InterruptReason::ActuatorAlarm => h_u8(h, 4),
        InterruptReason::LowImpulse => h_u8(h, 5),
    }
}

fn h_contact_sample(mut h: u64, s: &ContactSample) -> u64 {
    h = h_u64(h, s.tick);
    h = h_f64(h, s.fraction);
    h = h_f64(h, s.closing_speed_m_s);
    h = h_f64(h, s.ring_lateral_speed_m_s);
    h = h_f64(h, s.cg_lateral_speed_m_s);
    h = h_f64(h, s.ring_lateral_offset_m);
    h = h_f64(h, s.pitch_deg);
    h = h_f64(h, s.yaw_deg);
    h = h_f64(h, s.roll_deg);
    h = h_f64(h, s.pitch_rate_deg_s);
    h = h_f64(h, s.yaw_rate_deg_s);
    h_f64(h, s.roll_rate_deg_s)
}

fn h_contact_verdict(mut h: u64, v: &ContactVerdict) -> u64 {
    h = h_bool(h, v.passed);
    h = h_bool(h, v.failed.closing_too_slow);
    h = h_bool(h, v.failed.closing_too_fast);
    h = h_bool(h, v.failed.ring_lateral_speed);
    h = h_bool(h, v.failed.cg_lateral_speed);
    h = h_bool(h, v.failed.lateral_offset);
    h = h_bool(h, v.failed.pitch_yaw_angle);
    h = h_bool(h, v.failed.roll_angle);
    h = h_bool(h, v.failed.pitch_yaw_rate);
    h_bool(h, v.failed.roll_rate)
}

fn h_hill_basis(mut h: u64, b: Option<HillBasisBody>) -> u64 {
    match b {
        None => h_u8(h, 0),
        Some(hb) => {
            h = h_u8(h, 1);
            h = h_vec3(h, &hb.e_r_body);
            h_vec3(h, &hb.e_n_body)
        }
    }
}

fn h_cached_nav(mut h: u64, nav: &CachedNavMeasurement) -> u64 {
    h = h_u64(h, nav.measurement_tick);
    h = h_bool(h, nav.valid);
    h = h_f64(h, nav.range_m);
    h = h_f64(h, nav.lateral_offset_d_m[0]);
    h = h_f64(h, nav.lateral_offset_d_m[1]);
    h = h_f64(h, nav.closing_speed_m_s);
    h = h_f64(h, nav.lateral_velocity_d_m_s[0]);
    h = h_f64(h, nav.lateral_velocity_d_m_s[1]);
    h = h_f64(h, nav.roll_deg);
    h = h_f64(h, nav.pitch_deg);
    h = h_f64(h, nav.yaw_deg);
    h = h_vec3(h, &nav.rel_rate_body_deg_s);
    h = h_vec3(h, &nav.body_gyro_deg_s);
    h = h_hill_basis(h, nav.hill_basis_in_body);
    h = h_f64(h, nav.measured_corridor_margin_m);
    h_bool(h, nav.actuator_alarm)
}

/// Computes the versioned configuration hash committed at episode reset,
/// binding `CONTRACT_VERSION`, `REPLAY_VERSION`, `rule_id`, and `scenario`.
pub fn hash_scenario_config(scenario: &Scenario, rule_id: u64) -> u64 {
    let mut h = FNV_OFFSET;
    h = h_u32(h, CONTRACT_VERSION);
    h = h_u32(h, REPLAY_VERSION);
    h = h_u64(h, rule_id);
    h = h_u8(h, scenario.tier as u8);
    h = h_u64(h, scenario.seed);
    h = h_u64(h, scenario.sensor_seed);

    let b = &scenario.brief;
    h = h_u32(h, b.contract_version);
    h = h_u8(h, b.tier as u8);
    h = h_bool(h, b.idealised);
    h = h_f64(h, b.dt_s);
    h = h_u32(h, b.min_pulse_ticks);
    h = h_u32(h, b.max_turn_ticks);
    h = h_u64(h, b.max_episode_ticks);
    h = h_u32(h, b.sensor_period_ticks);
    h = h_f64(h, b.nominal_mass_kg);
    h = h_mat3(h, &b.nominal_inertia_kg_m2);
    for t in &b.nominal_thrusters {
        h = h_thruster(h, t);
    }
    let g = &b.geometry;
    h = h_vec3(h, &g.chaser_ring_body_m);
    h = h_vec3(h, &g.target_ring_in_d_m);
    h = h_f64(h, g.chaser_hull_radius_m);
    h = h_f64(h, g.ring_capture_aperture_m);
    h = h_f64(h, g.station_hull_radius_m);
    h = h_f64(h, g.keep_out_sphere_radius_m);
    h = h_f64(h, g.corridor_half_angle_rad);
    h = h_f64(h, g.corridor_terminal_radius_m);
    h = h_f64(h, g.max_range_m);
    for hold in &b.holds {
        h = h_f64(h, hold.range_m);
        h = h_f64(h, hold.range_tol_m);
        h = h_f64(h, hold.max_lateral_offset_m);
        h = h_f64(h, hold.max_speed_m_s);
        h = h_u32(h, hold.dwell_ticks);
    }
    h = h_f64(h, b.initial_impulse_budget_n_s);
    h = h_bool(h, b.orbital_dynamics);
    h = h_f64(h, b.orbit_mean_motion_rad_s);
    let p = &b.display_precision;
    h = h_f64(h, p.pos_m_quantum);
    h = h_f64(h, p.vel_m_s_quantum);
    h = h_f64(h, p.angle_deg_quantum);
    h = h_f64(h, p.rate_deg_s_quantum);
    h = h_f64(h, p.unit_vec_quantum);
    h = h_f64(h, p.impulse_n_s_quantum);

    h = h_f64(h, scenario.vehicle.mass_kg);
    h = h_mat3(h, &scenario.vehicle.inertia_kg_m2);
    for t in &scenario.vehicle.thrusters {
        h = h_thruster(h, t);
    }
    h = hash_state(h, &scenario.initial_state);
    h = h_bool(h, scenario.target_motion.orbital_dynamics);
    h = h_f64(h, scenario.target_motion.mean_motion_rad_s);
    h = h_vec3(h, &scenario.target_motion.tumble_axis_h);
    h = h_f64(h, scenario.target_motion.tumble_rate_rad_s);

    h = h_u32(h, scenario.faults.count as u32);
    for slot in &scenario.faults.entries {
        match slot {
            None => h = h_u8(h, 0),
            Some(entry) => {
                h = h_u8(h, 1);
                h = h_u64(h, entry.trigger_tick);
                match entry.kind {
                    FaultKind::StuckOn { jet } => {
                        h = h_u8(h, 1);
                        h = h_u8(h, jet);
                    }
                    FaultKind::FailedOff { jet } => {
                        h = h_u8(h, 2);
                        h = h_u8(h, jet);
                    }
                }
            }
        }
    }
    h
}

/// Chains one tick of [`EpisodeTruth`] into `hash`, delegating `truth.state`
/// to [`spacebench_core::hash_state`] and chaining all remaining
/// future-affecting truth fields with canonical `-0.0 -> +0.0`.
pub fn hash_truth(hash: u64, truth: &EpisodeTruth) -> u64 {
    let mut h = hash_state(hash, &truth.state);
    h = h_f64(h, truth.remaining_impulse_n_s);
    h = h_f64(h, truth.total_impulse_n_s);
    h = h_u32(h, truth.faults.failed_off_mask);
    h = h_u32(h, truth.faults.stuck_on_mask);
    h = h_u64(h, truth.sensors.rng);
    h = h_cached_nav(h, &truth.sensors.cached_nav);
    h = h_vec3(h, &truth.sensors.nav_d_m);
    h = h_vec3(h, &truth.sensors.nav_u_m_s);
    h = h_vec3(h, &truth.sensors.nav_euler_deg);
    h = h_vec3(h, &truth.sensors.nav_rel_rate_deg_s);
    h = h_bool(h, truth.sensors.nav_initialized);
    h = h_vec3(h, &truth.sensors.prev_gyro_rad_s);
    h = h_vec3(h, &truth.sensors.expected_delta_omega_rad_s);
    h = h_u32(h, truth.sensors.actuator_mismatch_streak);
    for &d in &truth.latches.hold_dwell_ticks {
        h = h_u32(h, d);
    }
    for &c in &truth.latches.holds_completed {
        h = h_bool(h, c);
    }
    h = h_zone(h, truth.latches.last_zone);
    h = h_bool(h, truth.latches.low_impulse_announced);
    h = h_bool(h, truth.latches.actuator_alarm_announced);
    h = h_u32(h, truth.turns_taken);
    h = h_u32(h, truth.safety_violations);
    h = h_u32(h, truth.last_turn_ticks);
    h = h_interrupt(h, truth.last_interrupt);
    match &truth.contact_sample {
        None => h = h_u8(h, 0),
        Some(s) => h = h_contact_sample(h_u8(h, 1), s),
    }
    match &truth.contact_verdict {
        None => h = h_u8(h, 0),
        Some(v) => h = h_contact_verdict(h_u8(h, 1), v),
    }
    h_opt_outcome(h, truth.outcome)
}

/// Chains one [`PilotDisplay`] into `hash` using canonical IEEE-754 little-endian bytes.
pub fn hash_display(hash: u64, display: &PilotDisplay) -> u64 {
    let mut h = hash;
    h = h_u64(h, display.tick);
    h = h_u64(h, display.measurement_tick);
    h = h_bool(h, display.idealised);
    h = h_bool(h, display.valid);
    h = h_f64(h, display.range_m);
    h = h_f64(h, display.lateral_offset_d_m[0]);
    h = h_f64(h, display.lateral_offset_d_m[1]);
    h = h_f64(h, display.closing_speed_m_s);
    h = h_f64(h, display.lateral_velocity_d_m_s[0]);
    h = h_f64(h, display.lateral_velocity_d_m_s[1]);
    h = h_f64(h, display.roll_deg);
    h = h_f64(h, display.pitch_deg);
    h = h_f64(h, display.yaw_deg);
    h = h_vec3(h, &display.rel_rate_body_deg_s);
    h = h_vec3(h, &display.body_gyro_deg_s);
    h = h_hill_basis(h, display.hill_basis_in_body);
    h = h_f64(h, display.remaining_impulse_n_s);
    for &c in &display.holds_completed {
        h = h_bool(h, c);
    }
    h = h_zone(h, display.zone);
    h = h_f64(h, display.measured_corridor_margin_m);
    h = h_u32(h, display.last_turn_ticks);
    h = h_interrupt(h, display.last_interrupt);
    h_bool(h, display.actuator_alarm)
}

/// Chains one executed [`Command`], actual elapsed turn ticks, and [`InterruptReason`] into `hash`.
pub fn hash_command(
    hash: u64,
    cmd: &Command,
    elapsed_ticks: u32,
    interrupt: InterruptReason,
) -> u64 {
    let mut h = hash;
    for &t in &cmd.on_ticks {
        h = h_u32(h, t);
    }
    h = h_u32(h, cmd.coast_ticks);
    h = h_u32(h, elapsed_ticks);
    h_interrupt(h, interrupt)
}

/// Computes the canonical hash of [`EpisodeMetrics`].
pub fn hash_outcome(metrics: &EpisodeMetrics) -> u64 {
    let mut h = FNV_OFFSET;
    h = h_u64(h, metrics.elapsed_ticks);
    h = h_u32(h, metrics.turns_taken);
    h = h_f64(h, metrics.total_impulse_n_s);
    for &c in &metrics.holds_completed {
        h = h_bool(h, c);
    }
    h = h_u32(h, metrics.safety_violations);
    match &metrics.contact_sample {
        None => h = h_u8(h, 0),
        Some(s) => h = h_contact_sample(h_u8(h, 1), s),
    }
    match &metrics.contact_verdict {
        None => h = h_u8(h, 0),
        Some(v) => h = h_contact_verdict(h_u8(h, 1), v),
    }
    h_opt_outcome(h, metrics.outcome)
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
    for &cmd in commands {
        let _ = episode.step_turn(cmd)?;
    }
    Ok(episode.hashes())
}
