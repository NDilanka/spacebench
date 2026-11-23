//! Observation-only pilot boundary (`DESIGN.md` section 4.5).
//!
//! This module imports ONLY [`PublicBrief`], [`PilotDisplay`], and [`Command`].
//! It never imports `Episode`, `EpisodeTruth`, `Scenario`, `FaultState`, or
//! `SensorState`, enforcing the same information boundary as an LLM pilot.
//!
//! **Host guarantee:** Rust module visibility prevents this module from naming
//! private referee fields, while keeping `Episode` instances (including their
//! `Debug` formatting, `metrics()`, and `hashes()`) isolated on the host side
//! is a host-level responsibility.

use crate::actuation::Command;
use crate::scenario::PublicBrief;
use crate::sensor::PilotDisplay;

/// Common interface for classical reference pilots and negative-control baselines.
pub trait Pilot {
    /// Chooses the next pulse-and-coast [`Command`] strictly from the public
    /// brief and current quantized [`PilotDisplay`].
    fn decide(&mut self, brief: &PublicBrief, obs: &PilotDisplay) -> Command;
}

/// Phase-based, observation-only classical reference pilot designed to dock all
/// six tiers using only [`PublicBrief`] and [`PilotDisplay`].
#[derive(Clone, Copy, Debug)]
pub struct ClassicalPilot {
    /// Internal opaque state expanded in Order 2.5.
    brief_tier: u8,
}

impl ClassicalPilot {
    /// Constructs a fresh classical pilot initialized solely from `brief`.
    pub fn new(brief: &PublicBrief) -> Self {
        let _ = brief;
        todo!("order 2.5: implement ClassicalPilot::new")
    }
}

impl Pilot for ClassicalPilot {
    fn decide(&mut self, brief: &PublicBrief, obs: &PilotDisplay) -> Command {
        let _ = (self.brief_tier, brief, obs);
        todo!("order 2.5: implement ClassicalPilot::decide")
    }
}

/// Deterministic random-command negative-control baseline.
#[derive(Clone, Copy, Debug)]
pub struct RandomPilot {
    rng: u64,
}

impl RandomPilot {
    /// Constructs a deterministic random pilot from `seed`.
    pub fn new(seed: u64) -> Self {
        let _ = seed;
        todo!("order 2.5: implement RandomPilot::new")
    }
}

impl Pilot for RandomPilot {
    fn decide(&mut self, brief: &PublicBrief, obs: &PilotDisplay) -> Command {
        let _ = (self.rng, brief, obs);
        todo!("order 2.5: implement RandomPilot::decide")
    }
}
