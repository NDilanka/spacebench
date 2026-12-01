//! Explicit estimated vehicle/station geometry, approach corridor, keep-out
//! sphere, hold points, and deterministic swept tick-interval contact/collision
//! detection.
//!
//! Geometry proxies are explicitly labelled `ESTIMATE` or `PROVISIONAL`. They
//! do not model measured Dragon/ISS hull shapes, petals, or capture latching.

use crate::frames::{quat_normalize, relative_ring_kinematics, vec_dot, vec_norm, vec_sub};
use crate::orbit::{TargetMotion, target_pose};
use spacebench_core::{Quat, State, Vec3};

/// ESTIMATE. Active docking ring centre in chaser body frame (m).
pub const ESTIMATE_CHASER_RING_BODY_M: Vec3 = [4.0, 0.0, 0.0];

/// ESTIMATE. Passive docking ring centre expressed in `D` axes starting at
/// the station centre of mass (m). Distinct from the station CoM where the
/// 200 m keep-out sphere and station hull sphere are centred.
pub const ESTIMATE_TARGET_RING_IN_D_M: Vec3 = [-5.0, 0.0, 0.0];

/// ESTIMATE. Bounding chaser hull sphere radius centred at chaser CoM (m).
pub const ESTIMATE_CHASER_HULL_RADIUS_M: f64 = 2.0;

/// ESTIMATE. Finite active/passive ring contact aperture radius (m).
/// Declared geometric proxy for first contact; does not model petal capture.
pub const ESTIMATE_RING_CAPTURE_APERTURE_M: f64 = 0.65;

/// ESTIMATE. Station hull exclusion sphere radius centred at the target
/// reference centre (m), behind the passive docking ring.
pub const ESTIMATE_STATION_HULL_RADIUS_M: f64 = 4.5;

/// Keep-out sphere radius centred at the station reference centre (m), per
/// `DESIGN.md` section 4.2. Entry inside 200 m is permitted only within the
/// approach corridor.
pub const KEEP_OUT_SPHERE_RADIUS_M: f64 = 200.0;

/// Approach hold point ring ranges (m), per `DESIGN.md` section 4.2.
pub const HOLD_RANGES_M: [f64; 3] = [250.0, 30.0, 10.0];

/// PROVISIONAL approach corridor half-angle (15 degrees in radians).
pub const PROVISIONAL_CORRIDOR_HALF_ANGLE_RAD: f64 = 0.261_799_387_799_149_4;

/// PROVISIONAL non-zero terminal corridor radius near the passive ring (m).
pub const PROVISIONAL_CORRIDOR_TERMINAL_RADIUS_M: f64 = 1.5;

/// PROVISIONAL maximum allowable ring range before corridor/range breach (m).
pub const PROVISIONAL_MAX_RANGE_M: f64 = 350.0;

/// Geometric parameters defining docking contact, hull collision, keep-out
/// sphere, and approach corridor boundaries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockGeometry {
    /// Active ring offset from chaser CoM in chaser body frame (m).
    pub chaser_ring_body_m: Vec3,
    /// Passive ring offset from station centre in target frame `D` (m).
    pub target_ring_in_d_m: Vec3,
    /// Chaser hull proxy radius (m).
    pub chaser_hull_radius_m: f64,
    /// Finite ring contact proxy radius (m).
    pub ring_capture_aperture_m: f64,
    /// Station hull proxy radius centred at station CoM (m).
    pub station_hull_radius_m: f64,
    /// Keep-out sphere radius centred at station CoM (m).
    pub keep_out_sphere_radius_m: f64,
    /// Approach corridor cone half-angle (rad).
    pub corridor_half_angle_rad: f64,
    /// Terminal corridor radius added at zero range (m).
    pub corridor_terminal_radius_m: f64,
    /// Outer allowed ring range (m).
    pub max_range_m: f64,
}

