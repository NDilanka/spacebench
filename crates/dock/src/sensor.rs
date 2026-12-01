//! Fixed-cadence (`10 Hz`) cached, quantized pilot display and Madonna et al.
//! (2025, Tables 3 & 4) range-dependent navigation sensor model.
//!
//! Both the classical reference pilot and future LLM text pilots consume the
//! exact same quantized [`PilotDisplay`] fields.
//!
//! # Channel Provenance
//!
//! - **Lidar range & lateral offset (`range_m`, `lateral_offset_d_m`):**
//!   true relative ring coordinates on idealised Tiers 1–2; perturbed by
//!   Madonna et al. Tables 3 & 4 range-dependent Gaussian noise on Tiers 3–6,
//!   quantized to `pos_m_quantum`.
//! - **Relative velocity (`closing_speed_m_s`, `lateral_velocity_d_m_s`):**
//!   quantized true ring velocity on Tiers 1–2; causal alpha-beta navigation
//!   filter driven strictly by noisy lidar position samples on Tiers 3–6.
//!   At tick 0 on noisy tiers, the filter initializes position from the first
//!   noisy sample and velocity to `[0.0, 0.0, 0.0]`; finite-difference velocity
//!   updates begin at the second sensor sample (`tick = sensor_period_ticks`).
//! - **Relative attitude (`roll_deg`, `pitch_deg`, `yaw_deg`):**
//!   intrinsic 3-2-1 Euler angles from `R_rel`, noise-free on Tiers 1–2 and
//!   perturbed by `MADONNA_ATTITUDE_SIGMA_DEG` per axis on Tiers 3–6,
//!   quantized to `angle_deg_quantum`.
//! - **Relative angular rate (`rel_rate_body_deg_s`):**
//!   quantized true `omega_rel_body` on Tiers 1–2; causal nav filter estimate
//!   from noisy relative attitude samples on Tiers 3–6 (initialized to zero at
//!   tick 0, updated from `tick = sensor_period_ticks` onward).
//! - **Onboard gyro (`body_gyro_deg_s`):**
//!   chaser inertial angular rate `omega_B` in body frame; noise-free on
//!   Tiers 1–2 and perturbed by `PROVISIONAL_GYRO_SIGMA_DEG_S` per axis on
//!   Tiers 3–6, quantized to `rate_deg_s_quantum`.
//! - **Measured Hill basis (`hill_basis_in_body`):**
//!   `Some` when `orbital_dynamics` is active (Tier 6), `None` otherwise.
//!   Provides measured unit `e_R` and `e_N` in chaser body coordinates
//!   (perturbed by `MADONNA_ATTITUDE_SIGMA_DEG` small-angle rotation on noisy
//!   tiers, re-orthonormalized, and quantized to `unit_vec_quantum`), so
//!   `e_T = e_N x e_R` is recoverable and `gyro - rel_rate - n * e_N`
//!   estimates target tumble rate without revealing the true tumble axis.
//! - **Corridor margin (`measured_corridor_margin_m`):**
//!   computed strictly from measured range/lateral offset, never raw truth.
//! - **Observable actuator alarm (`actuator_alarm`):**
//!   computed strictly from measured gyro rate changes versus nominal expected
//!   angular impulse from the pilot's `requested_mask`, debounced across
//!   consecutive sensor ticks. Never reads `actual_mask`, `FaultState`, or
//!   `FaultSchedule`.
//! - **Public referee metadata:**
//!   `tick`, `remaining_impulse_n_s`, `holds_completed`, `zone`,
//!   `last_turn_ticks`, and `last_interrupt` are truth-derived public referee
//!   announcements, always current on [`PilotDisplay`] even when
//!   `measurement_tick < tick`.

use crate::events::{InterruptReason, Zone};
use crate::frames::{
    quat_from_axis_angle, quat_mul, quat_normalize, quat_rotate, quat_rotate_inv, quat_to_euler_321,
    relative_ring_kinematics, vec_add, vec_norm, vec_sub,
};
use crate::geometry::corridor_margin_m;
use crate::orbit::{HillFrame, TargetPose};
use crate::scenario::{PublicBrief, standard_normal};
use spacebench_core::{Mat3, State, Vec3, thruster_wrench};

const RAD_TO_DEG: f64 = 180.0 / core::f64::consts::PI;
const DEG_TO_RAD: f64 = core::f64::consts::PI / 180.0;

/// Causal alpha-beta nav filter gains on noisy tiers (10 Hz cadence).
const NAV_ALPHA_POS: f64 = 0.55;
const NAV_BETA_POS: f64 = 0.18;
const NAV_ALPHA_ATT: f64 = 0.55;
const NAV_BETA_ATT: f64 = 0.18;

/// Threshold for observable gyro-vs-commanded rate-change mismatch (rad/s per 0.1 s).
const ACTUATOR_MISMATCH_RAD_S: f64 = 0.0008;

