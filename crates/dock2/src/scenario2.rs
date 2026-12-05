//! SpaceBench v2 (`CONTRACT_VERSION = 2`) As-Flown Nominal ISS Scenario Family,
//! primary-sourced RPOD safety volumes, IDSS Rev F contact referee, closed-loop
//! 6-DOF approach guidance, and Monte Carlo dispersion runner.
//!
//! # Safety Volume Provenance (ZERO `SSP 50808` references)
//! - Approach Ellipsoid `4,000 m x 2,000 m x 2,000 m` centered on ISS &
//!   `200 m` Keep-Out Sphere: `PRIMARY-SOURCED` from NASA `NTRS 20100014822`
//!   (*"Risk Mitigation Approach to Commercial Resupply to the ISS"*, PUBLIC).
//! - Approach Sphere `1,000 m`, `200 m` Keep-Out Sphere, and `±10 deg`
//!   approach corridor half-angle (marked TBC in standard): `PRIMARY-SOURCED`
//!   from `IRSIS Baseline 2019`
//!   (https://internationaldeepspacestandards.com/wp-content/uploads/2024/02/rendezvous_baseline_final_3-2019.pdf).
//!   Replaces v1's `PROVISIONAL_CORRIDOR_HALF_ANGLE_RAD` (`15 deg`).

use crate::depletion::MassPropertyState;
use crate::draco::{
    NUM_DRACO, Wrench6, dispatch_wrench_6dof, dragon2_draco_layout, wrench_from_throttles,
};
use crate::plume::{PlumeLoadSample, evaluate_plume_impingement};
use crate::valve::{ValveBankState, ValveParams};
use spacebench_core::{DT, FNV_OFFSET, Quat, Thruster, Vec3, Wrench};
use spacebench_env::atmosphere::SolarActivity;
use spacebench_env::attitude_env::{IssTeaConfig, evaluate_iss_tea_attitude_with_accel};
use spacebench_env::gravity::total_gravity_accel;
use spacebench_env::math::{
    hash_f64, hash_u64, quat_conj, quat_from_axis_angle, quat_mul, quat_normalize, quat_rotate,
    quat_rotate_inv, vec_add, vec_cross, vec_scale, vec_sub,
};
use spacebench_env::propagator::{
    Relative6DofState, RelativeEnvModel, hash_relative_state, rk4_step_relative_6dof,
};

/// PRIMARY-SOURCED (`NTRS 20100014822`). ISS Approach Ellipsoid semi-axes `[along-track, cross-track, radial]` (m): `4 km x 2 km x 2 km` total extent.
pub const APPROACH_ELLIPSOID_SEMI_AXES_M: Vec3 = [2_000.0, 1_000.0, 1_000.0];

/// PRIMARY-SOURCED (`IRSIS Baseline 2019`). Approach sphere radius (m).
pub const APPROACH_SPHERE_RADIUS_M: f64 = 1_000.0;

/// PRIMARY-SOURCED (`NTRS 20100014822`, `IRSIS Baseline 2019`). ISS Keep-Out Sphere radius (m).
pub const KEEP_OUT_SPHERE_RADIUS_M: f64 = 200.0;

/// PRIMARY-SOURCED (`IRSIS Baseline 2019`, marked TBC). Approach corridor half-angle (`10.0 deg` in radians),
/// replacing v1's provisional `15 deg`.
pub const SOURCED_CORRIDOR_HALF_ANGLE_RAD: f64 = 10.0 * core::f64::consts::PI / 180.0;

/// ESTIMATE. Active docking ring offset from chaser initial wet CoM in body frame (m).
pub const ESTIMATE_CHASER_RING_BODY_M: Vec3 = [4.0, 0.0, 0.0];

/// ESTIMATE. Passive IDA-2 ring offset from ISS CoM in docking frame `D` (m).
pub const ESTIMATE_TARGET_RING_IN_D_M: Vec3 = [-5.0, 0.0, 0.0];

/// Minimum Draco pulse width in ticks (`0.035 s / 0.005 s = 7` ticks).
pub const MIN_PULSE_TICKS_V2: u32 = 7;

/// PRIMARY-SOURCED (`NASA ISS OEM 2026-12-04T12:00:00.000 UTC`). Reference target ECI position (m).
pub const ISS_OEM_REF_POS_M: Vec3 = [
    -3_439_960.504_700_85,
    -3_514_320.228_331_34,
    4_675_675.449_786_01,
];

/// PRIMARY-SOURCED (`NASA ISS OEM 2026-12-04T12:00:00.000 UTC`). Reference target ECI velocity (m/s).
pub const ISS_OEM_REF_VEL_M_S: Vec3 = [
    6_605.430_322_779_21,
    -2_641.824_956_916_06,
    2_862.540_504_332_12,
];

