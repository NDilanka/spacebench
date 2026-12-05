//! Deterministic `#![no_std]` 4th-order Runge-Kutta (RK4) propagators for:
//! 1. Inertial target spacecraft orbit (`OrbitalState`), used for Kepler,
//!    `J2` secular nodal regression, eclipse timing, and live NASA ISS OEM
//!    ephemeris validation.
//! 2. Coupled Target-Orbit + Cancellation-Safe Encke/Battin Relative 6-DOF
//!    chaser dynamics (`Relative6DofState`), integrating target `(r_t, v_t)`,
//!    chaser relative `(rho, v_rho)`, and chaser attitude `(q, omega)` with
//!    gravity-gradient torque and body-frame thruster wrench.

use crate::atmosphere::{DragProperties, SolarActivity, drag_accel, relative_drag_accel};
use crate::attitude_env::gravity_gradient_torque_body;
use crate::constants::{
    ESTIMATE_DRAGON_DRAG_AREA_M2, ESTIMATE_DRAGON_DRAG_COEFF, ESTIMATE_DRAGON_INERTIA_KG_M2,
    ESTIMATE_DRAGON_MASS_KG, ESTIMATE_DRAGON_SRP_AREA_M2, ESTIMATE_DRAGON_SRP_CR,
    ESTIMATE_ISS_SRP_AREA_M2, ESTIMATE_ISS_SRP_CR, ISS_OEM_DRAG_AREA_M2, ISS_OEM_DRAG_COEFF,
    ISS_OEM_MASS_KG,
};
use crate::gravity::{
    GravityConfig, linearized_cw_tidal_accel, relative_gravity_accel, total_gravity_accel,
};
use crate::math::{
    hash_quat, hash_u64, hash_vec3, mat_vec, mat3_inverse, quat_exp, quat_mul, quat_normalize,
    quat_rotate, vec_add, vec_cross, vec_scale, vec_sub,
};
use crate::srp_eclipse::{EclipseModel, SrpProperties, relative_srp_accel, srp_accel};
use spacebench_core::{FNV_OFFSET, Mat3, Quat, Vec3, Wrench};

/// Inertial orbital state of a single spacecraft in ECI (J2000/EME2000).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitalState {
    /// Integer simulation tick count.
    pub tick: u64,
    /// Inertial position in ECI (m).
    pub position: Vec3,
    /// Inertial velocity in ECI (m/s).
    pub velocity: Vec3,
}

/// Configurable force model for a single inertial spacecraft.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitForceModel {
    /// Central two-body and zonal harmonic gravity configuration.
    pub gravity: GravityConfig,
    /// Optional atmospheric drag `(properties, solar_activity)`.
    pub drag: Option<(DragProperties, SolarActivity)>,
    /// Optional solar radiation pressure `(properties, sun_dir_eci, eclipse_model)`.
    pub srp: Option<(SrpProperties, Vec3, EclipseModel)>,
}

impl OrbitForceModel {
    /// Pure two-body gravity (no zonal harmonics, no drag, no SRP).
    pub const TWO_BODY: Self = Self {
        gravity: GravityConfig::TWO_BODY,
        drag: None,
        srp: None,
    };

    /// Full zonal gravity (`J2 + J3 + J4`), no non-conservative forces.
    pub const ZONAL_ONLY: Self = Self {
        gravity: GravityConfig::FULL_ZONAL,
        drag: None,
        srp: None,
    };

    /// NASA ISS OEM force model: EGM96 `J2+J3+J4` + OEM drag (`477,610 kg`,
    /// `1,378.30 m^2`, `Cd = 1.70`), zero SRP (matching OEM `SOLAR_RAD_AREA=0`).
    pub fn iss_oem(activity: SolarActivity) -> Self {
        Self {
            gravity: GravityConfig::FULL_ZONAL,
            drag: Some((
                DragProperties {
                    cd: ISS_OEM_DRAG_COEFF,
                    area_m2: ISS_OEM_DRAG_AREA_M2,
                    mass_kg: ISS_OEM_MASS_KG,
                },
                activity,
            )),
            srp: None,
        }
    }
}