/// Consecutive mismatched sensor intervals required to raise `actuator_alarm`.
const ACTUATOR_MISMATCH_DEBOUNCE: u32 = 3;

/// Madonna et al. Table 3 lateral lidar noise intercept `a_perp` (m).
pub const MADONNA_LATERAL_A_M: f64 = 0.000_750_2;

/// Madonna et al. Table 3 lateral lidar noise slope `b_perp` (dimensionless).
pub const MADONNA_LATERAL_B: f64 = 0.000_509_5;

/// Madonna et al. Table 3 line-of-sight lidar noise intercept `a_los` (m).
pub const MADONNA_LOS_A_M: f64 = -0.033_52;

/// Madonna et al. Table 3 line-of-sight lidar noise coefficient `b_los` (m).
pub const MADONNA_LOS_B_M: f64 = 0.038_58;

/// Madonna et al. Table 3 line-of-sight power exponent.
pub const MADONNA_LOS_EXP: f64 = 0.24;

/// Explicit benchmark range floor `R_eff = max(R, 1.0 m)` because Madonna's
/// LOS power fit becomes negative below `0.557 m`. Gives near-contact floors
/// of `1.260 mm` lateral and `5.060 mm` LOS.
pub const MADONNA_MIN_RANGE_FLOOR_M: f64 = 1.0;

/// Madonna et al. Table 3/4 per-axis 3-2-1 attitude noise `1 sigma` (deg).
pub const MADONNA_ATTITUDE_SIGMA_DEG: f64 = 0.17;

/// PROVISIONAL onboard gyro per-axis noise `1 sigma` on noisy tiers (deg/s).
pub const PROVISIONAL_GYRO_SIGMA_DEG_S: f64 = 0.01;

/// Fixed sensor sampling period in simulation ticks (`20 * 0.005 s = 0.1 s`, 10 Hz).
pub const SENSOR_PERIOD_TICKS: u32 = 20;

/// Quantization step sizes applied to [`PilotDisplay`] values so the classical
/// pilot and textual LLM display see identical rounded numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayPrecision {
    /// Position / range / corridor margin quantum (m).
    pub pos_m_quantum: f64,
    /// Velocity quantum (m/s).
    pub vel_m_s_quantum: f64,
    /// Angle quantum (deg).
    pub angle_deg_quantum: f64,
    /// Angular rate quantum (deg/s).
    pub rate_deg_s_quantum: f64,
    /// Unit direction component quantum (dimensionless).
    pub unit_vec_quantum: f64,
    /// Remaining impulse quantum (N s).
    pub impulse_n_s_quantum: f64,
}

/// Default quantized display precision shared by all pilots.
pub const DEFAULT_DISPLAY_PRECISION: DisplayPrecision = DisplayPrecision {
    pos_m_quantum: 1e-4,
    vel_m_s_quantum: 1e-4,
    angle_deg_quantum: 1e-3,
    rate_deg_s_quantum: 1e-3,
    unit_vec_quantum: 1e-4,
    impulse_n_s_quantum: 1.0,
};

/// Measured circular-orbit Hill frame basis expressed in chaser body
/// coordinates (`e_T = e_N x e_R`). Present on Tier 6 (`orbital_dynamics == true`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HillBasisBody {
    /// Measured radial-out unit vector `e_R` in chaser body frame.
    pub e_r_body: Vec3,
    /// Measured orbit-normal unit vector `e_N` in chaser body frame.
    pub e_n_body: Vec3,
}

/// Cached navigation measurements captured on the fixed [`SENSOR_PERIOD_TICKS`]
/// cadence (including tick 0), separate from live public turn metadata.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CachedNavMeasurement {
    /// Tick at which these sensor measurements were captured.
    pub measurement_tick: u64,
    /// Whether navigation measurements are valid.
    pub valid: bool,
    /// Measured axial ring range `-d_ring_d[0]` (m).
    pub range_m: f64,
    /// Measured lateral ring offset `[d_y, d_z]` in docking frame `D` (m).
    pub lateral_offset_d_m: [f64; 2],
    /// Measured closing speed `+u_ring_d[0]` (m/s).
    pub closing_speed_m_s: f64,
    /// Measured lateral ring velocity `[u_y, u_z]` in `D` (m/s).
    pub lateral_velocity_d_m_s: [f64; 2],
    /// Measured relative 3-2-1 roll angle (deg).
    pub roll_deg: f64,
    /// Measured relative 3-2-1 pitch angle (deg).
    pub pitch_deg: f64,
    /// Measured relative 3-2-1 yaw angle (deg).
    pub yaw_deg: f64,
    /// Measured relative angular rate in body frame (deg/s).
    pub rel_rate_body_deg_s: Vec3,
    /// Measured chaser body angular rate relative to `I` from onboard gyro (deg/s).
    pub body_gyro_deg_s: Vec3,
    /// Measured Hill basis `(e_R, e_N)` in chaser body frame when orbital dynamics are active.
    pub hill_basis_in_body: Option<HillBasisBody>,
    /// Corridor margin (m) computed strictly from measured position.
    pub measured_corridor_margin_m: f64,
    /// Debounced observable actuator-response mismatch alarm (never leaks jet ID).
    pub actuator_alarm: bool,
}