/// IDSS Rev F Table 3.3.1.1-2 recommended reference contact limits (`PRIMARY-SOURCED`, `NTRS 20220011643`).
pub const IDSS_MIN_CLOSING_M_S: f64 = 0.05;
pub const IDSS_MAX_CLOSING_M_S: f64 = 0.10;
pub const IDSS_MAX_LAT_SPEED_M_S: f64 = 0.04;
pub const IDSS_MAX_LAT_OFFSET_M: f64 = 0.10;
pub const IDSS_MAX_ANGLE_DEG: f64 = 4.0;
pub const IDSS_MAX_RATE_DEG_S: f64 = 0.20;

/// Instantaneous ring-to-ring relative state expressed in target docking frame `D`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dock2Kinematics {
    /// Active ring minus passive ring displacement in `D` (m). Range is `-d_ring_d[0]`.
    pub d_ring_d: Vec3,
    /// Rotating-frame ring velocity in `D` (m/s). Closing speed is `+u_ring_d[0]`.
    pub u_ring_d: Vec3,
    /// Relative attitude quaternion rotating chaser body into `D`.
    pub q_body_to_d: Quat,
    /// Relative angular velocity of chaser wrt `D`, in chaser body axes (rad/s).
    pub omega_rel_body: Vec3,
    /// Relative angular velocity of chaser wrt `D`, in `D` axes (rad/s).
    pub omega_rel_d: Vec3,
    /// Chaser CoM position relative to passive ring in `D` (m), for plume calculation.
    pub chaser_com_d: Vec3,
    /// Resultant lateral speed at the chaser vehicle CG in `D` (m/s), per IDSS Rev F Table 3.3.1.1-2 Note 1.
    pub cg_lateral_speed_m_s: f64,
    /// Whether the active ring is inside the `IRSIS 2019` `±10 deg` approach corridor
    /// (with explicit transition to the `0.10 m` IDSS contact cylinder inside `0.567 m`).
    pub inside_corridor: bool,
}

/// As-Flown Nominal ISS approach scenario configuration (Monte Carlo dispersible).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AsFlownScenario {
    /// Deterministic scenario seed.
    pub seed: u64,
    /// Initial active-ring axial range from IDA-2 (m).
    pub initial_range_m: f64,
    /// Initial lateral ring offset `[dy, dz]` in `D` (m).
    pub initial_lateral_offset_m: [f64; 2],
    /// Initial relative velocity `[vx, vy, vz]` in `D` (m/s).
    pub initial_rel_vel_d: Vec3,
    /// Initial relative attitude error `[roll, pitch, yaw]` (rad).
    pub initial_rpy_rad: [f64; 3],
    /// Initial relative angular rate in body frame (rad/s).
    pub initial_omega_rel_body: Vec3,
    /// Environment perturbation model (Encke, J2/J3/J4, drag, SRP/eclipse, GG).
    pub env_model: RelativeEnvModel,
    /// As-Flown ISS TEA + CMG micro-motion configuration.
    pub iss_tea: IssTeaConfig,
    /// Solenoid valve lag & MIB parameters.
    pub valve_params: ValveParams,
    /// Vehicle mass/CoM/inertia depletion model.
    pub mass_state: MassPropertyState,
    /// Physical 16-Draco layout (including any Madonna Table 11 Monte Carlo misalignments).
    pub thrusters: [Thruster; NUM_DRACO],
    /// Failed-off thruster bitmask (0 = nominal).
    pub failed_off_mask: u32,
}

/// Outcome of one SpaceBench v2 docking simulation run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dock2Outcome {
    /// Whether the active ring reached first contact within `max_ticks`.
    pub contacted: bool,
    /// Whether first contact satisfied all IDSS Rev F Table 3.3.1.1-2 limits.
    pub idss_passed: bool,
    /// Whether the chaser remained inside the `IRSIS 2019` `±10 deg` approach corridor.
    pub corridor_ok: bool,
    /// Total simulated ticks.
    pub ticks: u64,
    /// Closing speed at contact (m/s).
    pub closing_speed_m_s: f64,
    /// Resultant lateral offset at contact (m).
    pub lateral_offset_m: f64,
    /// Resultant lateral speed at active ring at contact (m/s).
    pub lateral_speed_m_s: f64,
    /// Resultant lateral speed at vehicle CG at contact (m/s, IDSS Rev F Note 1 <= 0.04 m/s).
    pub cg_lateral_speed_m_s: f64,
    /// Pitch/yaw vector-sum misalignment angle at contact (deg).
    pub pitch_yaw_deg: f64,
    /// Absolute roll misalignment angle at contact (deg).
    pub roll_deg: f64,
    /// Pitch/yaw vector-sum rate at contact (deg/s).
    pub pitch_yaw_rate_deg_s: f64,
    /// Absolute roll rate at contact (deg/s).
    pub roll_rate_deg_s: f64,
    /// Total propellant consumed (kg).
    pub propellant_burned_kg: f64,
    /// Total delivered thruster impulse (N s).
    pub total_impulse_n_s: f64,
    /// Peak plume impingement force on IDA-2 + Harmony bulkhead (N).
    pub peak_ida_plume_force_n: f64,
    /// Peak plume impingement force on ISS solar arrays (N).
    pub peak_solar_plume_force_n: f64,
    /// Peak local plume impingement pressure (Pa).
    pub peak_plume_pressure_pa: f64,
    /// Per-tick chained whole-state FNV-1a hash for Native <-> Wasm bit-exact verification.
    pub state_hash: u64,
}

