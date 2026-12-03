//! Baselines and the lookahead teacher for SpaceBench Dock flights.
//!
//! Contract status: signatures, types and constants only. Every function body is `todo!()`, so
//! nothing in this crate is working yet.
//!
//! Library functions are deterministic and take no clock. The same `(tier, seed, teacher)` must
//! give the same [`FlightSummary`] and the same decision stream on native and `wasm32`. Only the
//! `sb_labels` binary touches files and threads.

use spacebench_dock::{
    ClassicalPilot, Command, Episode, EpisodeHashes, EpisodeMetrics, PilotDisplay,
    TerminalOutcome, Tier,
};

/// Hard cap on accepted turns in one labelled flight.
///
/// A flight that reaches the cap before it ends stops there, and its [`FlightSummary::outcome`]
/// is `None`.
pub const MAX_TURNS_PER_FLIGHT: u32 = 8000;

/// Docked, all three holds, zero safety violations.
///
/// Exactly: `metrics.outcome` is `Some(TerminalOutcome::Docked)`, every entry of
/// `metrics.holds_completed` is `true`, and `metrics.safety_violations` is `0`.
pub fn is_strict_success(metrics: &EpisodeMetrics) -> bool {
    let _ = metrics;
    todo!()
}

/// Turns, ticks and total impulse of the unmodified classical pilot on one flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReferenceFlight {
    /// Accepted turns up to and including the docking turn.
    pub turns: u32,
    /// Elapsed simulation ticks at docking.
    pub ticks: u64,
    /// Total delivered impulse (N s) at docking.
    pub impulse_n_s: f64,
}

/// Turns, ticks and impulse of the unmodified classical pilot on `(tier, seed)`, or `None` if
/// that flight is not a strict success.
///
/// Contract: computed by flying [`Teacher::Classical`] on `(tier, seed)` and applying
/// [`is_strict_success`] to the final metrics. A pure function of its inputs.
pub fn reference_flight(tier: Tier, seed: u64) -> Option<ReferenceFlight> {
    let _ = (tier, seed);
    todo!()
}

/// Coast rule: a command with no firing jet gets `coast * multiplier`, capped at `max_turn_ticks`.
///
/// Any other command is returned unchanged, including its coast. The product is taken exactly, so
/// it cannot overflow, and the cap is applied to that product.
pub fn stretch_pure_coast(cmd: Command, multiplier: u32, max_turn_ticks: u32) -> Command {
    let _ = (cmd, multiplier, max_turn_ticks);
    todo!()
}

/// Acceptance limits of the budget oracle, as factors on the reference flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OracleBudget {
    /// A candidate's total impulse must be at most `impulse_factor` times the reference impulse.
    pub impulse_factor: f64,
    /// A candidate's total ticks must be at most `time_factor` times the reference ticks.
    pub time_factor: f64,
}

/// Default oracle budget: 10 % over the reference impulse and over the reference ticks.
pub const DEFAULT_ORACLE_BUDGET: OracleBudget = OracleBudget {
    impulse_factor: 1.10,
    time_factor: 1.10,
};

/// Lookahead teacher for one decision.
///
/// `proposed` is what `pilot.decide` just returned for the current display of `episode`. `pilot`
/// is the pilot state after that `decide`. `max_turn_ticks` is `episode.brief().max_turn_ticks`.
///
/// For a pure coast the function tries the candidate lengths `c, 2c, 4c, 8c, 1000, room`, where
/// `room` is `max_turn_ticks`. Each candidate is capped at `room`. Duplicates and values below `c`
/// are dropped, and the rest are tried in ascending order. Each candidate is flown on a copy: the
/// copy steps the candidate as a pure coast, calls `note_executed` on the copied pilot, and then
/// lets the classical pilot finish. A candidate qualifies if that flight is a strict success
/// within `budget`: its total impulse is at most `budget.impulse_factor` times the reference
/// impulse, and its total ticks are at most `budget.time_factor` times the reference ticks.
///
/// Among the qualifying candidates the one with the fewest total turns wins, and the longer coast
/// wins a tie. With no qualifying candidate, or for a command that fires a jet, `proposed` is
/// returned.
///
/// Contract: `episode` and `pilot` are shared references and are not modified. The result is a
/// pure function of the arguments.
pub fn oracle_coast(
    episode: &Episode,
    pilot: &ClassicalPilot,
    proposed: Command,
    reference: &ReferenceFlight,
    budget: &OracleBudget,
) -> Command {
    let _ = (episode, pilot, proposed, reference, budget);
    todo!()
}