/// Default estimated and provisional docking geometry for Build Step 2.
pub const DEFAULT_GEOMETRY: DockGeometry = DockGeometry {
    chaser_ring_body_m: ESTIMATE_CHASER_RING_BODY_M,
    target_ring_in_d_m: ESTIMATE_TARGET_RING_IN_D_M,
    chaser_hull_radius_m: ESTIMATE_CHASER_HULL_RADIUS_M,
    ring_capture_aperture_m: ESTIMATE_RING_CAPTURE_APERTURE_M,
    station_hull_radius_m: ESTIMATE_STATION_HULL_RADIUS_M,
    keep_out_sphere_radius_m: KEEP_OUT_SPHERE_RADIUS_M,
    corridor_half_angle_rad: PROVISIONAL_CORRIDOR_HALF_ANGLE_RAD,
    corridor_terminal_radius_m: PROVISIONAL_CORRIDOR_TERMINAL_RADIUS_M,
    max_range_m: PROVISIONAL_MAX_RANGE_M,
};

/// Earliest geometric boundary event detected within a single simulation tick.
///
/// Authoritative within-tick trajectory at fraction `f in [0.0, 1.0]`:
/// - `position(f)` and `velocity(f)` and `angular_velocity(f)` are linearly
///   interpolated between `prev_state` and `next_state`.
/// - `attitude(f)` uses shortest-arc normalized linear interpolation (NLERP)
///   between `prev_state.attitude` and `next_state.attitude`.
/// - Target pose is evaluated directly via `target_pose(target_motion, prev_state.tick, f, dt)`.
///
/// The same interpolated state at `fraction` is passed to [`crate::contact::sample_from_kinematics`].
///
/// Bounded collision surface:
/// - `HullCollision`: chaser-CoM vs station-CoM sphere overlap
///   (`||p_chaser - p_station|| <= chaser_hull_radius_m + station_hull_radius_m`),
///   or active ring crossing `d_x >= 0` within the finite frontal station disc
///   (`ring_capture_aperture_m < r_lat <= station_hull_radius_m + chaser_hull_radius_m`).
/// - `RingContact`: active ring crossing `d_x >= 0` with `r_lat <= ring_capture_aperture_m`
///   (and no earlier/coincident `HullCollision`).
/// - `CorridorBreach`: chaser CoM inside keep-out sphere outside approach corridor,
///   active ring crossing `d_x >= 0` outside the frontal station disc, or `range > max_range_m`.
///
/// Tie-break precedence at equal tick fraction (within `1e-12`):
/// `HullCollision` beats `CorridorBreach`, which beats `RingContact`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SweepHit {
    /// No terminal geometric boundary crossed during the tick.
    None,
    /// Active ring crossed the passive ring contact plane within the finite
    /// capture aperture without an earlier hull collision.
    RingContact { fraction: f64 },
    /// Chaser hull proxy intersected the station hull proxy or frontal disc.
    HullCollision { fraction: f64 },
    /// Chaser exited the approach corridor inside the keep-out sphere or
    /// exceeded `max_range_m`.
    CorridorBreach { fraction: f64 },
}

