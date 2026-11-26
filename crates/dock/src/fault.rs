//! Actuator fault schedules and constructive 6-DOF controllability certificate
//! for the 16-thruster placeholder layout (`PLACEHOLDER_THRUSTERS`).

use crate::actuation::NUM_THRUSTERS;
use crate::frames::vec_cross;
use crate::scenario::{Tier, splitmix64};
use spacebench_core::Thruster;

/// Axial opposite-pairs `(p, q)` in `PLACEHOLDER_THRUSTERS`.
const AXIAL_PAIRS: [(u8, u8); 4] = [(0, 1), (4, 5), (8, 9), (12, 13)];

/// Tangential opposite-pairs `(p, q)` in `PLACEHOLDER_THRUSTERS`.
const TANGENTIAL_PAIRS: [(u8, u8); 4] = [(2, 3), (6, 7), (10, 11), (14, 15)];

/// Bitmask covering all 16 valid thrusters.
const ALL_JETS_MASK: u32 = (1_u32 << NUM_THRUSTERS) - 1;

/// Maximum number of discrete fault events in one episode.
pub const MAX_SCHEDULED_FAULTS: usize = 4;

/// Validation error for an explicit [`FaultSchedule`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultScheduleError {
    /// `count > MAX_SCHEDULED_FAULTS`.
    CountOutOfRange,
    /// An entry inside `entries[..count]` was `None`, or outside was `Some`.
    MalformedSlots,
    /// A scheduled fault referenced a thruster index `>= 16`.
    JetOutOfRange { index: usize, jet: u8 },
    /// Entries were not ordered by non-decreasing `trigger_tick`.
    UnsortedTicks { index: usize },
    /// Two entries targeted the same thruster (duplicate or conflicting mode).
    DuplicateJet { jet: u8 },
    /// A schedule prefix violated the 6-DOF controllability certificate.
    UncontrollablePrefix { prefix_len: usize },
}

/// Physical thruster fault mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    /// Thruster fires continuously on every tick, including during coasts.
    StuckOn { jet: u8 },
    /// Thruster produces zero thrust regardless of pilot command.
    FailedOff { jet: u8 },
}

/// One fault event taking effect from `trigger_tick` onward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduledFault {
    /// First simulation tick at which the fault is active.
    pub trigger_tick: u64,
    /// Fault mode and thruster index `0..16`.
    pub kind: FaultKind,
}

/// Fixed-size schedule of actuator faults owned by the referee.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaultSchedule {
    /// Number of populated entries in `entries[..count]`.
    pub count: usize,
    /// Fault entries ordered by non-decreasing `trigger_tick`.
    pub entries: [Option<ScheduledFault>; MAX_SCHEDULED_FAULTS],
}

/// Active physical fault bitmasks at a given tick.
///
/// Invariant: `failed_off_mask & stuck_on_mask == 0`, and only bits `0..16`
/// may be set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaultState {
    /// Bit `i` set means thruster `i` cannot fire.
    pub failed_off_mask: u32,
    /// Bit `i` set means thruster `i` fires continuously every tick.
    pub stuck_on_mask: u32,
}

/// Generates a certified fault schedule for `tier` using the fault RNG domain.
///
/// - Tiers 1, 2, 3, 6: empty schedule.
/// - Tier 4: one persistent `StuckOn` jet active from tick 0.
/// - Tier 5: 2 or 3 `FailedOff` jets triggered at tick-scheduled times
///   calibrated to reference-flight mid-approach timing (not phase-triggered),
///   confined to at most one axial opposite-pair and one tangential
///   opposite-pair so full signed 6-DOF steering authority is preserved.
pub fn generate_faults(tier: Tier, rng: &mut u64) -> FaultSchedule {
    match tier {
        Tier::Tier1 | Tier::Tier2 | Tier::Tier3 | Tier::Tier6 => FaultSchedule::default(),
        Tier::Tier4 => {
            let jet = (splitmix64(rng) % (NUM_THRUSTERS as u64)) as u8;
            let mut entries = [None; MAX_SCHEDULED_FAULTS];
            entries[0] = Some(ScheduledFault {
                trigger_tick: 0,
                kind: FaultKind::StuckOn { jet },
            });
            FaultSchedule { count: 1, entries }
        }
        Tier::Tier5 => {
            let a_pair = AXIAL_PAIRS[(splitmix64(rng) % 4) as usize];
            let t_pair = TANGENTIAL_PAIRS[(splitmix64(rng) % 4) as usize];
            let three_faults = (splitmix64(rng) & 1) == 1;
            let a_first = if (splitmix64(rng) & 1) == 0 {
                a_pair.0
            } else {
                a_pair.1
            };
            let t_first = if (splitmix64(rng) & 1) == 0 {
                t_pair.0
            } else {
                t_pair.1
            };

            let mut jets = [a_first, t_first, 0_u8];
            let count = if three_faults {
                // Fail the remaining partner of either the axial or tangential pair.
                let third = if (splitmix64(rng) & 1) == 0 {
                    a_first ^ 1
                } else {
                    t_first ^ 1
                };
                jets[2] = third;
                3
            } else {
                2
            };

            // Calibrated to reference-flight mid-approach elapsed ticks (60 s to 260 s).
            let t0 = 12_000 + (splitmix64(rng) % 16_000);
            let t1 = t0 + 6_000 + (splitmix64(rng) % 14_000);
            let t2 = t1 + 6_000 + (splitmix64(rng) % 12_000);
            let ticks = [t0, t1, t2];

            let mut entries = [None; MAX_SCHEDULED_FAULTS];
            for i in 0..count {
                entries[i] = Some(ScheduledFault {
                    trigger_tick: ticks[i],
                    kind: FaultKind::FailedOff { jet: jets[i] },
                });
            }
            FaultSchedule { count, entries }
        }
    }
}

