//! SpaceBench Dock: scenario generation, orbital relative dynamics, sensors,
//! fault injection, replaceable IDSS Rev F contact referee, episode execution,
//! canonical hashing/replay, and an observation-only reference pilot.
//!
//! # Contract Status
//!
//! Order 2.0 is **signatures only**: every function body is `todo!()` and is
//! not working yet. Downstream orders (2.1 through 2.6 and 2.V) implement and
//! verify each module against this frozen interface.
//!
//! # Frames and Conventions
//!
//! - Units are SI unless a field name explicitly ends with `_deg` or `_deg_s`.
//! - **`I` (Inertial):** non-rotating inertial axes. Chaser displacement
//!   `state.position` is chaser CoM minus reference-orbit CoM expressed in `I`,
//!   and `state.velocity` is its inertial derivative. Chaser `state.attitude`
//!   rotates body vectors into `I`, and `state.angular_velocity` is body rate
//!   relative to `I` in body components, matching `spacebench_core`.
//! - **`H` (Hill / LVLH):** circular-orbit rotating axes `(R, T, N)` where `R`
//!   is radial-out, `T` is along-track, and `N` is orbit-normal (`R x T = N`).
//! - **`D` (Instantaneous target docking frame):** origin at the passive
//!   docking ring centre (which sits at `target_ring_in_d_m = [-5, 0, 0]` m
//!   from the station CoM along `D` axes; station hull and 200 m keep-out
//!   spheres are centred at the station CoM, not at the passive ring). At
//!   nominal alignment `(x_D, y_D, z_D) = (+T, +N, +R)`.
//!   Positive `x_D` is closing: a chaser active ring 260 m out sits at
//!   `d_ring_d = [-260, 0, 0]`, so range is `-d_ring_d[0]` and closing speed is
//!   `+u_ring_d[0]`. Body `+x` points through the chaser active ring towards
//!   the target. Zero attitude error means the active and passive scoring
//!   frames coincide (physical outward port normals oppose).
//! - All geometry offsets, vehicle mass/inertia, thruster placement, orbit
//!   mean motion, corridor bounds, impulse budgets, and turn caps are labelled
//!   `ESTIMATE` or `PROVISIONAL` unless directly sourced from `DESIGN.md`.
//!
//! # Determinism
//!
//! `no_std`, `#![forbid(unsafe_code)]`, zero heap allocation, and pinned
//! `libm` only so native and WebAssembly builds produce identical bits.

#![no_std]
#![forbid(unsafe_code)]

pub mod actuation;
pub mod contact;
pub mod episode;
pub mod events;
pub mod fault;
pub mod frames;
pub mod geometry;
pub mod orbit;
pub mod pilot;
pub mod replay;
pub mod scenario;
pub mod sensor;

/// Contract schema version committed into scenario configuration hashes.
pub const CONTRACT_VERSION: u32 = 1;

/// Canonical replay and hash encoding version.
pub const REPLAY_VERSION: u32 = 1;

pub use actuation::{Command, CommandError};
pub use contact::{ContactRule, ContactSample, ContactVerdict, FailedLimits, IdssRevFRule};
pub use episode::{Episode, EpisodeMetrics, TurnReport};
pub use events::{FailureReason, InterruptReason, TerminalOutcome, Zone};
pub use fault::FaultScheduleError;
pub use pilot::{ClassicalPilot, Pilot, RandomPilot};
pub use replay::EpisodeHashes;
pub use scenario::{PublicBrief, ScenarioError, Tier};
pub use sensor::{HillBasisBody, PilotDisplay};
