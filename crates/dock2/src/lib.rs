//! SpaceBench v2 (`CONTRACT_VERSION = 2`, `REPLAY_VERSION = 2`) Flight-Fidelity
//! Spacecraft Propulsion, Actuation, Plume Impingement, Relative Navigation
//! Sensors (Phase 3), Compliant Soft-Capture Hexapod (Phase 4), 12-State ES-EKF
//! Closed-Loop GNC & End-to-End Soft-Capture Handoff (Phase 5), and As-Flown
//! Nominal ISS Scenario Crate (`#![no_std]`, `#![forbid(unsafe_code)]`).
//!
//! Strictly isolated from frozen v1 Halo crates (`crates/core`, `crates/dock`,
//! `crates/ffi`, `crates/text`, `crates/labels`, `crates/export`).

#![no_std]
#![forbid(unsafe_code)]

pub mod closed_loop;
pub mod depletion;
pub mod draco;
pub mod esekf;
pub mod plume;
pub mod scenario2;
pub mod sensors;
pub mod soft_capture;
pub mod valve;

/// SpaceBench v2 contract schema version (strictly distinct from frozen v1 = 1).
pub const CONTRACT_VERSION: u32 = 2;

/// SpaceBench v2 replay & canonical state hash version (strictly distinct from frozen v1 = 1).
pub const REPLAY_VERSION: u32 = 2;

pub use closed_loop::{
    ClosedLoopConfig, ClosedLoopMissionPhase, ClosedLoopOutcome, compute_closed_loop_gnc_wrench,
    run_closed_loop_mission, scripted_closed_loop_run,
};
pub use depletion::MassPropertyState;
pub use draco::{
    DispatchResult, NUM_DRACO, Wrench6, dispatch_wrench_6dof, dragon2_draco_layout,
    effectiveness_matrix, wrench_from_throttles,
};
pub use esekf::{
    ESEKF_DIM, EsEkf12, EsEkfConfig, GncNavEstimate, Mat12, TargetOrbitalContext, hash_esekf_state,
    quat_log,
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
pub use sensors::{
    DRAGONEYE_ARRAY_DIM, DRAGONEYE_CADENCE_HZ, DRAGONEYE_CADENCE_TICKS, DRAGONEYE_IFOV_RAD,
    DRAGONEYE_MAX_RANGE_M, DRAGONEYE_SATURATION_SPIKE_M, ImuMeasurement, LidarMeasurement,
    OPTICAL_PDT_FLOODLIGHT_RANGE_M, OPTICAL_PDT_MAX_RANGE_M, OPTICAL_PDT_SUN_KEEPOUT_RAD,
    OpticalPdtMeasurement, RelNavSensorSuite, STAR_TRACKER_EARTH_LIMB_MARGIN_RAD,
    SensorFaultConfig, SensorFixtureSummary, SensorPacket, SensorStatus, SensorSuiteConfig,
    StarTrackerMeasurement, dragoneye_range_sigma_m, earth_apparent_radius_rad, hash_sensor_packet,
    optical_pdt_sigmas, run_sensors_eclipse_fixture, scripted_sensors_run,
};
pub use soft_capture::{
    CapturePhase, ContactInit, HexapodParams, IDSS_DYNAMIC_COMPRESSION_MAX_DURATION_S,
    IDSS_MAX_BENDING_NM, IDSS_MAX_DYNAMIC_COMPRESSION_N, IDSS_MAX_SHEAR_N,
    IDSS_MAX_STATIC_COMPRESSION_N, IDSS_MAX_TENSION_N, IDSS_MAX_TORSION_NM, IDSS_NUM_HARD_HOOKS,
    IDSS_SCS_RING_RADIUS_M, IDSS_SEAL_CLOSURE_LOAD_N, InterfaceLoads, NUM_HEXAPOD_STRUTS,
    NUM_MICROSWITCHES, NUM_PETALS, SoftCaptureState, hash_soft_capture_state,
    scripted_soft_capture_run,
};
pub use valve::{ValveBankState, ValveParams};