/// Evaluates the active physical [`FaultState`] at `tick` over a validated
/// [`FaultSchedule`].
pub fn active_faults_at(schedule: &FaultSchedule, tick: u64) -> FaultState {
    let mut state = FaultState::default();
    let limit = if schedule.count <= MAX_SCHEDULED_FAULTS {
        schedule.count
    } else {
        MAX_SCHEDULED_FAULTS
    };
    for slot in schedule.entries.iter().take(limit) {
        if let Some(entry) = slot
            && entry.trigger_tick <= tick
        {
            match entry.kind {
                FaultKind::StuckOn { jet } if (jet as usize) < NUM_THRUSTERS => {
                    state.stuck_on_mask |= 1_u32 << jet;
                }
                FaultKind::FailedOff { jet } if (jet as usize) < NUM_THRUSTERS => {
                    state.failed_off_mask |= 1_u32 << jet;
                }
                _ => {}
            }
        }
    }
    state
}

/// Verifies the structural validity of `schedule` and checks that every
/// schedule prefix satisfies [`is_realized_controllable`] on `thrusters`.
pub fn validate_fault_schedule(
    schedule: &FaultSchedule,
    thrusters: &[Thruster; NUM_THRUSTERS],
) -> Result<(), FaultScheduleError> {
    if schedule.count > MAX_SCHEDULED_FAULTS {
        return Err(FaultScheduleError::CountOutOfRange);
    }
    let mut seen_jets: u32 = 0;
    let mut prev_tick: u64 = 0;
    let mut prefix = FaultState::default();

    if !is_realized_controllable(thrusters, &prefix) {
        return Err(FaultScheduleError::UncontrollablePrefix { prefix_len: 0 });
    }

    for (idx, slot) in schedule.entries.iter().enumerate() {
        if idx < schedule.count {
            let Some(entry) = slot else {
                return Err(FaultScheduleError::MalformedSlots);
            };
            let jet = match entry.kind {
                FaultKind::StuckOn { jet } | FaultKind::FailedOff { jet } => jet,
            };
            if (jet as usize) >= NUM_THRUSTERS {
                return Err(FaultScheduleError::JetOutOfRange { index: idx, jet });
            }
            if idx > 0 && entry.trigger_tick < prev_tick {
                return Err(FaultScheduleError::UnsortedTicks { index: idx });
            }
            prev_tick = entry.trigger_tick;
            let bit = 1_u32 << jet;
            if (seen_jets & bit) != 0 {
                return Err(FaultScheduleError::DuplicateJet { jet });
            }
            seen_jets |= bit;
            match entry.kind {
                FaultKind::StuckOn { .. } => prefix.stuck_on_mask |= bit,
                FaultKind::FailedOff { .. } => prefix.failed_off_mask |= bit,
            }
            if !is_realized_controllable(thrusters, &prefix) {
                return Err(FaultScheduleError::UncontrollablePrefix {
                    prefix_len: idx + 1,
                });
            }
        } else if slot.is_some() {
            return Err(FaultScheduleError::MalformedSlots);
        }
    }
    Ok(())
}