/// Evaluates total inertial acceleration (m/s^2) on an orbiting body under `model`.
pub fn orbit_accel(r: &Vec3, v: &Vec3, model: &OrbitForceModel) -> Vec3 {
    let mut a = total_gravity_accel(r, &model.gravity);
    if let Some((props, activity)) = &model.drag {
        a = vec_add(&a, &drag_accel(r, v, props, *activity));
    }
    if let Some((props, sun_dir, eclipse)) = &model.srp {
        a = vec_add(&a, &srp_accel(r, sun_dir, props, *eclipse));
    }
    a
}

/// Advances [`OrbitalState`] by one fixed timestep `dt` (s) using classical 4th-order RK4.
pub fn rk4_step_orbit(state: &OrbitalState, model: &OrbitForceModel, dt: f64) -> OrbitalState {
    let r1 = state.position;
    let v1 = state.velocity;
    let a1 = orbit_accel(&r1, &v1, model);

    let r2 = vec_add(&r1, &vec_scale(&v1, 0.5 * dt));
    let v2 = vec_add(&v1, &vec_scale(&a1, 0.5 * dt));
    let a2 = orbit_accel(&r2, &v2, model);

    let r3 = vec_add(&r1, &vec_scale(&v2, 0.5 * dt));
    let v3 = vec_add(&v1, &vec_scale(&a2, 0.5 * dt));
    let a3 = orbit_accel(&r3, &v3, model);

    let r4 = vec_add(&r1, &vec_scale(&v3, dt));
    let v4 = vec_add(&v1, &vec_scale(&a3, dt));
    let a4 = orbit_accel(&r4, &v4, model);

    let dr = [
        (v1[0] + 2.0 * v2[0] + 2.0 * v3[0] + v4[0]) * (dt / 6.0),
        (v1[1] + 2.0 * v2[1] + 2.0 * v3[1] + v4[1]) * (dt / 6.0),
        (v1[2] + 2.0 * v2[2] + 2.0 * v3[2] + v4[2]) * (dt / 6.0),
    ];
    let dv = [
        (a1[0] + 2.0 * a2[0] + 2.0 * a3[0] + a4[0]) * (dt / 6.0),
        (a1[1] + 2.0 * a2[1] + 2.0 * a3[1] + a4[1]) * (dt / 6.0),
        (a1[2] + 2.0 * a2[2] + 2.0 * a3[2] + a4[2]) * (dt / 6.0),
    ];

    OrbitalState {
        tick: state.tick.wrapping_add(1),
        position: vec_add(&r1, &dr),
        velocity: vec_add(&v1, &dv),
    }
}

/// Coupled target inertial orbit + chaser relative 6-DOF state in ECI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Relative6DofState {
    /// Integer simulation tick count.
    pub tick: u64,
    /// Target (ISS) CoM position in ECI (m).
    pub target_position: Vec3,
    /// Target (ISS) CoM velocity in ECI (m/s).
    pub target_velocity: Vec3,
    /// Chaser CoM displacement relative to target CoM in ECI: `rho = r_c - r_t` (m).
    pub rel_position: Vec3,
    /// Chaser CoM velocity relative to target CoM in ECI: `v_rho = v_c - v_t` (m/s).
    pub rel_velocity: Vec3,
    /// Chaser attitude quaternion `[w, x, y, z]`, body to ECI, unit length.
    pub attitude: Quat,
    /// Chaser angular velocity relative to ECI, expressed in body frame (rad/s).
    pub angular_velocity: Vec3,
}

/// Relative gravity mode selector (for Encke nonlinear vs. linearized CW comparisons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelativeGravityMode {
    /// Cancellation-safe Battin/Encke nonlinear two-body + enabled zonal harmonics.
    EnckeNonlinear,
    /// Linearized circular-orbit CW tidal term (ignores nonlinear curvature & zonal diffs).
    LinearizedCw,
}