/// Live public referee metadata combined with [`CachedNavMeasurement`] to form
/// a [`PilotDisplay`]. Always reflects the current tick and previous turn even
/// when `measurement_tick < tick`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayMetadata {
    /// Current simulation tick.
    pub tick: u64,
    /// Remaining impulse budget (N s), quantized in [`build_display`].
    pub remaining_impulse_n_s: f64,
    /// Public hold-point settled flags for `[250 m, 30 m, 10 m]`.
    pub holds_completed: [bool; 3],
    /// Current public approach zone classification.
    pub zone: Zone,
    /// Elapsed simulation ticks executed during the previous turn.
    pub last_turn_ticks: u32,
    /// Reason the previous turn ended.
    pub last_interrupt: InterruptReason,
}

/// The sole observation given to any pilot (classical or LLM).
///
/// Every floating-point field is quantized to [`DisplayPrecision`]. Navigation
/// channels update strictly on the fixed [`SENSOR_PERIOD_TICKS`] cadence
/// (including tick 0) regardless of how many times `Episode::observe(&self)` is
/// called, while `tick` and public turn metadata are always current.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PilotDisplay {
    /// Current simulation tick.
    pub tick: u64,
    /// Tick at which the navigation measurements were captured (`<= tick`).
    pub measurement_tick: u64,
    /// `true` on noise-free Tiers 1 and 2, explicitly labelled idealised.
    pub idealised: bool,
    /// Whether navigation measurements are valid.
    pub valid: bool,
    /// Measured axial ring range `-d_ring_d[0]` (m).
    pub range_m: f64,
    /// Measured lateral ring offset `[d_y, d_z]` in docking frame `D` (m).
    pub lateral_offset_d_m: [f64; 2],
    /// Measured closing speed `+u_ring_d[0]` (m/s), from causal nav filter on noisy tiers.
    pub closing_speed_m_s: f64,
    /// Measured lateral ring velocity `[u_y, u_z]` in `D` (m/s).
    pub lateral_velocity_d_m_s: [f64; 2],
    /// Measured relative 3-2-1 roll angle (deg).
    pub roll_deg: f64,
    /// Measured relative 3-2-1 pitch angle (deg).
    pub pitch_deg: f64,
    /// Measured relative 3-2-1 yaw angle (deg).
    pub yaw_deg: f64,
    /// Measured relative angular rate in body frame (deg/s).
    pub rel_rate_body_deg_s: Vec3,
    /// Measured chaser body angular rate relative to `I` from onboard gyro (deg/s).
    pub body_gyro_deg_s: Vec3,
    /// Measured Hill basis `(e_R, e_N)` in chaser body frame when orbital
    /// dynamics are active (`Some` on Tier 6, `None` otherwise).
    pub hill_basis_in_body: Option<HillBasisBody>,
    /// Indicated remaining impulse budget (N s) [public referee metadata].
    pub remaining_impulse_n_s: f64,
    /// Hold-point settled flags for `[250 m, 30 m, 10 m]` [public referee metadata].
    pub holds_completed: [bool; 3],
    /// Current approach zone classification [public referee metadata].
    pub zone: Zone,
    /// Corridor margin (m) computed from measured position (never raw truth).
    pub measured_corridor_margin_m: f64,
    /// Elapsed simulation ticks executed during the previous turn [public referee metadata].
    pub last_turn_ticks: u32,
    /// Reason the previous turn ended [public referee metadata].
    pub last_interrupt: InterruptReason,
    /// Debounced observable actuator-response mismatch alarm (never leaks jet ID).
    pub actuator_alarm: bool,
}