/// Evaluates the authoritative interpolated chaser [`State`] at fraction
/// `f in [0.0, 1.0]` between `prev_state` and `next_state`.
pub fn interpolate_state(prev_state: &State, next_state: &State, fraction: f64) -> State {
    let f = fraction.clamp(0.0, 1.0);
    let one_minus_f = 1.0 - f;

    let lerp3 = |a: &Vec3, b: &Vec3| -> Vec3 {
        [
            one_minus_f * a[0] + f * b[0],
            one_minus_f * a[1] + f * b[1],
            one_minus_f * a[2] + f * b[2],
        ]
    };

    // Shortest-arc NLERP on attitude quaternions.
    let q0 = prev_state.attitude;
    let q1 = next_state.attitude;
    let dot = q0[0] * q1[0] + q0[1] * q1[1] + q0[2] * q1[2] + q0[3] * q1[3];
    let q1_aligned: Quat = if dot < 0.0 {
        [-q1[0], -q1[1], -q1[2], -q1[3]]
    } else {
        q1
    };
    let blended = [
        one_minus_f * q0[0] + f * q1_aligned[0],
        one_minus_f * q0[1] + f * q1_aligned[1],
        one_minus_f * q0[2] + f * q1_aligned[2],
        one_minus_f * q0[3] + f * q1_aligned[3],
    ];

    State {
        tick: prev_state.tick,
        position: lerp3(&prev_state.position, &next_state.position),
        velocity: lerp3(&prev_state.velocity, &next_state.velocity),
        attitude: quat_normalize(&blended),
        angular_velocity: lerp3(&prev_state.angular_velocity, &next_state.angular_velocity),
    }
}

/// Signed margin (m) inside the approach corridor and range envelope.
///
/// Positive when safely inside; negative when breached. `station_center_dist_m`
/// is the chaser CoM distance from station CoM. Outside the 200 m keep-out
/// sphere, lateral corridor breach is not triggered unless `range > max_range_m`;
/// inside the keep-out sphere, entry is authorized only within the corridor.
pub fn corridor_margin_m(
    geometry: &DockGeometry,
    d_ring_d: &Vec3,
    station_center_dist_m: f64,
) -> f64 {
    let range = -d_ring_d[0];
    let range_margin = geometry.max_range_m - range;
    if station_center_dist_m > geometry.keep_out_sphere_radius_m {
        return range_margin;
    }
    let positive_range = if range > 0.0 { range } else { 0.0 };
    let allowed_lat = geometry.corridor_terminal_radius_m
        + positive_range * libm::tan(geometry.corridor_half_angle_rad);
    let r_lat = libm::hypot(d_ring_d[1], d_ring_d[2]);
    let lat_margin = allowed_lat - r_lat;
    if lat_margin < range_margin {
        lat_margin
    } else {
        range_margin
    }
}

fn eval_sweep_point(
    geometry: &DockGeometry,
    prev_state: &State,
    next_state: &State,
    target_motion: &TargetMotion,
    dt: f64,
    fraction: f64,
) -> (Vec3, f64, f64) {
    let state = interpolate_state(prev_state, next_state, fraction);
    let tp = target_pose(target_motion, prev_state.tick, fraction, dt);
    let kin = relative_ring_kinematics(
        &state,
        &geometry.chaser_ring_body_m,
        &tp,
        &geometry.target_ring_in_d_m,
    );
    let com_dist = vec_norm(&vec_sub(&state.position, &tp.position_i));
    let margin = corridor_margin_m(geometry, &kin.d_ring_d, com_dist);
    (kin.d_ring_d, com_dist, margin)
}

fn find_earliest_crossing<P>(mut pred: P) -> Option<f64>
where
    P: FnMut(f64) -> bool,
{
    if pred(0.0) {
        return Some(0.0);
    }
    let mut lo = 0.0_f64;
    for i in 1..=SWEEP_SUBSAMPLES {
        let hi = (i as f64) / (SWEEP_SUBSAMPLES as f64);
        if pred(hi) {
            let mut a = lo;
            let mut b = hi;
            for _ in 0..SWEEP_BISECTION_ITERS {
                let mid = 0.5 * (a + b);
                if pred(mid) {
                    b = mid;
                } else {
                    a = mid;
                }
            }
            return Some(b);
        }
        lo = hi;
    }
    None
}