/// Verifies the constructive nominal topology certificate for `state` on
/// `PLACEHOLDER_THRUSTERS`:
///
/// - `failed_off_mask` and `stuck_on_mask` are disjoint and within bits `0..16`.
/// - For every stuck-on jet, its co-located pod opposite is healthy (not failed-off).
/// - After reserving any stuck-on opposite pairs for nominal cancellation, at
///   least three axial opposite-pairs and three tangential opposite-pairs
///   remain intact, guaranteeing signed authority on all six wrench axes.
pub fn is_certified_controllable(state: &FaultState) -> bool {
    select_control_pairs(state).is_some()
}

fn select_control_pairs(state: &FaultState) -> Option<[(u8, u8); 6]> {
    if (state.failed_off_mask & !ALL_JETS_MASK) != 0 || (state.stuck_on_mask & !ALL_JETS_MASK) != 0
    {
        return None;
    }
    if (state.failed_off_mask & state.stuck_on_mask) != 0 {
        return None;
    }

    let mut reserved_mask: u32 = 0;
    for j in 0..NUM_THRUSTERS {
        let bit = 1_u32 << j;
        if (state.stuck_on_mask & bit) != 0 {
            let opp_bit = 1_u32 << (j ^ 1);
            if (state.failed_off_mask & opp_bit) != 0 || (state.stuck_on_mask & opp_bit) != 0 {
                return None;
            }
            reserved_mask |= bit | opp_bit;
        }
    }

    let unavailable = state.failed_off_mask | reserved_mask;
    let mut pairs = [(0_u8, 0_u8); 6];
    let mut count = 0_usize;

    let mut axial_ok = 0_usize;
    for &(p, q) in &AXIAL_PAIRS {
        let pair_mask = (1_u32 << p) | (1_u32 << q);
        if (unavailable & pair_mask) == 0 && axial_ok < 3 {
            pairs[count] = (p, q);
            count += 1;
            axial_ok += 1;
        }
    }
    if axial_ok < 3 {
        return None;
    }

    let mut tang_ok = 0_usize;
    for &(p, q) in &TANGENTIAL_PAIRS {
        let pair_mask = (1_u32 << p) | (1_u32 << q);
        if (unavailable & pair_mask) == 0 && tang_ok < 3 {
            pairs[count] = (p, q);
            count += 1;
            tang_ok += 1;
        }
    }
    if tang_ok < 3 {
        return None;
    }

    Some(pairs)
}

fn thruster_wrench6(t: &Thruster) -> [f64; 6] {
    let f = [
        t.force * t.direction[0],
        t.force * t.direction[1],
        t.force * t.direction[2],
    ];
    let tau = vec_cross(&t.position, &f);
    [f[0], f[1], f[2], tau[0], tau[1], tau[2]]
}

fn invert6(mut a: [[f64; 6]; 6]) -> Option<[[f64; 6]; 6]> {
    let mut inv = [[0.0_f64; 6]; 6];
    for (i, row) in inv.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for col in 0..6 {
        let mut pivot_row = col;
        let mut pivot_abs = a[col][col].abs();
        for (r, row) in a.iter().enumerate().skip(col + 1) {
            let v = row[col].abs();
            if v > pivot_abs {
                pivot_abs = v;
                pivot_row = r;
            }
        }
        if !pivot_abs.is_finite() || pivot_abs < 1e-9 {
            return None;
        }
        if pivot_row != col {
            a.swap(col, pivot_row);
            inv.swap(col, pivot_row);
        }
        let diag = a[col][col];
        for c in 0..6 {
            a[col][c] /= diag;
            inv[col][c] /= diag;
        }
        for r in 0..6 {
            if r == col {
                continue;
            }
            let factor = a[r][col];
            if factor == 0.0 {
                continue;
            }
            for c in 0..6 {
                a[r][c] -= factor * a[col][c];
                inv[r][c] -= factor * inv[col][c];
            }
        }
    }
    for row in &inv {
        for &val in row {
            if !val.is_finite() {
                return None;
            }
        }
    }
    Some(inv)
}