/// Referee-owned sensor RNG, cached navigation measurements, and causal
/// navigation filter state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SensorState {
    /// Deterministic SplitMix64 state for the sensor domain.
    pub rng: u64,
    /// Cached navigation measurements from the latest scheduled sensor sample.
    pub cached_nav: CachedNavMeasurement,
    /// Causal nav filter estimated ring displacement `d` in `D` (m).
    pub nav_d_m: Vec3,
    /// Causal nav filter estimated ring velocity `u` in `D` (m/s).
    pub nav_u_m_s: Vec3,
    /// Causal nav filter estimated 3-2-1 Euler angles `[roll, pitch, yaw]` (deg).
    pub nav_euler_deg: [f64; 3],
    /// Causal nav filter estimated relative body rates (deg/s).
    pub nav_rel_rate_deg_s: Vec3,
    /// Whether the causal nav filter has received its initial tick-0 sample.
    pub nav_initialized: bool,
    /// Previous measured body gyro vector (rad/s) for observable mismatch detection.
    pub prev_gyro_rad_s: Vec3,
    /// Nominal expected body angular-rate change (rad/s) accumulated strictly
    /// from the pilot's `requested_mask` and nominal inertia since the last sensor sample.
    pub expected_delta_omega_rad_s: Vec3,
    /// Consecutive mismatch sensor updates for debouncing `actuator_alarm`.
    pub actuator_mismatch_streak: u32,
}

impl SensorState {
    /// Creates an uninitialized [`SensorState`] seeded with `sensor_seed`.
    pub fn new(sensor_seed: u64) -> Self {
        Self {
            rng: sensor_seed,
            cached_nav: CachedNavMeasurement {
                measurement_tick: 0,
                valid: false,
                range_m: 0.0,
                lateral_offset_d_m: [0.0; 2],
                closing_speed_m_s: 0.0,
                lateral_velocity_d_m_s: [0.0; 2],
                roll_deg: 0.0,
                pitch_deg: 0.0,
                yaw_deg: 0.0,
                rel_rate_body_deg_s: [0.0; 3],
                body_gyro_deg_s: [0.0; 3],
                hill_basis_in_body: None,
                measured_corridor_margin_m: 0.0,
                actuator_alarm: false,
            },
            nav_d_m: [0.0; 3],
            nav_u_m_s: [0.0; 3],
            nav_euler_deg: [0.0; 3],
            nav_rel_rate_deg_s: [0.0; 3],
            nav_initialized: false,
            prev_gyro_rad_s: [0.0; 3],
            expected_delta_omega_rad_s: [0.0; 3],
            actuator_mismatch_streak: 0,
        }
    }
}

/// Bundled inputs passed by the referee into [`update_sensors`] on each
/// scheduled sensor cadence tick (including tick 0).
#[derive(Clone, Copy, Debug)]
pub struct SensorSampleInput<'a> {
    pub brief: &'a PublicBrief,
    pub truth_state: &'a State,
    pub target_pose: &'a TargetPose,
    /// Instantaneous Hill frame when `brief.orbital_dynamics` is true.
    pub hill_frame: Option<&'a HillFrame>,
}

/// Computes Madonna et al. Tables 3 & 4 `(sigma_perp_m, sigma_parallel_m)` at
/// `range_m` with `R_eff = max(range_m, MADONNA_MIN_RANGE_FLOOR_M)` via `libm::pow`.
pub fn lidar_sigmas_m(range_m: f64) -> (f64, f64) {
    let r_eff = if range_m > MADONNA_MIN_RANGE_FLOOR_M {
        range_m
    } else {
        MADONNA_MIN_RANGE_FLOOR_M
    };
    let sigma_perp = MADONNA_LATERAL_A_M + MADONNA_LATERAL_B * r_eff;
    let sigma_parallel = MADONNA_LOS_A_M + MADONNA_LOS_B_M * libm::pow(r_eff, MADONNA_LOS_EXP);
    (sigma_perp, sigma_parallel)
}

/// Quantizes `value` to the nearest integer multiple of positive `quantum`
/// using `libm::round`, turning `-0.0` into `+0.0`.
pub fn quantize(value: f64, quantum: f64) -> f64 {
    if !value.is_finite() || !quantum.is_finite() || quantum <= 0.0 {
        return 0.0;
    }
    let q = libm::round(value / quantum) * quantum;
    if q == 0.0 { 0.0 } else { q }
}

fn invert3(m: &Mat3) -> Mat3 {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = -(m[1][0] * m[2][2] - m[1][2] * m[2][0]);
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let c10 = -(m[0][1] * m[2][2] - m[0][2] * m[2][1]);
    let c11 = m[0][0] * m[2][2] - m[0][2] * m[2][0];
    let c12 = -(m[0][0] * m[2][1] - m[0][1] * m[2][0]);
    let c20 = m[0][1] * m[1][2] - m[0][2] * m[1][1];
    let c21 = -(m[0][0] * m[1][2] - m[0][2] * m[1][0]);
    let c22 = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    if !det.is_finite() || det == 0.0 {
        return [[0.0; 3]; 3];
    }
    let inv_det = 1.0 / det;
    [
        [c00 * inv_det, c10 * inv_det, c20 * inv_det],
        [c01 * inv_det, c11 * inv_det, c21 * inv_det],
        [c02 * inv_det, c12 * inv_det, c22 * inv_det],
    ]
}