/// Full environment and disturbance force/torque model for relative 6-DOF RPOD.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RelativeEnvModel {
    /// Target & differential gravity model configuration.
    pub gravity: GravityConfig,
    /// Nonlinear Encke vs. linearized CW relative two-body mode.
    pub rel_gravity_mode: RelativeGravityMode,
    /// Enable differential atmospheric drag.
    pub enable_drag: bool,
    /// Target (ISS) drag properties.
    pub target_drag: DragProperties,
    /// Chaser (Dragon-class) drag properties.
    pub chaser_drag: DragProperties,
    /// Thermospheric solar activity regime.
    pub solar_activity: SolarActivity,
    /// Enable differential Solar Radiation Pressure (SRP).
    pub enable_srp: bool,
    /// Target SRP properties.
    pub target_srp: SrpProperties,
    /// Chaser SRP properties.
    pub chaser_srp: SrpProperties,
    /// Unit vector from Earth toward Sun in ECI.
    pub sun_dir_eci: Vec3,
    /// Earth shadow eclipse model.
    pub eclipse_model: EclipseModel,
    /// Enable gravity-gradient torque on the chaser.
    pub enable_gravity_gradient: bool,
}

impl RelativeEnvModel {
    /// Full flight-fidelity nominal ISS + Dragon-class environment model.
    pub fn full_nominal(solar_activity: SolarActivity, sun_dir_eci: Vec3) -> Self {
        Self {
            gravity: GravityConfig::FULL_ZONAL,
            rel_gravity_mode: RelativeGravityMode::EnckeNonlinear,
            enable_drag: true,
            target_drag: DragProperties {
                cd: ISS_OEM_DRAG_COEFF,
                area_m2: ISS_OEM_DRAG_AREA_M2,
                mass_kg: ISS_OEM_MASS_KG,
            },
            chaser_drag: DragProperties {
                cd: ESTIMATE_DRAGON_DRAG_COEFF,
                area_m2: ESTIMATE_DRAGON_DRAG_AREA_M2,
                mass_kg: ESTIMATE_DRAGON_MASS_KG,
            },
            solar_activity,
            enable_srp: true,
            target_srp: SrpProperties {
                cr: ESTIMATE_ISS_SRP_CR,
                area_m2: ESTIMATE_ISS_SRP_AREA_M2,
                mass_kg: ISS_OEM_MASS_KG,
            },
            chaser_srp: SrpProperties {
                cr: ESTIMATE_DRAGON_SRP_CR,
                area_m2: ESTIMATE_DRAGON_SRP_AREA_M2,
                mass_kg: ESTIMATE_DRAGON_MASS_KG,
            },
            sun_dir_eci,
            eclipse_model: EclipseModel::Conical,
            enable_gravity_gradient: true,
        }
    }

    /// Pure two-body baseline (no zonal harmonics, no drag, no SRP, no GG torque).
    pub fn two_body_only() -> Self {
        let mut m = Self::full_nominal(SolarActivity::Mean, [1.0, 0.0, 0.0]);
        m.gravity = GravityConfig::TWO_BODY;
        m.enable_drag = false;
        m.enable_srp = false;
        m.enable_gravity_gradient = false;
        m
    }
}

/// Evaluates target inertial acceleration and chaser relative translational acceleration
/// (excluding thruster force) in ECI (m/s^2).
pub fn eval_relative_env_accel(
    r_target: &Vec3,
    v_target: &Vec3,
    rho: &Vec3,
    v_rho: &Vec3,
    model: &RelativeEnvModel,
) -> (Vec3, Vec3) {
    // Target acceleration
    let mut a_t = total_gravity_accel(r_target, &model.gravity);
    if model.enable_drag {
        a_t = vec_add(
            &a_t,
            &drag_accel(r_target, v_target, &model.target_drag, model.solar_activity),
        );
    }
    if model.enable_srp {
        a_t = vec_add(
            &a_t,
            &srp_accel(r_target, &model.sun_dir_eci, &model.target_srp, model.eclipse_model),
        );
    }

    // Chaser relative acceleration
    let mut a_rel = match model.rel_gravity_mode {
        RelativeGravityMode::EnckeNonlinear => relative_gravity_accel(r_target, rho, &model.gravity),
        RelativeGravityMode::LinearizedCw => linearized_cw_tidal_accel(r_target, rho, model.gravity.mu),
    };
    if model.enable_drag {
        a_rel = vec_add(
            &a_rel,
            &relative_drag_accel(
                r_target,
                v_target,
                rho,
                v_rho,
                &model.target_drag,
                &model.chaser_drag,
                model.solar_activity,
            ),
        );
    }
    if model.enable_srp {
        a_rel = vec_add(
            &a_rel,
            &relative_srp_accel(
                r_target,
                rho,
                &model.sun_dir_eci,
                &model.target_srp,
                &model.chaser_srp,
                model.eclipse_model,
            ),
        );
    }
    (a_t, a_rel)
}