fn splitmix64(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn rand_uniform01(s: &mut u64) -> f64 {
    let z = splitmix64(s);
    ((z >> 11) as f64 + 0.5) * (1.0 / 9_007_199_254_740_992.0)
}

/// Deterministic Box-Muller standard normal draw `N(0, 1)` using `libm`.
fn rand_normal(s: &mut u64) -> f64 {
    let u1 = rand_uniform01(s);
    let u2 = rand_uniform01(s);
    libm::sqrt(-2.0 * libm::log(u1)) * libm::cos(2.0 * core::f64::consts::PI * u2)
}

/// Generates a deterministic As-Flown Nominal ISS final-approach scenario with
/// realistic Monte Carlo dispersions (initial state, Madonna et al. Table 11
/// 5% mass/inertia, 0.01 deg thruster cant, 5 mm thruster position, 2% thrust,
/// solar activity, and ISS TEA bias).
pub fn generate_as_flown_scenario(seed: u64, initial_range_m: f64) -> AsFlownScenario {
    let mut rng = seed ^ 0x444F_434B_3256_0002;
    let deg = core::f64::consts::PI / 180.0;

    // Initial hold-point dispersion (`ESTIMATE` around nominal final approach):
    let dy = 0.25 * rand_normal(&mut rng);
    let dz = 0.25 * rand_normal(&mut rng);
    let vx = 0.08 + 0.015 * rand_normal(&mut rng);
    let vy = 0.008 * rand_normal(&mut rng);
    let vz = 0.008 * rand_normal(&mut rng);
    let roll = (1.0 * deg) * rand_normal(&mut rng);
    let pitch = (1.0 * deg) * rand_normal(&mut rng);
    let yaw = (1.0 * deg) * rand_normal(&mut rng);
    let wx = (0.04 * deg) * rand_normal(&mut rng);
    let wy = (0.04 * deg) * rand_normal(&mut rng);
    let wz = (0.04 * deg) * rand_normal(&mut rng);

    // Cycle solar activity across seeds
    let solar = match splitmix64(&mut rng) % 3 {
        0 => SolarActivity::Low,
        1 => SolarActivity::Mean,
        _ => SolarActivity::High,
    };

    // Mass & inertia 3-sigma = 5% (Madonna et al. Table 11, PRIMARY-SOURCED via DESIGN.md)
    let mut mass_state = MassPropertyState::dragon_nominal();
    let mass_scale = 1.0 + (0.05 / 3.0) * rand_normal(&mut rng);
    mass_state.dry_mass_kg *= mass_scale;
    mass_state.prop_mass_kg *= mass_scale;
    mass_state.initial_prop_mass_kg *= mass_scale;
    for row in &mut mass_state.dry_inertia_kg_m2 {
        for cell in row {
            *cell *= mass_scale;
        }
    }

    // Thruster misalignment (3-sigma = 0.01 deg), position (3-sigma = 5 mm), thrust (3-sigma = 2%):
    let mut thrusters = dragon2_draco_layout();
    for thr in &mut thrusters {
        let dp = [
            (0.005 / 3.0) * rand_normal(&mut rng),
            (0.005 / 3.0) * rand_normal(&mut rng),
            (0.005 / 3.0) * rand_normal(&mut rng),
        ];
        thr.position = vec_add(&thr.position, &dp);
        let ax = [
            rand_normal(&mut rng),
            rand_normal(&mut rng),
            rand_normal(&mut rng),
        ];
        let ang = (0.01 * deg / 3.0) * rand_normal(&mut rng);
        let q_mis = quat_from_axis_angle(&ax, ang);
        thr.direction = quat_rotate(&q_mis, &thr.direction);
        let f_scale = 1.0 + (0.02 / 3.0) * rand_normal(&mut rng);
        thr.force *= f_scale;
    }

    // ISS TEA bias dispersion within nominal public envelope (±0.5 deg)
    let mut iss_tea = IssTeaConfig::NOMINAL_AS_FLOWN;
    iss_tea.tea_yaw_rad += (0.5 * deg) * rand_normal(&mut rng);
    iss_tea.tea_pitch_rad += (0.5 * deg) * rand_normal(&mut rng);
    iss_tea.tea_roll_rad += (0.2 * deg) * rand_normal(&mut rng);

    let sun_dir = [0.6, -0.7, 0.387_298_334_620_741_7];
    let env_model = RelativeEnvModel::full_nominal(solar, sun_dir);

    AsFlownScenario {
        seed,
        initial_range_m,
        initial_lateral_offset_m: [dy, dz],
        initial_rel_vel_d: [vx, vy, vz],
        initial_rpy_rad: [roll, pitch, yaw],
        initial_omega_rel_body: [wx, wy, wz],
        env_model,
        iss_tea,
        valve_params: ValveParams::DRACO_CALIBRATED_SYMMETRIC,
        mass_state,
        thrusters,
        failed_off_mask: 0,
    }
}

/// Computes exact ring-to-ring relative kinematics in target docking frame `D`
/// (including non-planar target orbital precession rate from `a_target_eci` and
/// IDSS Rev F Table 3.3.1.1-2 Note 1 vehicle-CG lateral velocity).
///
/// Note: Treats instantaneous CoM offset `com_body_m` as quasi-static within a tick
/// (omitting `-Q * c_dot` of order `~1e-5 m/s` during RCS firing).
pub fn compute_dock2_kinematics(
    state: &Relative6DofState,
    t_s: f64,
    iss_tea: &IssTeaConfig,
    com_body_m: &Vec3,
    a_target_eci: &Vec3,
) -> Dock2Kinematics {
    let iss = evaluate_iss_tea_attitude_with_accel(
        &state.target_position,
        &state.target_velocity,
        a_target_eci,
        t_s,
        iss_tea,
    );
    let q_d_to_i = iss.q_d_to_eci;
    let omega_d_in_d = iss.omega_d_in_d;

    // Active ring position relative to current chaser CoM in body frame:
    let r_ring_b = vec_sub(&ESTIMATE_CHASER_RING_BODY_M, com_body_m);
    let r_ring_i = quat_rotate(&state.attitude, &r_ring_b);
    let p_active_rel_target_i = vec_add(&state.rel_position, &r_ring_i);

    // Passive ring position relative to target CoM in ECI:
    let p_passive_i = quat_rotate(&q_d_to_i, &ESTIMATE_TARGET_RING_IN_D_M);
    let d_i = vec_sub(&p_active_rel_target_i, &p_passive_i);
    let d_ring_d = quat_rotate_inv(&q_d_to_i, &d_i);

    // Chaser CoM relative to passive ring in D:
    let chaser_com_d = quat_rotate_inv(&q_d_to_i, &vec_sub(&state.rel_position, &p_passive_i));

    // Active ring inertial velocity relative to target CoM:
    let v_rot_b = vec_cross(&state.angular_velocity, &r_ring_b);
    let v_active_i = vec_add(&state.rel_velocity, &quat_rotate(&state.attitude, &v_rot_b));
    let v_passive_d = vec_cross(&omega_d_in_d, &ESTIMATE_TARGET_RING_IN_D_M);
    let v_passive_i = quat_rotate(&q_d_to_i, &v_passive_d);
    let v_diff_d = quat_rotate_inv(&q_d_to_i, &vec_sub(&v_active_i, &v_passive_i));
    let u_ring_d = vec_sub(&v_diff_d, &vec_cross(&omega_d_in_d, &d_ring_d));

    let q_body_to_d = quat_normalize(&quat_mul(&quat_conj(&q_d_to_i), &state.attitude));
    let omega_d_in_b = quat_rotate_inv(&q_body_to_d, &omega_d_in_d);
    let omega_rel_body = vec_sub(&state.angular_velocity, &omega_d_in_b);
    let omega_rel_d = quat_rotate(&q_body_to_d, &omega_rel_body);

    // Vehicle CG rotating-frame velocity in D (IDSS Rev F Table 3.3.1.1-2 Note 1):
    // u_CG^D = u_ring_d - omega_rel_d x (R_{B->D} * r_ring_b)
    let r_ring_d = quat_rotate(&q_body_to_d, &r_ring_b);
    let u_cg_d = vec_sub(&u_ring_d, &vec_cross(&omega_rel_d, &r_ring_d));
    let cg_lateral_speed_m_s = libm::hypot(u_cg_d[1], u_cg_d[2]);

    // Strict port-centered IRSIS 2019 ±10 deg cone for range >= 0, with explicit
    // terminal handoff to the 0.10 m IDSS Rev F capture radius inside 0.567 m
    // (strictly false behind the port plane range < 0 unless already at contact).
    let range_m = -d_ring_d[0];
    let lat_m = libm::hypot(d_ring_d[1], d_ring_d[2]);
    let inside_corridor = if range_m < 0.0 {
        false
    } else {
        let cone_lat = range_m * libm::tan(SOURCED_CORRIDOR_HALF_ANGLE_RAD);
        let allowed_lat = if cone_lat > IDSS_MAX_LAT_OFFSET_M {
            cone_lat
        } else {
            IDSS_MAX_LAT_OFFSET_M
        };
        lat_m <= allowed_lat
    };

    Dock2Kinematics {
        d_ring_d,
        u_ring_d,
        q_body_to_d,
        omega_rel_body,
        omega_rel_d,
        chaser_com_d,
        cg_lateral_speed_m_s,
        inside_corridor,
    }
}

/// Extracts intrinsic 3-2-1 `[roll, pitch, yaw]` angles (rad) from `q_body_to_d`.
pub fn quat_to_rpy_rad(q: &Quat) -> [f64; 3] {
    let [w, x, y, z] = quat_normalize(q);
    let sin_p = (2.0 * (w * y - x * z)).clamp(-1.0, 1.0);
    let pitch = libm::asin(sin_p);
    let roll = libm::atan2(2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y));
    let yaw = libm::atan2(2.0 * (x * y + w * z), 1.0 - 2.0 * (y * y + z * z));
    [roll, pitch, yaw]
}