/// Which decision rule flies a labelled flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Teacher {
    /// The unmodified classical pilot.
    Classical,
    /// The classical pilot's decision passed through [`stretch_pure_coast`] with `multiplier`.
    CoastRule {
        /// The coast multiplier passed to [`stretch_pure_coast`].
        multiplier: u32,
    },
    /// `spacebench_dock::RandomPilot`, constructed with `seed`.
    Random {
        /// Seed of the random pilot.
        seed: u64,
    },
    /// The classical pilot's decision passed through [`oracle_coast`] under this budget.
    BudgetOracle(OracleBudget),
}

/// What one labelled flight produced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlightSummary {
    /// Tier of the flight.
    pub tier: Tier,
    /// Scenario seed of the flight.
    pub seed: u64,
    /// Teacher that flew the flight.
    pub teacher: Teacher,
    /// Result of [`is_strict_success`] on the final metrics.
    pub strict: bool,
    /// Terminal outcome. `None` only when the flight reached [`MAX_TURNS_PER_FLIGHT`] before it
    /// ended.
    pub outcome: Option<TerminalOutcome>,
    /// Accepted turns.
    pub turns: u32,
    /// Elapsed simulation ticks.
    pub ticks: u64,
    /// Total delivered impulse (N s).
    pub impulse_n_s: f64,
    /// Hold points completed, for `[250 m, 30 m, 10 m]`.
    pub holds_completed: [bool; 3],
    /// Recorded safety violations.
    pub safety_violations: u32,
    /// Final canonical hashes.
    pub hashes: EpisodeHashes,
}

/// One labelled decision, as passed to the callback of [`fly`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DecisionRecord<'a> {
    /// Zero-based index of the decision: the number of accepted turns before it.
    pub turn: u32,
    /// Simulation tick at the decision.
    pub tick: u64,
    /// The display the decision was made from.
    pub display: &'a PilotDisplay,
    /// The command the teacher's pilot decided, before any rule of the teacher changed it.
    pub teacher_cmd: Command,
    /// The command that is stepped this turn. Equal to `teacher_cmd` unless the teacher's rule
    /// changed it.
    pub executed_cmd: Command,
}

/// Flies `teacher` on `(tier, seed)`, calling `on_decision` once per turn before the step.
///
/// Per turn, in this order: the teacher's pilot decides from the current display (the classical
/// pilot for `Classical`, `CoastRule` and `BudgetOracle`; the random pilot for `Random`). That
/// decision is `teacher_cmd`. The teacher's rule then gives `executed_cmd`, which is the classical
/// decision for `Classical` and `Random`, [`stretch_pure_coast`] of it for `CoastRule`, and
/// [`oracle_coast`] of it for `BudgetOracle`. `on_decision` receives the record. The command is
/// then stepped, and the classical pilot inside is told it through `note_executed`. The classical
/// pilot is inside every flight, so for `Random` it is kept in step and does not decide.
///
/// The flight stops at the first terminal outcome, or after [`MAX_TURNS_PER_FLIGHT`] accepted
/// turns. The contract does not say what happens to `BudgetOracle` when `reference_flight` gives
/// `None`.
pub fn fly(
    tier: Tier,
    seed: u64,
    teacher: Teacher,
    on_decision: &mut dyn FnMut(&DecisionRecord<'_>),
) -> FlightSummary {
    let _ = (tier, seed, teacher, on_decision);
    todo!()
}