fn wrap_deg(mut deg: f64) -> f64 {
    while deg > 180.0 {
        deg -= 360.0;
    }
    while deg <= -180.0 {
        deg += 360.0;
    }
    deg
}

/// Accumulates one tick's nominal expected body angular-rate change (rad/s)
/// strictly from the pilot's `requested_mask`, nominal thrusters, and nominal
/// inertia (never from realized faults or `actual_mask`) so the debounced
/// observable actuator alarm stays strictly measurement-driven.
pub fn accumulate_expected_rate_change(
    sensor: &mut SensorState,
    brief: &PublicBrief,
    requested_mask: u32,
    dt: f64,
) {
    if requested_mask == 0 {
        return;
    }
    let w = thruster_wrench(&brief.nominal_thrusters, requested_mask);
    let inv_i = invert3(&brief.nominal_inertia_kg_m2);
    for (k, row) in inv_i.iter().enumerate() {
        let alpha_k = row[0] * w.torque[0] + row[1] * w.torque[1] + row[2] * w.torque[2];
        sensor.expected_delta_omega_rad_s[k] += alpha_k * dt;
    }
}

/// Updates `sensor.cached_nav`, causal navigation filter, and observable
/// actuator alarm at a scheduled sensor cadence tick (`truth_state.tick == 0`
/// or `truth_state.tick % brief.sensor_period_ticks as u64 == 0`).
///
/// Resets `sensor.expected_delta_omega_rad_s` to `[0.0; 3]` after updating the
/// mismatch detector.
pub fn update_sensors(sensor: &mut SensorState, input: &SensorSampleInput<'_>) {
    let brief = input.brief;
    let prec = &brief.display_precision;
    let kin = relative_ring_kinematics(
        input.truth_state,
        &brief.geometry.chaser_ring_body_m,
        input.target_pose,
        &brief.geometry.target_ring_in_d_m,
    );
    let euler = quat_to_euler_321(&kin.q_rel_body_to_d);
    let dt_sample = (brief.sensor_period_ticks as f64) * brief.dt_s;

    let meas_gyro_rad_s = if brief.idealised {
        sensor.nav_d_m = kin.d_ring_d;
        sensor.nav_u_m_s = kin.u_ring_d;
        sensor.nav_euler_deg = [
            euler.roll_rad * RAD_TO_DEG,
            euler.pitch_rad * RAD_TO_DEG,
            euler.yaw_rad * RAD_TO_DEG,
        ];
        sensor.nav_rel_rate_deg_s = [
            kin.omega_rel_body[0] * RAD_TO_DEG,
            kin.omega_rel_body[1] * RAD_TO_DEG,
            kin.omega_rel_body[2] * RAD_TO_DEG,
        ];
        input.truth_state.angular_velocity
    } else {
        let true_range = -kin.d_ring_d[0];
        let (sigma_perp, sigma_par) = lidar_sigmas_m(true_range);
        let meas_d = [
            kin.d_ring_d[0] + sigma_par * standard_normal(&mut sensor.rng),
            kin.d_ring_d[1] + sigma_perp * standard_normal(&mut sensor.rng),
            kin.d_ring_d[2] + sigma_perp * standard_normal(&mut sensor.rng),
        ];
        let meas_euler_deg = [
            wrap_deg(
                euler.roll_rad * RAD_TO_DEG
                    + MADONNA_ATTITUDE_SIGMA_DEG * standard_normal(&mut sensor.rng),
            ),
            wrap_deg(
                euler.pitch_rad * RAD_TO_DEG
                    + MADONNA_ATTITUDE_SIGMA_DEG * standard_normal(&mut sensor.rng),
            ),
            wrap_deg(
                euler.yaw_rad * RAD_TO_DEG
                    + MADONNA_ATTITUDE_SIGMA_DEG * standard_normal(&mut sensor.rng),
            ),
        ];
        let meas_gyro_deg_s = [
            input.truth_state.angular_velocity[0] * RAD_TO_DEG
                + PROVISIONAL_GYRO_SIGMA_DEG_S * standard_normal(&mut sensor.rng),
            input.truth_state.angular_velocity[1] * RAD_TO_DEG
                + PROVISIONAL_GYRO_SIGMA_DEG_S * standard_normal(&mut sensor.rng),
            input.truth_state.angular_velocity[2] * RAD_TO_DEG
                + PROVISIONAL_GYRO_SIGMA_DEG_S * standard_normal(&mut sensor.rng),
        ];

        if !sensor.nav_initialized {
            sensor.nav_d_m = meas_d;
            sensor.nav_u_m_s = [0.0; 3];
            sensor.nav_euler_deg = meas_euler_deg;
            sensor.nav_rel_rate_deg_s = [0.0; 3];
        } else {
            for k in 0..3 {
                let d_pred = sensor.nav_d_m[k] + sensor.nav_u_m_s[k] * dt_sample;
                let res_d = meas_d[k] - d_pred;
                sensor.nav_d_m[k] = d_pred + NAV_ALPHA_POS * res_d;
                sensor.nav_u_m_s[k] += (NAV_BETA_POS / dt_sample) * res_d;

                let e_pred = sensor.nav_euler_deg[k] + sensor.nav_rel_rate_deg_s[k] * dt_sample;
                let res_e = wrap_deg(meas_euler_deg[k] - e_pred);
                sensor.nav_euler_deg[k] = wrap_deg(e_pred + NAV_ALPHA_ATT * res_e);
                sensor.nav_rel_rate_deg_s[k] += (NAV_BETA_ATT / dt_sample) * res_e;
            }
        }

        [
            meas_gyro_deg_s[0] * DEG_TO_RAD,
            meas_gyro_deg_s[1] * DEG_TO_RAD,
            meas_gyro_deg_s[2] * DEG_TO_RAD,
        ]
    };

    // Measurement-driven observable actuator alarm (never reads FaultState or actual_mask).
    if sensor.nav_initialized {
        let obs_dw = vec_sub(&meas_gyro_rad_s, &sensor.prev_gyro_rad_s);
        let mismatch = vec_norm(&vec_sub(&obs_dw, &sensor.expected_delta_omega_rad_s));
        if mismatch > ACTUATOR_MISMATCH_RAD_S {
            sensor.actuator_mismatch_streak = sensor.actuator_mismatch_streak.saturating_add(1);
        } else {
            sensor.actuator_mismatch_streak = 0;
        }
    }
    sensor.prev_gyro_rad_s = meas_gyro_rad_s;
    sensor.expected_delta_omega_rad_s = [0.0; 3];
    sensor.nav_initialized = true;

    let actuator_alarm = sensor.actuator_mismatch_streak >= ACTUATOR_MISMATCH_DEBOUNCE;

    let hill_basis_in_body = if brief.orbital_dynamics {
        input.hill_frame.map(|hf| {
            let mut er = quat_rotate_inv(&input.truth_state.attitude, &hf.e_r_i);
            let mut en = quat_rotate_inv(&input.truth_state.attitude, &hf.e_n_i);
            if !brief.idealised {
                let s = MADONNA_ATTITUDE_SIGMA_DEG * DEG_TO_RAD;
                let qx = quat_from_axis_angle(&[1.0, 0.0, 0.0], s * standard_normal(&mut sensor.rng));
                let qy = quat_from_axis_angle(&[0.0, 1.0, 0.0], s * standard_normal(&mut sensor.rng));
                let qz = quat_from_axis_angle(&[0.0, 0.0, 1.0], s * standard_normal(&mut sensor.rng));
                let q_err = quat_normalize(&quat_mul(&qz, &quat_mul(&qy, &qx)));
                er = quat_rotate(&q_err, &er);
                en = quat_rotate(&q_err, &en);
            }
            HillBasisBody {
                e_r_body: [
                    quantize(er[0], prec.unit_vec_quantum),
                    quantize(er[1], prec.unit_vec_quantum),
                    quantize(er[2], prec.unit_vec_quantum),
                ],
                e_n_body: [
                    quantize(en[0], prec.unit_vec_quantum),
                    quantize(en[1], prec.unit_vec_quantum),
                    quantize(en[2], prec.unit_vec_quantum),
                ],
            }
        })
    } else {
        None
    };

    // Corridor margin computed strictly from measured position/attitude (never raw truth).
    let q_meas_rel = quat_normalize(&quat_mul(
        &quat_from_axis_angle(&[0.0, 0.0, 1.0], sensor.nav_euler_deg[2] * DEG_TO_RAD),
        &quat_mul(
            &quat_from_axis_angle(&[0.0, 1.0, 0.0], sensor.nav_euler_deg[1] * DEG_TO_RAD),
            &quat_from_axis_angle(&[1.0, 0.0, 0.0], sensor.nav_euler_deg[0] * DEG_TO_RAD),
        ),
    ));
    let meas_ring_from_station = vec_add(&brief.geometry.target_ring_in_d_m, &sensor.nav_d_m);
    let meas_com_from_station = vec_sub(
        &meas_ring_from_station,
        &quat_rotate(&q_meas_rel, &brief.geometry.chaser_ring_body_m),
    );
    let meas_com_dist = vec_norm(&meas_com_from_station);
    let raw_margin = corridor_margin_m(&brief.geometry, &sensor.nav_d_m, meas_com_dist);

    // Idealised telemetry stores body-frame relative angular rate directly; noisy
    // telemetry tracks 3-2-1 Euler derivatives in the alpha-beta filter and maps
    // them into chaser body axes using only the filtered measured Euler angles:
    //   p = roll_dot - sin(pitch) * yaw_dot
    //   q = cos(roll) * pitch_dot + sin(roll) * cos(pitch) * yaw_dot
    //   r = -sin(roll) * pitch_dot + cos(roll) * cos(pitch) * yaw_dot
    let rel_rate_body_deg_s = if brief.idealised {
        sensor.nav_rel_rate_deg_s
    } else {
        let phi = sensor.nav_euler_deg[0] * DEG_TO_RAD;
        let theta = sensor.nav_euler_deg[1] * DEG_TO_RAD;
        let (s_phi, c_phi) = (libm::sin(phi), libm::cos(phi));
        let (s_theta, c_theta) = (libm::sin(theta), libm::cos(theta));
        let rd = sensor.nav_rel_rate_deg_s[0];
        let pd = sensor.nav_rel_rate_deg_s[1];
        let yd = sensor.nav_rel_rate_deg_s[2];
        [
            rd - s_theta * yd,
            c_phi * pd + s_phi * c_theta * yd,
            -s_phi * pd + c_phi * c_theta * yd,
        ]
    };

    sensor.cached_nav = CachedNavMeasurement {
        measurement_tick: input.truth_state.tick,
        valid: true,
        range_m: quantize(-sensor.nav_d_m[0], prec.pos_m_quantum),
        lateral_offset_d_m: [
            quantize(sensor.nav_d_m[1], prec.pos_m_quantum),
            quantize(sensor.nav_d_m[2], prec.pos_m_quantum),
        ],
        closing_speed_m_s: quantize(sensor.nav_u_m_s[0], prec.vel_m_s_quantum),
        lateral_velocity_d_m_s: [
            quantize(sensor.nav_u_m_s[1], prec.vel_m_s_quantum),
            quantize(sensor.nav_u_m_s[2], prec.vel_m_s_quantum),
        ],
        roll_deg: quantize(sensor.nav_euler_deg[0], prec.angle_deg_quantum),
        pitch_deg: quantize(sensor.nav_euler_deg[1], prec.angle_deg_quantum),
        yaw_deg: quantize(sensor.nav_euler_deg[2], prec.angle_deg_quantum),
        rel_rate_body_deg_s: [
            quantize(rel_rate_body_deg_s[0], prec.rate_deg_s_quantum),
            quantize(rel_rate_body_deg_s[1], prec.rate_deg_s_quantum),
            quantize(rel_rate_body_deg_s[2], prec.rate_deg_s_quantum),
        ],
        body_gyro_deg_s: [
            quantize(meas_gyro_rad_s[0] * RAD_TO_DEG, prec.rate_deg_s_quantum),
            quantize(meas_gyro_rad_s[1] * RAD_TO_DEG, prec.rate_deg_s_quantum),
            quantize(meas_gyro_rad_s[2] * RAD_TO_DEG, prec.rate_deg_s_quantum),
        ],
        hill_basis_in_body,
        measured_corridor_margin_m: quantize(raw_margin, prec.pos_m_quantum),
        actuator_alarm,
    };
}