/// Builds the initial [`Relative6DofState`] for `scenario` at `t = 0`.
pub fn initial_state_from_scenario(scenario: &AsFlownScenario) -> Relative6DofState {
    let a_t0 = total_gravity_accel(&ISS_OEM_REF_POS_M, &scenario.env_model.gravity);
    let iss0 = evaluate_iss_tea_attitude_with_accel(
        &ISS_OEM_REF_POS_M,
        &ISS_OEM_REF_VEL_M_S,
        &a_t0,
        0.0,
        &scenario.iss_tea,
    );
    let q_d0 = iss0.q_d_to_eci;
    let omega_d0 = iss0.omega_d_in_d;

    let [roll, pitch, yaw] = scenario.initial_rpy_rad;
    let qz = quat_from_axis_angle(&[0.0, 0.0, 1.0], yaw);
    let qy = quat_from_axis_angle(&[0.0, 1.0, 0.0], pitch);
    let qx = quat_from_axis_angle(&[1.0, 0.0, 0.0], roll);
    let q_b_to_d = quat_normalize(&quat_mul(&quat_mul(&qz, &qy), &qx));
    let attitude = quat_normalize(&quat_mul(&q_d0, &q_b_to_d));

    let omega_d_in_b = quat_rotate_inv(&q_b_to_d, &omega_d0);
    let angular_velocity = vec_add(&omega_d_in_b, &scenario.initial_omega_rel_body);

    let d_ring_d = [
        -scenario.initial_range_m,
        scenario.initial_lateral_offset_m[0],
        scenario.initial_lateral_offset_m[1],
    ];
    let com0 = scenario.mass_state.com_body_m();
    let r_ring_b = vec_sub(&ESTIMATE_CHASER_RING_BODY_M, &com0);
    let r_ring_d = quat_rotate(&q_b_to_d, &r_ring_b);

    // p_com_rel_target_d = target_ring_d + d_ring_d - r_ring_d
    let p_com_d = vec_sub(&vec_add(&ESTIMATE_TARGET_RING_IN_D_M, &d_ring_d), &r_ring_d);
    let rel_position = quat_rotate(&q_d0, &p_com_d);

    // Solve for rel_velocity so rotating-frame ring velocity u_ring_d matches initial_rel_vel_d:
    let v_passive_d = vec_cross(&omega_d0, &ESTIMATE_TARGET_RING_IN_D_M);
    let v_active_d = vec_add(
        &vec_add(&scenario.initial_rel_vel_d, &vec_cross(&omega_d0, &d_ring_d)),
        &v_passive_d,
    );
    let v_active_i = quat_rotate(&q_d0, &v_active_d);
    let v_rot_i = quat_rotate(&attitude, &vec_cross(&angular_velocity, &r_ring_b));
    let rel_velocity = vec_sub(&v_active_i, &v_rot_i);

    Relative6DofState {
        tick: 0,
        target_position: ISS_OEM_REF_POS_M,
        target_velocity: ISS_OEM_REF_VEL_M_S,
        rel_position,
        rel_velocity,
        attitude,
        angular_velocity,
    }
}

