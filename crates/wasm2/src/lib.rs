//! WebAssembly exports and shared native parity entry points for SpaceBench v2
//! (`crates/env` and `crates/dock2` Phases 1–5).
//!
//! Strictly isolated from frozen v1 `crates/wasm`. Imports nothing so Node
//! instantiates the `.wasm` module with an empty import object.

use spacebench_core::DT;
use spacebench_dock2::{
    scripted_closed_loop_run, scripted_dock2_run, scripted_sensors_run, scripted_soft_capture_run,
};
use spacebench_env::scripted_env_run;

/// Fixed 64-bit ABI probe value confirming u64 return marshaling on native & Wasm.
pub const ABI_PROBE_V2: u64 = 0x2026_1205_cafe_babe;

/// Returns [`ABI_PROBE_V2`] across the C/Wasm ABI boundary.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_v2_abi_probe() -> u64 {
    ABI_PROBE_V2
}

/// Runs `crates/env` full coupled 6-DOF orbital + Encke + J2/J3/J4 + drag +
/// conical SRP/eclipse + gravity-gradient propagation for `ticks` at `DT = 0.005 s`
/// and returns the per-tick chained FNV-1a whole-state hash.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_v2_env_run(seed: u64, ticks: u32) -> u64 {
    scripted_env_run(seed, ticks, DT)
}

/// Runs `crates/dock2` full closed-loop As-Flown Nominal ISS approach (16-Draco
/// layout/dispatcher, valve lag/MIB, propellant depletion, plume tracking, full
/// `crates/env` perturbations) for up to `ticks` and returns the per-tick chained
/// FNV-1a whole-state hash.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_v2_dock2_run(seed: u64, ticks: u64) -> u64 {
    scripted_dock2_run(seed, ticks)
}

/// Runs Phase 3 relative navigation sensor suite (`sensors.rs`) across a conical
/// orbital eclipse transition and returns the per-tick chained FNV-1a hash.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_v2_sensors_run(seed: u64, ticks: u32) -> u64 {
    scripted_sensors_run(seed, ticks)
}

/// Runs Phase 4 6-strut Stewart hexapod compliant soft-capture & hard-capture
/// simulator (`soft_capture.rs`) and returns the per-tick chained FNV-1a hash.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_v2_soft_capture_run(seed: u64, ticks: u32) -> u64 {
    scripted_soft_capture_run(seed, ticks)
}

/// Runs Phase 5 end-to-end closed-loop 12-state ES-EKF GNC -> Free Drift ->
/// 6-DOF hexapod soft-capture -> hard-capture mission (`closed_loop.rs`) and
/// returns the per-tick chained whole-state FNV-1a hash.
#[unsafe(no_mangle)]
pub extern "C" fn spacebench_v2_closed_loop_run(seed: u64, max_approach_ticks: u64) -> u64 {
    scripted_closed_loop_run(seed, max_approach_ticks)
}