fn earliest_com_sphere_overlap(
    geometry: &DockGeometry,
    prev_state: &State,
    next_state: &State,
    target_motion: &TargetMotion,
    dt: f64,
) -> Option<f64> {
    let hull_sum = geometry.chaser_hull_radius_m + geometry.station_hull_radius_m;
    let r2 = hull_sum * hull_sum;
    let tp0 = target_pose(target_motion, prev_state.tick, 0.0, dt);
    let tp1 = target_pose(target_motion, prev_state.tick, 1.0, dt);
    let p0 = vec_sub(&prev_state.position, &tp0.position_i);
    let p1 = vec_sub(&next_state.position, &tp1.position_i);
    if vec_dot(&p0, &p0) <= r2 {
        return Some(0.0);
    }
    let dp = vec_sub(&p1, &p0);
    let a = vec_dot(&dp, &dp);
    if a == 0.0 {
        return None;
    }
    // Use orthogonal closest-approach decomposition around the unconstrained
    // minimizer f_min = -dot(p0, dp) / dot(dp, dp) so exact grazing tangencies
    // never suffer catastrophic cancellation from b^2 - a * (|p0|^2 - r^2).
    let f_min = -vec_dot(&p0, &dp) / a;
    if f_min <= 0.0 {
        return None;
    }
    let f_clamped = if f_min < 1.0 { f_min } else { 1.0 };
    let closest = [
        p0[0] + f_clamped * dp[0],
        p0[1] + f_clamped * dp[1],
        p0[2] + f_clamped * dp[2],
    ];
    if vec_dot(&closest, &closest) > r2 {
        return None;
    }
    let p_min = [
        p0[0] + f_min * dp[0],
        p0[1] + f_min * dp[1],
        p0[2] + f_min * dp[2],
    ];
    let d_min_sq = vec_dot(&p_min, &p_min);
    let margin_sq = if r2 > d_min_sq { r2 - d_min_sq } else { 0.0 };
    let f_entry = f_min - libm::sqrt(margin_sq / a);
    Some(f_entry.clamp(0.0, 1.0))
}

fn min_opt(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if x < y { x } else { y }),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

/// Sweeps the interval `[0.0, 1.0]` between `prev_state` and `next_state`
/// using the authoritative deterministic collision/contact detector to locate
/// the earliest geometric event in the tick.
///
/// Authoritative detection model on `[0.0, 1.0]`:
/// - **Start-on-boundary (`f == 0.0`):** if a boundary condition already holds
///   at `f == 0.0`, it triggers immediately at `fraction = 0.0` subject to the
///   tie-break precedence (`HullCollision > CorridorBreach > RingContact`).
/// - **CoM-to-CoM hull sphere overlap:** checked analytically on `[0.0, 1.0]`
///   using the exact quadratic distance between linear `p_chaser(f)` and
///   `p_station` (for stationary target CoM, catching even exact grazing
///   tangencies between grid points).
/// - **Ring plane, frontal disc, and corridor boundaries:** sampled on a fixed
///   uniform deterministic grid (`SWEEP_SUBSAMPLES = 8` sub-intervals, `0.625 ms`
///   at `DT = 0.005 s`), bisecting the earliest crossing bracket for
///   `SWEEP_BISECTION_ITERS = 40` iterations. This sampled-grid + bisection
///   procedure is the authoritative contract for non-quadratic rotating-frame
///   boundaries; sub-tick excursions strictly shorter than `dt / 8` that stay
///   safe at all 9 grid points are outside the sampled-grid model.
/// - **Numerical ties:** events whose earliest fractions are within `SWEEP_TIE_EPS`
///   (`1e-12`) break ties by `HullCollision > CorridorBreach > RingContact`.
pub fn sweep_tick(
    geometry: &DockGeometry,
    prev_state: &State,
    next_state: &State,
    target_motion: &TargetMotion,
    dt: f64,
) -> SweepHit {
    let hull_sum = geometry.chaser_hull_radius_m + geometry.station_hull_radius_m;

    let mut hull_hit = earliest_com_sphere_overlap(geometry, prev_state, next_state, target_motion, dt);
    let mut corridor_hit = find_earliest_crossing(|f| {
        let (_, _, margin) =
            eval_sweep_point(geometry, prev_state, next_state, target_motion, dt, f);
        margin < 0.0
    });
    let mut ring_hit: Option<f64> = None;

    if let Some(f_plane) = find_earliest_crossing(|f| {
        let (d_ring_d, _, _) =
            eval_sweep_point(geometry, prev_state, next_state, target_motion, dt, f);
        d_ring_d[0] >= 0.0
    }) {
        let (d_ring_d, _, _) =
            eval_sweep_point(geometry, prev_state, next_state, target_motion, dt, f_plane);
        let r_lat = libm::hypot(d_ring_d[1], d_ring_d[2]);
        if r_lat <= geometry.ring_capture_aperture_m {
            ring_hit = min_opt(ring_hit, Some(f_plane));
        } else if r_lat <= hull_sum {
            hull_hit = min_opt(hull_hit, Some(f_plane));
        } else {
            corridor_hit = min_opt(corridor_hit, Some(f_plane));
        }
    }

    // Select earliest event with tie-break precedence:
    // HullCollision > CorridorBreach > RingContact within SWEEP_TIE_EPS.
    let mut best = SweepHit::None;
    let mut best_f = f64::INFINITY;

    if let Some(fh) = hull_hit {
        best = SweepHit::HullCollision { fraction: fh };
        best_f = fh;
    }
    if let Some(fc) = corridor_hit
        && fc + SWEEP_TIE_EPS < best_f
    {
        best = SweepHit::CorridorBreach { fraction: fc };
        best_f = fc;
    }
    if let Some(fr) = ring_hit
        && fr + SWEEP_TIE_EPS < best_f
    {
        best = SweepHit::RingContact { fraction: fr };
    }
    best
}