/// Pre-contact plane-crossing referee against IDSS Rev F Table 3.3.1.1-2
/// (including Note 1 vehicle-CG lateral speed <= 0.04 m/s).
///
/// Note: Evaluates kinematic initial contact conditions at ring plane crossing
/// (`d_ring_d[0] >= 0`); compliant hexapod soft-capture mechanics are specified
/// separately for Phase 4.
pub fn evaluate_idss_precontact_referee(kin: &Dock2Kinematics) -> bool {
    let rad_to_deg = 180.0 / core::f64::consts::PI;
    let closing = kin.u_ring_d[0];
    let lat_off = libm::hypot(kin.d_ring_d[1], kin.d_ring_d[2]);
    let lat_spd = libm::hypot(kin.u_ring_d[1], kin.u_ring_d[2]);
    let rpy = quat_to_rpy_rad(&kin.q_body_to_d);
    let roll_deg = (rpy[0] * rad_to_deg).abs();
    let py_deg = libm::hypot(rpy[1], rpy[2]) * rad_to_deg;
    let roll_rate = (kin.omega_rel_d[0] * rad_to_deg).abs();
    let py_rate = libm::hypot(kin.omega_rel_d[1], kin.omega_rel_d[2]) * rad_to_deg;

    (IDSS_MIN_CLOSING_M_S..=IDSS_MAX_CLOSING_M_S).contains(&closing)
        && lat_spd <= IDSS_MAX_LAT_SPEED_M_S
        && kin.cg_lateral_speed_m_s <= IDSS_MAX_LAT_SPEED_M_S
        && lat_off <= IDSS_MAX_LAT_OFFSET_M
        && py_deg <= IDSS_MAX_ANGLE_DEG
        && roll_deg <= IDSS_MAX_ANGLE_DEG
        && py_rate <= IDSS_MAX_RATE_DEG_S
        && roll_rate <= IDSS_MAX_RATE_DEG_S
}