/// Verifies that the **realized** (possibly perturbed) thruster layout retains
/// a jointly reachable 6-dimensional neighborhood around zero wrench after
/// accounting for any active stuck-on jet(s):
///
/// - [`is_certified_controllable(state)`] holds, selecting 3 intact unreserved
///   axial opposite-pairs and 3 intact unreserved tangential opposite-pairs
///   (6 opposite-pairs `(p_i, q_i)`).
/// - Let `w_0` be the realized wrench of all active stuck-on jets plus their
///   co-located opposites (duty `1.0`), `w_mid = w_0 + sum_i 0.5 * (w_{p_i} + w_{q_i})`,
///   and `A` be the `6 x 6` matrix with columns `0.5 * (w_{p_i} - w_{q_i})`.
/// - The `6 x 6` system `A * delta = target - w_mid` is non-singular and
///   satisfies `||delta||_inf <= 1.0` (so `u_{p_i} = 0.5 + 0.5 * delta_i` and
///   `u_{q_i} = 0.5 - 0.5 * delta_i` lie in `[0, 1]`) for all 12 canonical
///   pure-axis targets `+/- REALIZED_FORCE_MARGIN_N * e_k` (`k = 0..3`) and
///   `+/- REALIZED_TORQUE_MARGIN_N_M * e_k` (`k = 3..6`). By convexity this
///   certifies the entire 6-DOF cross-polytope around `0` is jointly reachable.
pub fn is_realized_controllable(
    thrusters: &[Thruster; NUM_THRUSTERS],
    state: &FaultState,
) -> bool {
    let Some(pairs) = select_control_pairs(state) else {
        return false;
    };

    let mut w_mid = [0.0_f64; 6];
    for j in 0..NUM_THRUSTERS {
        if ((state.stuck_on_mask >> j) & 1) != 0 {
            let ws = thruster_wrench6(&thrusters[j]);
            let wo = thruster_wrench6(&thrusters[j ^ 1]);
            for k in 0..6 {
                w_mid[k] += ws[k] + wo[k];
            }
        }
    }

    let mut a = [[0.0_f64; 6]; 6];
    for (col, &(p, q)) in pairs.iter().enumerate() {
        let wp = thruster_wrench6(&thrusters[p as usize]);
        let wq = thruster_wrench6(&thrusters[q as usize]);
        for row in 0..6 {
            w_mid[row] += 0.5 * (wp[row] + wq[row]);
            a[row][col] = 0.5 * (wp[row] - wq[row]);
        }
    }

    let Some(a_inv) = invert6(a) else {
        return false;
    };

    for axis in 0..6 {
        let margin = if axis < 3 {
            REALIZED_FORCE_MARGIN_N
        } else {
            REALIZED_TORQUE_MARGIN_N_M
        };
        for sign in [-1.0_f64, 1.0_f64] {
            let mut rhs = [0.0_f64; 6];
            for k in 0..6 {
                rhs[k] = -w_mid[k];
            }
            rhs[axis] += sign * margin;

            for row in &a_inv {
                let mut delta_i = 0.0_f64;
                for c in 0..6 {
                    delta_i += row[c] * rhs[c];
                }
                if !delta_i.is_finite() || delta_i.abs() > 1.0 {
                    return false;
                }
            }
        }
    }
    true
}

/// Minimum required net positive and negative force authority per body axis
/// (N) on realized perturbed thrusters after cancelling any stuck-on jet.
pub const REALIZED_FORCE_MARGIN_N: f64 = 100.0;

/// Minimum required net positive and negative torque authority per body axis
/// (N m) on realized perturbed thrusters after cancelling any stuck-on jet.
pub const REALIZED_TORQUE_MARGIN_N_M: f64 = 100.0;

#[cfg(test)]
mod tests {
    use super::*;
    use spacebench_core::PLACEHOLDER_THRUSTERS;

    #[test]
    fn placeholder_layout_passes_realized_controllability_for_all_tier4_and_tier5_seeds() {
        for seed in 0..100_u64 {
            let mut rng4 = seed.wrapping_add(1);
            let sched4 = generate_faults(Tier::Tier4, &mut rng4);
            assert_eq!(sched4.count, 1);
            assert!(validate_fault_schedule(&sched4, &PLACEHOLDER_THRUSTERS).is_ok());

            let mut rng5 = seed.wrapping_add(10_000);
            let sched5 = generate_faults(Tier::Tier5, &mut rng5);
            assert!(sched5.count == 2 || sched5.count == 3);
            assert!(validate_fault_schedule(&sched5, &PLACEHOLDER_THRUSTERS).is_ok());
        }
    }

    #[test]
    fn losing_both_plus_y_thrusters_fails_controllability_certificate() {
        let state = FaultState {
            failed_off_mask: (1 << 10) | (1 << 14),
            stuck_on_mask: 0,
        };
        assert!(!is_certified_controllable(&state));
        assert!(!is_realized_controllable(&PLACEHOLDER_THRUSTERS, &state));
    }

    #[test]
    fn collinear_thrusters_fail_realized_6dof_certificate() {
        let mut degenerate = PLACEHOLDER_THRUSTERS;
        for t in &mut degenerate {
            t.direction = [1.0, 0.0, 0.0];
            t.position = [0.0, 0.0, 0.0];
        }
        assert!(!is_realized_controllable(
            &degenerate,
            &FaultState::default()
        ));
    }
}
