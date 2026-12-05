//! SpaceBench v2 (`CONTRACT_VERSION = 2`, `REPLAY_VERSION = 2`) Flight-Fidelity
//! Spacecraft Propulsion, Actuation, Plume Impingement, and As-Flown Nominal
//! ISS Scenario Crate (`#![no_std]`, `#![forbid(unsafe_code)]`).
//!
//! Strictly isolated from frozen v1 Halo crates (`crates/core`, `crates/dock`,
//! `crates/ffi`, `crates/text`, `crates/labels`, `crates/export`).

#![no_std]
#![forbid(unsafe_code)]

pub mod depletion;
pub mod draco;
pub mod plume;
pub mod scenario2;
pub mod valve;

/// SpaceBench v2 contract schema version (strictly distinct from frozen v1 = 1).
pub const CONTRACT_VERSION: u32 = 2;

/// SpaceBench v2 replay & canonical state hash version (strictly distinct from frozen v1 = 1).
pub const REPLAY_VERSION: u32 = 2;

pub use depletion::MassPropertyState;
pub use draco::{
    DispatchResult, NUM_DRACO, Wrench6, dispatch_wrench_6dof, dragon2_draco_layout,
    effectiveness_matrix, wrench_from_throttles,
};
pub use plume::{
    ESTIMATE_ISS_TARGET_PATCHES, ESTIMATE_PLUME_COSINE_EXPONENT, ESTIMATE_PLUME_PRESSURE_COEFF,
    PlumeLoadSample, TargetSurfacePatch, evaluate_plume_impingement,
};
pub use scenario2::{
    APPROACH_ELLIPSOID_SEMI_AXES_M, APPROACH_SPHERE_RADIUS_M, AsFlownScenario, Dock2Kinematics,
    Dock2Outcome, KEEP_OUT_SPHERE_RADIUS_M, MIN_PULSE_TICKS_V2, SOURCED_CORRIDOR_HALF_ANGLE_RAD,
    compute_dock2_kinematics, generate_as_flown_scenario, initial_state_from_scenario,
    quat_to_rpy_rad, run_as_flown_approach, scripted_dock2_run,
};
pub use valve::{ValveBankState, ValveParams};