struct RunAccum {
    corridor_ok: bool,
    total_prop_kg: f64,
    total_impulse_n_s: f64,
    peak_ida: f64,
    peak_solar: f64,
    peak_pa: f64,
    hash: u64,
}

fn finalize_outcome(
    kin: &Dock2Kinematics,
    contacted: bool,
    ticks: u64,
    acc: &RunAccum,
) -> Dock2Outcome {
    let corridor_ok = acc.corridor_ok;
    let total_prop_kg = acc.total_prop_kg;
    let total_impulse_n_s = acc.total_impulse_n_s;
    let peak_ida = acc.peak_ida;
    let peak_solar = acc.peak_solar;
    let peak_pa = acc.peak_pa;
    let mut hash = acc.hash;
    let rad_to_deg = 180.0 / core::f64::consts::PI;
    let closing = kin.u_ring_d[0];
    let lat_off = libm::hypot(kin.d_ring_d[1], kin.d_ring_d[2]);
    let lat_spd = libm::hypot(kin.u_ring_d[1], kin.u_ring_d[2]);
    let rpy = quat_to_rpy_rad(&kin.q_body_to_d);
    let roll_deg = (rpy[0] * rad_to_deg).abs();
    let py_deg = libm::hypot(rpy[1], rpy[2]) * rad_to_deg;
    let roll_rate = (kin.omega_rel_d[0] * rad_to_deg).abs();
    let py_rate = libm::hypot(kin.omega_rel_d[1], kin.omega_rel_d[2]) * rad_to_deg;
    let idss_passed = contacted && evaluate_idss_precontact_referee(kin);

    // Hash final referee flags & summary outputs so Native <-> Wasm parity covers the complete result:
    hash = hash_u64(hash, ticks);
    hash = hash_u64(
        hash,
        u64::from(contacted) | (u64::from(idss_passed) << 1) | (u64::from(corridor_ok) << 2),
    );
    hash = hash_f64(hash, closing);
    hash = hash_f64(hash, lat_off);
    hash = hash_f64(hash, kin.cg_lateral_speed_m_s);
    hash = hash_f64(hash, peak_ida);
    hash = hash_f64(hash, peak_pa);

    Dock2Outcome {
        contacted,
        idss_passed,
        corridor_ok,
        ticks,
        closing_speed_m_s: closing,
        lateral_offset_m: lat_off,
        lateral_speed_m_s: lat_spd,
        cg_lateral_speed_m_s: kin.cg_lateral_speed_m_s,
        pitch_yaw_deg: py_deg,
        roll_deg,
        pitch_yaw_rate_deg_s: py_rate,
        roll_rate_deg_s: roll_rate,
        propellant_burned_kg: total_prop_kg,
        total_impulse_n_s,
        peak_ida_plume_force_n: peak_ida,
        peak_solar_plume_force_n: peak_solar,
        peak_plume_pressure_pa: peak_pa,
        state_hash: hash,
    }
}

