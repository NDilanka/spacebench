//! Explicit estimated vehicle/station geometry, approach corridor, keep-out
//! sphere, hold points, and deterministic swept tick-interval contact/collision
//! detection.
//!
//! Geometry proxies are explicitly labelled `ESTIMATE` or `PROVISIONAL`. They
//! do not model measured Dragon/ISS hull shapes, petals, or capture latching.

use crate::orbit::TargetMotion;
use spacebench_core::{State, Vec3};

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
    let _ = (prev_state, next_state, fraction);
    todo!("order 2.2: implement interpolate_state")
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
    let _ = (geometry, d_ring_d, station_center_dist_m);
    todo!("order 2.2: implement corridor_margin_m")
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
    let _ = (geometry, prev_state, next_state, target_motion, dt);
    todo!("order 2.2: implement sweep_tick")
}

/// Fixed uniform deterministic sub-interval count used by [`sweep_tick`].
pub const SWEEP_SUBSAMPLES: usize = 8;

/// Fixed bisection iteration count used by [`sweep_tick`].
pub const SWEEP_BISECTION_ITERS: usize = 40;

/// Fraction tie-break window used by [`sweep_tick`].
pub const SWEEP_TIE_EPS: f64 = 1e-12;