/// Fixed uniform deterministic sub-interval count used by [`sweep_tick`].
pub const SWEEP_SUBSAMPLES: usize = 8;

/// Fixed bisection iteration count used by [`sweep_tick`].
pub const SWEEP_BISECTION_ITERS: usize = 40;

/// Fraction tie-break window used by [`sweep_tick`].
pub const SWEEP_TIE_EPS: f64 = 1e-12;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::{quat_from_axis_angle, quat_mul};
    use spacebench_core::DT;

    fn static_target() -> TargetMotion {
        TargetMotion {
            orbital_dynamics: false,
            mean_motion_rad_s: 0.0,
            tumble_axis_h: [0.0, 0.0, 1.0],
            tumble_rate_rad_s: 0.0,
        }
    }

    #[test]
    fn passing_tilt_at_contact_never_triggers_false_hull_collision() {
        let tm = static_target();
        let tp = target_pose(&tm, 0, 0.0, DT);
        // Pitch = 4 deg, yaw = 4 deg independently; ring crossing d_x = 0 at f = 0.5.
        let q_rel = quat_mul(
            &quat_from_axis_angle(&[0.0, 0.0, 1.0], 4.0_f64.to_radians()),
            &quat_from_axis_angle(&[0.0, 1.0, 0.0], 4.0_f64.to_radians()),
        );
        let q_b = quat_mul(&tp.attitude_d_to_i, &q_rel);
        let r_chaser_d = crate::frames::quat_rotate(&q_rel, &ESTIMATE_CHASER_RING_BODY_M);
        let com_d0 = [
            ESTIMATE_TARGET_RING_IN_D_M[0] - 0.0002 - r_chaser_d[0],
            -r_chaser_d[1],
            -r_chaser_d[2],
        ];
        let com_d1 = [
            ESTIMATE_TARGET_RING_IN_D_M[0] + 0.0002 - r_chaser_d[0],
            -r_chaser_d[1],
            -r_chaser_d[2],
        ];
        let s0 = State {
            tick: 0,
            position: crate::frames::quat_rotate(&tp.attitude_d_to_i, &com_d0),
            velocity: crate::frames::quat_rotate(&tp.attitude_d_to_i, &[0.08, 0.0, 0.0]),
            attitude: q_b,
            angular_velocity: [0.0; 3],
        };
        let s1 = State {
            tick: 1,
            position: crate::frames::quat_rotate(&tp.attitude_d_to_i, &com_d1),
            ..s0
        };
        match sweep_tick(&DEFAULT_GEOMETRY, &s0, &s1, &tm, DT) {
            SweepHit::RingContact { fraction } => {
                assert!((fraction - 0.5).abs() < 1e-6, "fraction={fraction}");
            }
            other => panic!("expected RingContact, got {other:?}"),
        }
    }

    #[test]
    fn outside_frontal_disc_plane_crossing_is_corridor_breach_not_hull() {
        let tm = static_target();
        let tp = target_pose(&tm, 0, 0.0, DT);
        // Far lateral ring crossing (250 m off axis, outside keep-out sphere and frontal disc).
        let s0 = State {
            tick: 0,
            position: crate::frames::quat_rotate(&tp.attitude_d_to_i, &[-9.001, 250.0, 0.0]),
            velocity: crate::frames::quat_rotate(&tp.attitude_d_to_i, &[0.4, 0.0, 0.0]),
            attitude: tp.attitude_d_to_i,
            angular_velocity: [0.0; 3],
        };
        let s1 = State {
            tick: 1,
            position: crate::frames::quat_rotate(&tp.attitude_d_to_i, &[-8.999, 250.0, 0.0]),
            ..s0
        };
        assert!(matches!(
            sweep_tick(&DEFAULT_GEOMETRY, &s0, &s1, &tm, DT),
            SweepHit::CorridorBreach { .. }
        ));
    }

    #[test]
    fn analytic_com_sphere_catches_mid_tick_tangency() {
        let tm = static_target();
        let geom = DockGeometry {
            chaser_ring_body_m: [0.0, 0.0, 0.0],
            corridor_terminal_radius_m: 15.0,
            ..DEFAULT_GEOMETRY
        };
        let hull_sum = geom.chaser_hull_radius_m + geom.station_hull_radius_m;
        // Exact off-grid grazing tangency at f = 0.3 (not on the 8-interval grid k/8):
        // [-6.5, -0.3, 0] -> [-6.5, 0.7, 0] touches radius 6.5 m at f = 0.3.
        let tp = target_pose(&tm, 0, 0.0, DT);
        let p0 = crate::frames::quat_rotate(&tp.attitude_d_to_i, &[-hull_sum, -0.3, 0.0]);
        let p1 = crate::frames::quat_rotate(&tp.attitude_d_to_i, &[-hull_sum, 0.7, 0.0]);
        let s0 = State {
            tick: 0,
            position: p0,
            velocity: [0.0; 3],
            attitude: tp.attitude_d_to_i,
            angular_velocity: [0.0; 3],
        };
        let s1 = State {
            tick: 1,
            position: p1,
            ..s0
        };
        match sweep_tick(&geom, &s0, &s1, &tm, DT) {
            SweepHit::HullCollision { fraction } => {
                assert!((fraction - 0.3).abs() < 1e-12, "fraction={fraction}");
            }
            other => panic!("expected exact tangent HullCollision at f=0.3, got {other:?}"),
        }

        // Nearby miss outside the hull sphere by 1e-6 m must not trigger a false hit.
        let pm0 = crate::frames::quat_rotate(&tp.attitude_d_to_i, &[-(hull_sum + 1e-6), -0.3, 0.0]);
        let pm1 = crate::frames::quat_rotate(&tp.attitude_d_to_i, &[-(hull_sum + 1e-6), 0.7, 0.0]);
        let sm0 = State {
            position: pm0,
            ..s0
        };
        let sm1 = State {
            position: pm1,
            ..s1
        };
        assert_eq!(sweep_tick(&geom, &sm0, &sm1, &tm, DT), SweepHit::None);
    }
}