/// Runs a complete closed-loop SpaceBench v2 As-Flown Nominal ISS approach
/// using the 16-Draco layout, 6-DOF jet-selection dispatcher, first-order
/// solenoid valve lag/MIB, propellant depletion, plume impingement estimator,
/// and full `crates/env` perturbation stack.
///
/// Angular dynamics use a frozen-inertia single-tick RK4 step (omitting
/// Coriolis angular-momentum-flux terms of order `m_dot * r^2 * omega`).
pub fn run_as_flown_approach(scenario: &AsFlownScenario, max_ticks: u64) -> Dock2Outcome {
    let mut state = initial_state_from_scenario(scenario);
    let mut mass = scenario.mass_state;
    let mut env_model = scenario.env_model;
    let mut valves = ValveBankState::new();
    let mut hash = hash_relative_state(FNV_OFFSET, &state);

    // Control cycle = 200 ticks (1.0 s) -> 1 Hz GNC guidance loop with 16-Draco MIB dispatch
    const CTRL_WINDOW_TICKS: u32 = 200;
    let min_pulse_ticks = {
        let raw = libm::round(scenario.valve_params.min_on_time_s / DT) as u32;
        if raw == 0 { 1 } else { raw }
    };
    let mut active_on_ticks = [0_u32; NUM_DRACO];
    let mut window_offset: u32 = 0;

    let mut total_impulse_n_s = 0.0_f64;
    let mut total_prop_kg = 0.0_f64;
    let mut corridor_ok = true;
    let mut peak_ida = 0.0_f64;
    let mut peak_solar = 0.0_f64;
    let mut peak_pa = 0.0_f64;

    for tick in 0..max_ticks {
        let t_s = (tick as f64) * DT;
        let com = mass.com_body_m();
        let a_t = total_gravity_accel(&state.target_position, &env_model.gravity);
        let kin = compute_dock2_kinematics(&state, t_s, &scenario.iss_tea, &com, &a_t);

        // Pre-contact plane-crossing referee (active ring reaches passive ring plane x_D >= 0)
        if kin.d_ring_d[0] >= 0.0 {
            return finalize_outcome(
                &kin,
                true,
                tick,
                &RunAccum {
                    corridor_ok,
                    total_prop_kg,
                    total_impulse_n_s,
                    peak_ida,
                    peak_solar,
                    peak_pa,
                    hash,
                },
            );
        }

        if !kin.inside_corridor {
            corridor_ok = false;
        }

        // At start of each 1.0 s GNC cycle, compute desired 6-DOF body wrench & dispatch to 16 Dracos:
        if window_offset == 0 {
            let range_m = -kin.d_ring_d[0];
            // Linear closing speed profile targeting 0.075 m/s at the contact plane (midpoint of
            // IDSS Rev F [0.05, 0.10] m/s band), ramping gently to 0.25 m/s at longer range:
            let target_closing = (0.075 + 0.008 * range_m).clamp(0.075, 0.25);
            let m_cur = mass.total_mass_kg();
            let inertia_cur = mass.inertia_about_com_kg_m2();

            // Desired acceleration in D frame (PD on lateral offset & velocity, P on closing speed,
            // plus CW Coriolis feedforward along +z_D = +R for D0 = (-T, -N, +R):
            // r_dot_T = -u_ring_d[0] => natural CW radial accel = -2*n*u_x => feedforward = +2*n*u_x):
            let kp_lat = 0.06;
            let kd_lat = 0.52;
            let kd_ax = 0.40;
            let n_orb = 0.001_13_f64;
            let a_d = [
                kd_ax * (target_closing - kin.u_ring_d[0]),
                -kp_lat * kin.d_ring_d[1] - kd_lat * kin.u_ring_d[1],
                -kp_lat * kin.d_ring_d[2] - kd_lat * kin.u_ring_d[2] + 2.0 * n_orb * kin.u_ring_d[0],
            ];
            let f_d = vec_scale(&a_d, m_cur);
            let f_b = quat_rotate_inv(&kin.q_body_to_d, &f_d);

            // Attitude PD control in body frame driving q_body_to_d -> identity and omega_rel_body -> 0:
            let q_err = if kin.q_body_to_d[0] < 0.0 {
                [
                    -kin.q_body_to_d[0],
                    -kin.q_body_to_d[1],
                    -kin.q_body_to_d[2],
                    -kin.q_body_to_d[3],
                ]
            } else {
                kin.q_body_to_d
            };
            let theta_err = [2.0 * q_err[1], 2.0 * q_err[2], 2.0 * q_err[3]];
            let kp_att = 0.12;
            let kd_att = 0.70;
            let tau_b = [
                inertia_cur[0][0] * (-kp_att * theta_err[0] - kd_att * kin.omega_rel_body[0]),
                inertia_cur[1][1] * (-kp_att * theta_err[1] - kd_att * kin.omega_rel_body[1]),
                inertia_cur[2][2] * (-kp_att * theta_err[2] - kd_att * kin.omega_rel_body[2]),
            ];

            let desired: Wrench6 = [f_b[0], f_b[1], f_b[2], tau_b[0], tau_b[1], tau_b[2]];
            let dispatch = dispatch_wrench_6dof(
                &scenario.thrusters,
                &com,
                &desired,
                scenario.failed_off_mask,
                CTRL_WINDOW_TICKS,
                min_pulse_ticks,
            );
            active_on_ticks = dispatch.on_ticks;
        }

        // Assemble instantaneous commanded valve bitmask for this tick:
        let mut cmd_mask = 0_u32;
        for (j, &ticks_on) in active_on_ticks.iter().enumerate() {
            if window_offset < ticks_on {
                cmd_mask |= 1_u32 << j;
            }
        }
        cmd_mask &= !scenario.failed_off_mask;

        // Step solenoid valves (exact per-tick first-order ODE + tail-off)
        let (raw_throttles, _nom_imp) =
            valves.step_tick(cmd_mask, &scenario.valve_params, DT);

        // Compute requested scalar impulse from ACTUAL dispersed thruster forces so
        // mass depletion conserves momentum identically under Monte Carlo thrust dispersion:
        let mut req_impulse_n_s = 0.0_f64;
        for j in 0..NUM_DRACO {
            req_impulse_n_s += scenario.thrusters[j].force * raw_throttles[j] * DT;
        }

        // Consume propellant and scale delivered throttles/wrench/plume/impulse by available fuel:
        let (dm_kg, m_eff_kg, prop_scale) = mass.consume_impulse(req_impulse_n_s);
        let mut eff_throttles = raw_throttles;
        if prop_scale < 1.0 {
            for th in &mut eff_throttles {
                *th *= prop_scale;
            }
            if prop_scale == 0.0 {
                valves = ValveBankState::new();
            }
        }
        let delivered_impulse_n_s = req_impulse_n_s * prop_scale;
        total_prop_kg += dm_kg;
        total_impulse_n_s += delivered_impulse_n_s;

        // Evaluate plume impingement on ISS IDA-2 & solar arrays about instantaneous CoM
        let plume: PlumeLoadSample = evaluate_plume_impingement(
            &scenario.thrusters,
            &com,
            &eff_throttles,
            &kin.chaser_com_d,
            &kin.q_body_to_d,
        );
        if plume.ida_harmony_force_n > peak_ida {
            peak_ida = plume.ida_harmony_force_n;
        }
        if plume.solar_array_force_n > peak_solar {
            peak_solar = plume.solar_array_force_n;
        }
        if plume.peak_pressure_pa > peak_pa {
            peak_pa = plume.peak_pressure_pa;
        }

        // Compute body wrench about current CoM and sync environmental chaser mass
        let wrench: Wrench = wrench_from_throttles(&scenario.thrusters, &com, &eff_throttles);
        env_model.chaser_drag.mass_kg = m_eff_kg;
        env_model.chaser_srp.mass_kg = m_eff_kg;

        // Advance full coupled 6-DOF orbital + Encke + GG dynamics via RK4
        let inertia_cur = mass.inertia_about_com_kg_m2();
        state = rk4_step_relative_6dof(
            &state,
            m_eff_kg,
            &inertia_cur,
            &wrench,
            &env_model,
            DT,
        );

        // Chain per-tick whole-state hash (orbital state + propellant + valves + cmd_mask + plume)
        hash = hash_relative_state(hash, &state);
        hash = hash_f64(hash, mass.prop_mass_kg);
        hash = hash_u64(hash, u64::from(cmd_mask));
        hash = hash_f64(hash, plume.ida_harmony_force_n);
        for f in valves.fraction {
            hash = hash_f64(hash, f);
        }

        window_offset += 1;
        if window_offset >= CTRL_WINDOW_TICKS {
            window_offset = 0;
        }
    }

    // Adjudicate final post-step state at max_ticks so a crossing on the last step is not lost:
    let t_end = (max_ticks as f64) * DT;
    let a_end = total_gravity_accel(&state.target_position, &env_model.gravity);
    let kin = compute_dock2_kinematics(&state, t_end, &scenario.iss_tea, &mass.com_body_m(), &a_end);
    let contacted = kin.d_ring_d[0] >= 0.0;
    if !contacted && !kin.inside_corridor {
        corridor_ok = false;
    }
    finalize_outcome(
        &kin,
        contacted,
        max_ticks,
        &RunAccum {
            corridor_ok,
            total_prop_kg,
            total_impulse_n_s,
            peak_ida,
            peak_solar,
            peak_pa,
            hash,
        },
    )
}

/// Deterministic seeded SpaceBench v2 run returning the per-tick whole-state FNV-1a
/// hash across `ticks` of the full As-Flown Nominal ISS closed-loop simulation.
/// Used for 100% bit-exact Native <-> WebAssembly parity verification.
pub fn scripted_dock2_run(seed: u64, ticks: u64) -> u64 {
    let sc = generate_as_flown_scenario(seed, 10.0);
    run_as_flown_approach(&sc, ticks).state_hash
}
