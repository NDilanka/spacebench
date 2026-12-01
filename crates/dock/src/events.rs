//! Approach zones, settled hold-point latches, terminal outcomes, and
//! one-shot turn interrupt reasons.

use crate::geometry::DockGeometry;
use crate::scenario::HoldRule;

/// PROVISIONAL remaining-impulse fraction (`15%`) below which the one-shot
/// [`InterruptReason::LowImpulse`] advisory triggers.
pub const PROVISIONAL_LOW_IMPULSE_FRACTION: f64 = 0.15;

/// Approach zone classification reported on [`crate::sensor::PilotDisplay`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// Outside the 200 m keep-out sphere.
    OuterApproach,
    /// Inside the 200 m keep-out sphere and beyond the 30 m hold.
    KeepOutCorridor,
    /// Between 30 m and 10 m ring range.
    NearField,
    /// Inside 10 m ring range (terminal approach).
    Terminal,
}

/// Terminal failure cause (`DESIGN.md` section 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureReason {
    /// First ring contact occurred, but one or more contact limits failed.
    ContactOutOfLimits,
    /// Chaser hull proxy collided with the station hull proxy, or crossed the
    /// docking plane inside the bounded frontal disc (`|y, z| <= station_hull_radius_m`)
    /// outside the passive ring capture aperture.
    HullCollision,
    /// Chaser exited the approach corridor inside the keep-out sphere (including
    /// crossing the docking plane outside the bounded frontal disc) or exceeded max range.
    CorridorBreach,
    /// Remaining impulse budget was insufficient to fund the next actual thrust
    /// tick (even if a small positive residual impulse remained).
    FuelExhausted,
    /// Elapsed ticks reached `max_episode_ticks` without docking.
    Timeout,
}

/// Final outcome of an episode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalOutcome {
    /// First ring contact satisfied every limit of the active [`crate::contact::ContactRule`].
    Docked,
    /// Episode ended in failure.
    Failed(FailureReason),
}

/// Reason a turn stopped executing and returned control to the pilot.
///
/// - **Terminal outcomes** always preempt immediately on the tick they occur,
///   even mid-pulse.
/// - **Advisory interrupts** (`ActuatorAlarm`, `LowImpulse`, `HoldAcquired`,
///   `ZoneChanged`) are one-shot, never leak privileged fault-injection ticks,
///   and are **deferred until the pulse phase completes** (`offset_tick + 1 >= max(on_ticks)`),
///   so an advisory never truncates a legal minimum-width pulse below
///   `min_pulse_ticks`.
/// - When multiple advisories trigger on the same tick (or while deferred during
///   a pulse), every triggered latch updates on the tick it occurred and the
///   highest-priority newly triggered advisory is reported in `InterruptReason`
///   with frozen precedence:
///   `ActuatorAlarm > LowImpulse > HoldAcquired(lowest index) > ZoneChanged`.
///   If multiple zone transitions occur while deferred during a pulse and no
///   higher-priority advisory triggers, `ZoneChanged(zone)` reports the current
///   zone at the tick the deferred advisory is emitted (matching `PilotDisplay.zone`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterruptReason {
    /// The commanded pulse and coast duration ran to completion.
    Completed,
    /// A terminal event ended the episode.
    Terminal(TerminalOutcome),
    /// Hold point `index` (`0` = 250 m, `1` = 30 m, `2` = 10 m) completed its settled dwell.
    HoldAcquired(u8),
    /// Vehicle transitioned into a new [`Zone`].
    ZoneChanged(Zone),
    /// Observable actuator-response mismatch crossed the debounced alarm threshold.
    ActuatorAlarm,
    /// Remaining impulse crossed below the low-impulse advisory threshold.
    LowImpulse,
}

/// Referee-owned one-shot event and hold-dwell latches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventLatches {
    /// Consecutive ticks currently settled inside each hold box `[250 m, 30 m, 10 m]`.
    pub hold_dwell_ticks: [u32; 3],
    /// Whether each hold point has been permanently earned.
    pub holds_completed: [bool; 3],
    /// Most recently announced [`Zone`].
    pub last_zone: Zone,
    /// Whether the one-shot low-impulse advisory has already fired.
    pub low_impulse_announced: bool,
    /// Whether the one-shot observable actuator alarm has already fired.
    pub actuator_alarm_announced: bool,
}

/// Classifies the current approach [`Zone`] from configured docking geometry,
/// hold rules, axial ring range, and chaser-CoM-to-station-CoM distance (m).
///
/// - `OuterApproach`: `station_center_dist_m > geometry.keep_out_sphere_radius_m`
/// - `KeepOutCorridor`: inside keep-out sphere and `range_m > holds[1].range_m`
/// - `NearField`: inside keep-out sphere and `holds[2].range_m < range_m <= holds[1].range_m`
/// - `Terminal`: inside keep-out sphere and `range_m <= holds[2].range_m`
pub fn classify_zone(
    geometry: &DockGeometry,
    holds: &[HoldRule; 3],
    range_m: f64,
    station_center_dist_m: f64,
) -> Zone {
    if station_center_dist_m > geometry.keep_out_sphere_radius_m {
        Zone::OuterApproach
    } else if range_m > holds[1].range_m {
        Zone::KeepOutCorridor
    } else if range_m > holds[2].range_m {
        Zone::NearField
    } else {
        Zone::Terminal
    }
}

/// Advances settled hold-point dwell counters by one tick, returning
/// `Some(index)` for the lowest hold index earned for the first time on this tick.
///
/// A tick counts toward dwell for `rules[i]` iff:
/// - `|range_m - rules[i].range_m| <= rules[i].range_tol_m`
/// - `lateral_offset_m <= rules[i].max_lateral_offset_m`
/// - `speed_m_s <= rules[i].max_speed_m_s`
///
/// Otherwise `hold_dwell_ticks[i]` resets to `0`.
pub fn update_holds(
    latches: &mut EventLatches,
    rules: &[HoldRule; 3],
    range_m: f64,
    lateral_offset_m: f64,
    speed_m_s: f64,
) -> Option<u8> {
    let mut newly_earned: Option<u8> = None;
    for (i, rule) in rules.iter().enumerate() {
        if latches.holds_completed[i] {
            continue;
        }
        let in_box = (range_m - rule.range_m).abs() <= rule.range_tol_m
            && lateral_offset_m <= rule.max_lateral_offset_m
            && speed_m_s <= rule.max_speed_m_s;
        if in_box {
            latches.hold_dwell_ticks[i] = latches.hold_dwell_ticks[i].saturating_add(1);
            if latches.hold_dwell_ticks[i] >= rule.dwell_ticks {
                latches.holds_completed[i] = true;
                if newly_earned.is_none() {
                    newly_earned = Some(i as u8);
                }
            }
        } else {
            latches.hold_dwell_ticks[i] = 0;
        }
    }
    newly_earned
}