#[inline]
fn angular_accel_body(inv_i: &Mat3, inertia: &Mat3, torque_body: &Vec3, w: &Vec3) -> Vec3 {
    let iw = mat_vec(inertia, w);
    let gyro = vec_cross(w, &iw);
    mat_vec(inv_i, &vec_sub(torque_body, &gyro))
}

#[inline]
fn quat_deriv(q: &Quat, w: &Vec3) -> Quat {
    let pure = [0.0, w[0], w[1], w[2]];
    let prod = quat_mul(q, &pure);
    [0.5 * prod[0], 0.5 * prod[1], 0.5 * prod[2], 0.5 * prod[3]]
}

#[inline]
fn quat_add_scaled(q: &Quat, dq: &Quat, scale: f64) -> Quat {
    [
        q[0] + dq[0] * scale,
        q[1] + dq[1] * scale,
        q[2] + dq[2] * scale,
        q[3] + dq[3] * scale,
    ]
}

/// Advances [`Relative6DofState`] by one tick `dt` using coupled 4th-order RK4
/// across target orbit, chaser relative Encke state, and chaser 6-DOF attitude
/// (including state-dependent gravity-gradient torque and body-frame thruster wrench).
pub fn rk4_step_relative_6dof(
    state: &Relative6DofState,
    chaser_mass_kg: f64,
    chaser_inertia_kg_m2: &Mat3,
    wrench_body: &Wrench,
    model: &RelativeEnvModel,
    dt: f64,
) -> Relative6DofState {
    assert!(
        chaser_mass_kg.is_finite() && chaser_mass_kg > 0.0,
        "chaser mass must be finite and positive"
    );
    let inv_i = mat3_inverse(chaser_inertia_kg_m2);

    let eval_stage = |rt: &Vec3, vt: &Vec3, rho: &Vec3, vrho: &Vec3, q: &Quat, w: &Vec3| {
        let qn = quat_normalize(q);
        let (a_t, mut a_rel) = eval_relative_env_accel(rt, vt, rho, vrho, model);
        let f_eci = quat_rotate(&qn, &wrench_body.force);
        a_rel = vec_add(&a_rel, &vec_scale(&f_eci, 1.0 / chaser_mass_kg));

        let mut tau = wrench_body.torque;
        if model.enable_gravity_gradient {
            let r_chaser = vec_add(rt, rho);
            let tau_gg =
                gravity_gradient_torque_body(&r_chaser, &qn, chaser_inertia_kg_m2, model.gravity.mu);
            tau = vec_add(&tau, &tau_gg);
        }
        let dw = angular_accel_body(&inv_i, chaser_inertia_kg_m2, &tau, w);
        let dq = quat_deriv(&qn, w);
        (a_t, a_rel, dq, dw)
    };

    // Stage 1
    let rt1 = state.target_position;
    let vt1 = state.target_velocity;
    let rho1 = state.rel_position;
    let vrho1 = state.rel_velocity;
    let q1 = state.attitude;
    let w1 = state.angular_velocity;
    let (at1, ar1, dq1, dw1) = eval_stage(&rt1, &vt1, &rho1, &vrho1, &q1, &w1);

    // Stage 2
    let h2 = 0.5 * dt;
    let rt2 = vec_add(&rt1, &vec_scale(&vt1, h2));
    let vt2 = vec_add(&vt1, &vec_scale(&at1, h2));
    let rho2 = vec_add(&rho1, &vec_scale(&vrho1, h2));
    let vrho2 = vec_add(&vrho1, &vec_scale(&ar1, h2));
    let q2 = quat_normalize(&quat_add_scaled(&q1, &dq1, h2));
    let w2 = vec_add(&w1, &vec_scale(&dw1, h2));
    let (at2, ar2, dq2, dw2) = eval_stage(&rt2, &vt2, &rho2, &vrho2, &q2, &w2);

    // Stage 3
    let rt3 = vec_add(&rt1, &vec_scale(&vt2, h2));
    let vt3 = vec_add(&vt1, &vec_scale(&at2, h2));
    let rho3 = vec_add(&rho1, &vec_scale(&vrho2, h2));
    let vrho3 = vec_add(&vrho1, &vec_scale(&ar2, h2));
    let q3 = quat_normalize(&quat_add_scaled(&q1, &dq2, h2));
    let w3 = vec_add(&w1, &vec_scale(&dw2, h2));
    let (at3, ar3, dq3, dw3) = eval_stage(&rt3, &vt3, &rho3, &vrho3, &q3, &w3);

    // Stage 4
    let rt4 = vec_add(&rt1, &vec_scale(&vt3, dt));
    let vt4 = vec_add(&vt1, &vec_scale(&at3, dt));
    let rho4 = vec_add(&rho1, &vec_scale(&vrho3, dt));
    let vrho4 = vec_add(&vrho1, &vec_scale(&ar3, dt));
    let q4 = quat_normalize(&quat_add_scaled(&q1, &dq3, dt));
    let w4 = vec_add(&w1, &vec_scale(&dw3, dt));
    let (at4, ar4, _dq4, dw4) = eval_stage(&rt4, &vt4, &rho4, &vrho4, &q4, &w4);

    let w6 = dt / 6.0;
    let combine3 = |k1: &Vec3, k2: &Vec3, k3: &Vec3, k4: &Vec3| -> Vec3 {
        [
            (k1[0] + 2.0 * k2[0] + 2.0 * k3[0] + k4[0]) * w6,
            (k1[1] + 2.0 * k2[1] + 2.0 * k3[1] + k4[1]) * w6,
            (k1[2] + 2.0 * k2[2] + 2.0 * k3[2] + k4[2]) * w6,
        ]
    };

    let target_position = vec_add(&rt1, &combine3(&vt1, &vt2, &vt3, &vt4));
    let target_velocity = vec_add(&vt1, &combine3(&at1, &at2, &at3, &at4));
    let rel_position = vec_add(&rho1, &combine3(&vrho1, &vrho2, &vrho3, &vrho4));
    let rel_velocity = vec_add(&vrho1, &combine3(&ar1, &ar2, &ar3, &ar4));
    let angular_velocity = vec_add(&w1, &combine3(&dw1, &dw2, &dw3, &dw4));

    // Lie-group exponential map with 4th-order Munthe-Kaas coning term matching `spacebench-core`:
    let coning = vec_scale(&vec_cross(&w1, &angular_velocity), dt * dt / 12.0);
    let phi = vec_add(&combine3(&w1, &w2, &w3, &w4), &coning);
    let attitude = quat_normalize(&quat_mul(&q1, &quat_exp(&phi)));

    Relative6DofState {
        tick: state.tick.wrapping_add(1),
        target_position,
        target_velocity,
        rel_position,
        rel_velocity,
        attitude,
        angular_velocity,
    }
}