/// Pure read assembling a [`PilotDisplay`] from cached navigation measurements
/// and live public turn metadata without touching sensor RNG or filter state.
pub fn build_display(
    sensor: &SensorState,
    brief: &PublicBrief,
    meta: &DisplayMetadata,
) -> PilotDisplay {
    let nav = &sensor.cached_nav;
    PilotDisplay {
        tick: meta.tick,
        measurement_tick: nav.measurement_tick,
        idealised: brief.idealised,
        valid: nav.valid,
        range_m: nav.range_m,
        lateral_offset_d_m: nav.lateral_offset_d_m,
        closing_speed_m_s: nav.closing_speed_m_s,
        lateral_velocity_d_m_s: nav.lateral_velocity_d_m_s,
        roll_deg: nav.roll_deg,
        pitch_deg: nav.pitch_deg,
        yaw_deg: nav.yaw_deg,
        rel_rate_body_deg_s: nav.rel_rate_body_deg_s,
        body_gyro_deg_s: nav.body_gyro_deg_s,
        hill_basis_in_body: nav.hill_basis_in_body,
        remaining_impulse_n_s: quantize(
            meta.remaining_impulse_n_s,
            brief.display_precision.impulse_n_s_quantum,
        ),
        holds_completed: meta.holds_completed,
        zone: meta.zone,
        measured_corridor_margin_m: nav.measured_corridor_margin_m,
        last_turn_ticks: meta.last_turn_ticks,
        last_interrupt: meta.last_interrupt,
        actuator_alarm: nav.actuator_alarm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::{hill_frame, target_pose};
    use crate::scenario::{Tier, generate_scenario};
    use spacebench_core::DT;

    #[test]
    fn madonna_sigmas_match_table3_at_10m_and_stay_positive_at_contact() {
        let (sp10, sl10) = lidar_sigmas_m(10.0);
        // About 5.85 mm lateral and 33.5 mm LOS at 10 m.
        assert!((sp10 - 0.005_845_2).abs() < 1e-6, "sp10={sp10}");
        assert!((sl10 - 0.033_525).abs() < 1e-3, "sl10={sl10}");

        let (sp0, sl0) = lidar_sigmas_m(0.0);
        assert!(sp0 > 0.001 && sl0 > 0.005);
    }

    #[test]
    fn quantize_normalizes_negative_zero_to_positive_zero() {
        let q = quantize(-1e-9, 1e-4);
        assert_eq!(q.to_bits(), 0.0_f64.to_bits());
    }

    #[test]
    fn build_display_is_pure_and_reflects_live_metadata_with_stale_measurement_tick() {
        let sc = generate_scenario(Tier::Tier6, 7);
        let mut sensor = SensorState::new(sc.sensor_seed);
        let tp0 = target_pose(&sc.target_motion, 0, 0.0, DT);
        let hf0 = hill_frame(sc.target_motion.mean_motion_rad_s, 0, 0.0, DT);
        update_sensors(
            &mut sensor,
            &SensorSampleInput {
                brief: &sc.brief,
                truth_state: &sc.initial_state,
                target_pose: &tp0,
                hill_frame: Some(&hf0),
            },
        );
        let rng_after = sensor.rng;
        let meta = DisplayMetadata {
            tick: 7,
            remaining_impulse_n_s: 349_986.4,
            holds_completed: [true, false, false],
            zone: Zone::OuterApproach,
            last_turn_ticks: 7,
            last_interrupt: InterruptReason::Completed,
        };
        let d1 = build_display(&sensor, &sc.brief, &meta);
        let d2 = build_display(&sensor, &sc.brief, &meta);
        assert_eq!(d1, d2);
        assert_eq!(sensor.rng, rng_after);
        assert_eq!(d1.tick, 7);
        assert_eq!(d1.measurement_tick, 0);
        assert!(d1.hill_basis_in_body.is_some());
    }

    #[test]
    fn noisy_rel_rate_maps_euler_derivatives_to_body_frame_at_nonzero_roll() {
        // At roll = 30 deg, pitch = 0 deg, pure yaw rate 0.20 deg/s corresponds to
        // body angular velocity [0, 0.20 * sin(30°), 0.20 * cos(30°)] = [0, 0.10, 0.1732] deg/s.
        let sc = generate_scenario(Tier::Tier3, 11);
        let mut sensor = SensorState::new(sc.sensor_seed);
        let tp = target_pose(&sc.target_motion, 0, 0.0, DT);
        let roll_rad = 30.0 * DEG_TO_RAD;
        let yaw_rate_deg_s = 0.20;
        let dt_sample = (sc.brief.sensor_period_ticks as f64) * DT;

        let mut sum_rates = [0.0; 3];
        let mut count = 0_u32;
        for step_idx in 0..200_u64 {
            let t = (step_idx as f64) * dt_sample;
            let yaw_rad = (yaw_rate_deg_s * t) * DEG_TO_RAD;
            let q_rel = quat_normalize(&quat_mul(
                &quat_from_axis_angle(&[0.0, 0.0, 1.0], yaw_rad),
                &quat_from_axis_angle(&[1.0, 0.0, 0.0], roll_rad),
            ));
            let attitude = quat_normalize(&quat_mul(&tp.attitude_d_to_i, &q_rel));
            let state = State {
                tick: step_idx * u64::from(sc.brief.sensor_period_ticks),
                position: sc.initial_state.position,
                velocity: [0.0; 3],
                attitude,
                angular_velocity: [0.0; 3],
            };
            update_sensors(
                &mut sensor,
                &SensorSampleInput {
                    brief: &sc.brief,
                    truth_state: &state,
                    target_pose: &tp,
                    hill_frame: None,
                },
            );
            if step_idx >= 80 {
                for k in 0..3 {
                    sum_rates[k] += sensor.cached_nav.rel_rate_body_deg_s[k];
                }
                count += 1;
            }
        }
        let mean = [
            sum_rates[0] / (count as f64),
            sum_rates[1] / (count as f64),
            sum_rates[2] / (count as f64),
        ];
        let expected_y = yaw_rate_deg_s * libm::sin(roll_rad); // 0.10 deg/s
        let expected_z = yaw_rate_deg_s * libm::cos(roll_rad); // 0.1732 deg/s
        assert!(mean[0].abs() < 0.02, "mean roll rate={}", mean[0]);
        assert!(
            (mean[1] - expected_y).abs() < 0.02,
            "mean pitch body rate={} expected={expected_y}",
            mean[1]
        );
        assert!(
            (mean[2] - expected_z).abs() < 0.02,
            "mean yaw body rate={} expected={expected_z}",
            mean[2]
        );
    }
}
