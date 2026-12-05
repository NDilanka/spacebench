//! SpaceBench v2 orbital mechanics and space environment crate (`#![no_std]`).
//!
//! Provides verified, bit-deterministic (native <-> `wasm32-unknown-unknown`)
//! LEO perturbation models for SpaceBench v2:
//! - Cancellation-safe Battin/Encke nonlinear two-body differential gravity
//! - EGM96/EGM2008 zonal harmonics (`J2`, `J3`, `J4`)
//! - Tabulated NRLMSIS-2.0-class LEO thermospheric density and differential drag
//! - Solar Radiation Pressure (SRP) with cylindrical and conical umbra/penumbra eclipse
//! - Gravity-gradient torque
//! - As-Flown Nominal ISS Torque Equilibrium Attitude (TEA) + bounded CMG micro-motion
//! - Classical 4th-order Runge-Kutta (RK4) inertial and relative 6-DOF propagators
//! - CCSDS OEM state-vector parsing and Keplerian orbital element conversion
//!
//! # Determinism
//! `#![no_std]`, `#![forbid(unsafe_code)]`, zero heap allocation, pinned
//! `libm = "=0.2.16"` only, zero `mul_add`, zero `std` float math.

#![no_std]
#![forbid(unsafe_code)]

pub mod atmosphere;
pub mod attitude_env;
pub mod constants;
pub mod gravity;
pub mod math;
pub mod oem;
pub mod propagator;
pub mod srp_eclipse;

pub use atmosphere::{
    DragProperties, SolarActivity, atmosphere_relative_velocity, atmospheric_density_kg_m3,
    drag_accel, geodetic_altitude_m, relative_drag_accel,
};
pub use attitude_env::{
    IssAttitudeState, IssTeaConfig, LvlhFrame, cmg_micro_rate_norm, evaluate_iss_tea_attitude,
    gravity_gradient_torque_body, lvlh_from_eci,
};
pub use gravity::{
    GravityConfig, battin_f_q, encke_two_body_relative_accel, gravity_potential, j2_accel,
    j3_accel, j4_accel, linearized_cw_tidal_accel, relative_gravity_accel, total_gravity_accel,
    two_body_accel, zonal_potential,
};
pub use oem::{
    KeplerianElements, OemStateVector, closed_form_j2_raan_rate_rad_s, keplerian_to_rv,
    parse_oem_epoch_s, parse_oem_line, rv_to_keplerian,
};
pub use propagator::{
    OrbitForceModel, OrbitalState, Relative6DofState, RelativeEnvModel, RelativeGravityMode,
    eval_relative_env_accel, hash_orbital_state, hash_relative_state, orbit_accel, rk4_step_orbit,
    rk4_step_relative_6dof, scripted_env_run,
};
pub use srp_eclipse::{
    EclipseModel, EclipseRegime, EclipseSample, SrpProperties,
    closed_form_cylindrical_eclipse_fraction, evaluate_eclipse, relative_srp_accel, srp_accel,
};