/// Feeds an [`OrbitalState`] into an FNV-1a whole-state hash chain.
pub fn hash_orbital_state(hash: u64, s: &OrbitalState) -> u64 {
    let h = hash_u64(hash, s.tick);
    let h = hash_vec3(h, &s.position);
    hash_vec3(h, &s.velocity)
}

/// Feeds a [`Relative6DofState`] into an FNV-1a whole-state hash chain.
pub fn hash_relative_state(hash: u64, s: &Relative6DofState) -> u64 {
    let h = hash_u64(hash, s.tick);
    let h = hash_vec3(h, &s.target_position);
    let h = hash_vec3(h, &s.target_velocity);
    let h = hash_vec3(h, &s.rel_position);
    let h = hash_vec3(h, &s.rel_velocity);
    let h = hash_quat(h, &s.attitude);
    hash_vec3(h, &s.angular_velocity)
}

fn splitmix64(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn rand_sym(s: &mut u64) -> f64 {
    let z = splitmix64(s);
    let u = (z >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0);
    2.0 * u - 1.0
}

/// Deterministic seeded environment propagation run (full zonal gravity, Encke
/// two-body, drag, conical SRP/eclipse, gravity-gradient torque, and seeded
/// wrenches) returning a per-tick chained FNV-1a whole-state hash.
/// Used to prove 100% bit-exact Native <-> WebAssembly parity for `crates/env`.
pub fn scripted_env_run(seed: u64, ticks: u32, dt: f64) -> u64 {
    let mut rng = seed ^ 0x454E_5656_3200_0001;
    // Seed 999 starts 15 km outside the conical penumbra boundary at h=415 km (beta=0) so a
    // 2000-tick (10 s, ~76.6 km) run crosses Sunlit -> Penumbra -> Umbra under full perturbations.
    let (r_t0, v_t0, sun_dir) = if seed == 999 {
        let a = crate::constants::R_EARTH_WGS84_M + 415_000.0;
        let v_c = libm::sqrt(crate::constants::MU_EARTH_M3_S2 / a);
        let y0 = crate::constants::R_EARTH_WGS84_M + 25_000.0;
        let x0 = -libm::sqrt(a * a - y0 * y0);
        let speed_scale = v_c / a;
        // Orbit moves toward -y (entering shadow cone behind Earth relative to sun_dir = [+1, 0, 0]):
        ([x0, y0, 0.0], [y0 * speed_scale, -x0 * speed_scale, 0.0], [1.0, 0.0, 0.0])
    } else {
        // Real NASA ISS OEM 2026-12-04T12:00:00Z initial state (meters, m/s):
        (
            [-3_439_960.504_700_85, -3_514_320.228_331_34, 4_675_675.449_786_01],
            [6_605.430_322_779_21, -2_641.824_956_916_06, 2_862.540_504_332_12],
            [0.6, -0.7, 0.387_298_334_620_741_7],
        )
    };

    let rho0 = [
        200.0 * rand_sym(&mut rng),
        200.0 * rand_sym(&mut rng),
        100.0 * rand_sym(&mut rng),
    ];
    let vrho0 = [
        0.2 * rand_sym(&mut rng),
        0.2 * rand_sym(&mut rng),
        0.1 * rand_sym(&mut rng),
    ];
    let w0 = [
        0.02 * rand_sym(&mut rng),
        0.02 * rand_sym(&mut rng),
        0.02 * rand_sym(&mut rng),
    ];

    let mut state = Relative6DofState {
        tick: 0,
        target_position: r_t0,
        target_velocity: v_t0,
        rel_position: rho0,
        rel_velocity: vrho0,
        attitude: quat_normalize(&[1.0, 0.1 * rand_sym(&mut rng), 0.1 * rand_sym(&mut rng), 0.1 * rand_sym(&mut rng)]),
        angular_velocity: w0,
    };

    let model = RelativeEnvModel::full_nominal(SolarActivity::Mean, sun_dir);
    let mut hash = hash_relative_state(FNV_OFFSET, &state);

    for t in 0..ticks {
        let wrench = if t % 20 < 7 {
            Wrench {
                force: [400.0 * rand_sym(&mut rng), 200.0 * rand_sym(&mut rng), 200.0 * rand_sym(&mut rng)],
                torque: [600.0 * rand_sym(&mut rng), 600.0 * rand_sym(&mut rng), 400.0 * rand_sym(&mut rng)],
            }
        } else {
            Wrench {
                force: [0.0; 3],
                torque: [0.0; 3],
            }
        };
        state = rk4_step_relative_6dof(
            &state,
            ESTIMATE_DRAGON_MASS_KG,
            &ESTIMATE_DRAGON_INERTIA_KG_M2,
            &wrench,
            &model,
            dt,
        );
        hash = hash_relative_state(hash, &state);
    }
    hash
}
