//! Baselines and the lookahead teacher for SpaceBench Dock flights.
//!
//! Contract status: signatures, types and constants only. Every function body is `todo!()`, so
//! nothing in this crate is working yet.
//!
//! Library functions are deterministic and take no clock. The same `(tier, seed, teacher)` must
//! give the same [`FlightSummary`] and the same decision stream on native and `wasm32`. Only the
//! `sb_labels` binary touches files and threads.

use spacebench_dock::{
    ClassicalPilot, Command, Episode, EpisodeHashes, EpisodeMetrics, Pilot, PilotDisplay,
    PublicBrief, RandomPilot, TerminalOutcome, Tier,
};
use spacebench_text::{ActionEncoding, project_to_ladder16};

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
    metrics.outcome == Some(TerminalOutcome::Docked)
        && metrics.holds_completed.iter().all(|&held| held)
        && metrics.safety_violations == 0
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
/// Contract: computed by flying [`Teacher::Classical`] on `(tier, seed)` under
/// `ActionEncoding::Ticks` and applying [`is_strict_success`] to the final metrics. A pure
/// function of its inputs.
pub fn reference_flight(tier: Tier, seed: u64) -> Option<ReferenceFlight> {
    let mut ignore = |_: &DecisionRecord<'_>| {};
    let summary = fly(
        tier,
        seed,
        Teacher::Classical,
        ActionEncoding::Ticks,
        &mut ignore,
    );
    if summary.strict {
        Some(ReferenceFlight {
            turns: summary.turns,
            ticks: summary.ticks,
            impulse_n_s: summary.impulse_n_s,
        })
    } else {
        None
    }
}

/// Coast rule: a command with no firing jet gets `coast * multiplier`, capped at `max_turn_ticks`.
///
/// Any other command is returned unchanged, including its coast. The product is taken exactly, so
/// it cannot overflow, and the cap is applied to that product.
pub fn stretch_pure_coast(cmd: Command, multiplier: u32, max_turn_ticks: u32) -> Command {
    if cmd.on_ticks.iter().any(|&ticks| ticks != 0) {
        return cmd;
    }
    let stretched = u64::from(cmd.coast_ticks) * u64::from(multiplier);
    // The minimum with a u32 value is at most `max_turn_ticks`, so the cast back is exact.
    let capped = stretched.min(u64::from(max_turn_ticks)) as u32;
    Command {
        coast_ticks: capped,
        ..cmd
    }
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
/// returned. `proposed` is also returned unchanged when `episode` has already ended, or when
/// `proposed` is a coast of `0` ticks.
///
/// Exact terms. "Total turns", "total impulse" and "total ticks" are `turns_taken`,
/// `total_impulse_n_s` and `elapsed_ticks` of the candidate flight's final `metrics()`, so they
/// count the whole flight from tick 0. The two budget tests are
/// `total_impulse_n_s <= budget.impulse_factor * reference.impulse_n_s` and
/// `(elapsed_ticks as f64) <= budget.time_factor * (reference.ticks as f64)`. A candidate flight
/// stops at its terminal outcome. One that reaches [`MAX_TURNS_PER_FLIGHT`] accepted turns in
/// total without ending does not qualify. After the candidate turn, the copied pilot's own
/// decisions are stepped exactly as decided, in raw ticks, with no ladder projection.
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
    let pure_coast = proposed.on_ticks.iter().all(|&ticks| ticks == 0);
    if !pure_coast || proposed.coast_ticks == 0 || episode.outcome().is_some() {
        return proposed;
    }
    let coast = proposed.coast_ticks;
    let room = episode.brief().max_turn_ticks;
    let mut candidates = [
        coast,
        coast.saturating_mul(2),
        coast.saturating_mul(4),
        coast.saturating_mul(8),
        1000,
        room,
    ];
    for candidate in &mut candidates {
        *candidate = (*candidate).min(room);
    }
    candidates.sort_unstable();
    // (total turns, coast) of the best qualifying candidate so far.
    let mut best: Option<(u32, u32)> = None;
    let mut previous: Option<u32> = None;
    for candidate in candidates {
        let duplicate = previous == Some(candidate);
        previous = Some(candidate);
        if duplicate || candidate < coast {
            continue;
        }
        let Some(turns) = candidate_turns(episode, pilot, candidate, reference, budget) else {
            continue;
        };
        let better = match best {
            None => true,
            Some((best_turns, best_coast)) => {
                turns < best_turns || (turns == best_turns && candidate > best_coast)
            }
        };
        if better {
            best = Some((turns, candidate));
        }
    }
    match best {
        Some((_, coast_ticks)) => Command {
            coast_ticks,
            ..proposed
        },
        None => proposed,
    }
}

/// Flies one candidate pure coast on copies of `episode` and `pilot`, and returns the total turns
/// of that flight when it is a strict success within `budget`, or `None` otherwise.
fn candidate_turns(
    episode: &Episode,
    pilot: &ClassicalPilot,
    coast_ticks: u32,
    reference: &ReferenceFlight,
    budget: &OracleBudget,
) -> Option<u32> {
    let mut flight = *episode;
    let mut copied_pilot = *pilot;
    let coast = Command {
        coast_ticks,
        ..Command::default()
    };
    flight.step_turn(coast).ok()?;
    copied_pilot.note_executed(coast);
    while flight.outcome().is_none() && flight.metrics().turns_taken < MAX_TURNS_PER_FLIGHT {
        let display = flight.observe();
        let cmd = copied_pilot.decide(flight.brief(), &display);
        if flight.step_turn(cmd).is_err() {
            break;
        }
        copied_pilot.note_executed(cmd);
    }
    let metrics = flight.metrics();
    let within_budget = metrics.total_impulse_n_s <= budget.impulse_factor * reference.impulse_n_s
        && (metrics.elapsed_ticks as f64) <= budget.time_factor * (reference.ticks as f64);
    (is_strict_success(&metrics) && within_budget).then_some(metrics.turns_taken)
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
    /// The reference flight the oracle used. `None` for every teacher other than `BudgetOracle`,
    /// and for `BudgetOracle` when the classical flight on `(tier, seed)` is not a strict success.
    pub reference: Option<ReferenceFlight>,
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
    /// The command the teacher's pilot decided, before any rule of the teacher and before any
    /// ladder projection.
    pub teacher_cmd: Command,
    /// The command that is stepped this turn: `teacher_cmd` after the teacher's rule and, under
    /// `Ladder16`, after `project_to_ladder16`.
    pub executed_cmd: Command,
}

/// Flies `teacher` on `(tier, seed)`, calling `on_decision` once per turn before the step.
///
/// Per turn, in this order:
///
/// 1. The teacher's pilot decides from the current display: the classical pilot for `Classical`,
///    `CoastRule` and `BudgetOracle`, and the random pilot for `Random`. That decision is
///    `teacher_cmd`.
/// 2. The teacher's rule is applied: nothing for `Classical` and `Random`, [`stretch_pure_coast`]
///    with the brief's `max_turn_ticks` for `CoastRule`, and [`oracle_coast`] for `BudgetOracle`.
/// 3. Under `ActionEncoding::Ladder16` the result goes through
///    `spacebench_text::project_to_ladder16` with the brief's `max_turn_ticks`. Under `Ticks` it
///    is left as it is. This gives `executed_cmd`.
/// 4. `on_decision` receives the record.
/// 5. `executed_cmd` is stepped. For the three classical teachers the pilot is then told it
///    through `note_executed`. A `Random` flight holds no classical pilot.
///
/// `BudgetOracle` computes [`reference_flight`] once, before the first turn, and reports it in
/// [`FlightSummary::reference`]. When it is `None`, step 2 applies nothing, so the flight is the
/// classical flight under the same `encoding`. The projection of step 3 runs after the oracle, so
/// the oracle's test was made on the command before projection.
///
/// The flight stops at the first terminal outcome, or after [`MAX_TURNS_PER_FLIGHT`] accepted
/// turns. A command the simulator refuses cannot occur under a generated brief; if one does, the
/// flight stops there as if the turn cap had been reached.
pub fn fly(
    tier: Tier,
    seed: u64,
    teacher: Teacher,
    encoding: ActionEncoding,
    on_decision: &mut dyn FnMut(&DecisionRecord<'_>),
) -> FlightSummary {
    let mut episode = Episode::new(tier, seed);
    let brief = *episode.brief();
    let reference = match teacher {
        Teacher::BudgetOracle(_) => reference_flight(tier, seed),
        Teacher::Classical | Teacher::CoastRule { .. } | Teacher::Random { .. } => None,
    };
    let mut decider = match teacher {
        Teacher::Random { seed: pilot_seed } => Decider::Random(RandomPilot::new(pilot_seed)),
        Teacher::Classical | Teacher::CoastRule { .. } | Teacher::BudgetOracle(_) => {
            Decider::Classical(Box::new(ClassicalPilot::new(&brief)))
        }
    };
    while episode.outcome().is_none() && episode.metrics().turns_taken < MAX_TURNS_PER_FLIGHT {
        let turn_start = episode.metrics();
        let display = episode.observe();
        let teacher_cmd = decider.decide(&brief, &display);
        let rule_cmd = match teacher {
            Teacher::Classical | Teacher::Random { .. } => teacher_cmd,
            Teacher::CoastRule { multiplier } => {
                stretch_pure_coast(teacher_cmd, multiplier, brief.max_turn_ticks)
            }
            Teacher::BudgetOracle(budget) => match (&reference, &decider) {
                (Some(reference), Decider::Classical(pilot)) => {
                    oracle_coast(&episode, pilot, teacher_cmd, reference, &budget)
                }
                _ => teacher_cmd,
            },
        };
        let executed_cmd = match encoding {
            ActionEncoding::Ticks => rule_cmd,
            ActionEncoding::Ladder16 => project_to_ladder16(&rule_cmd, brief.max_turn_ticks),
        };
        on_decision(&DecisionRecord {
            turn: turn_start.turns_taken,
            tick: turn_start.elapsed_ticks,
            display: &display,
            teacher_cmd,
            executed_cmd,
        });
        if episode.step_turn(executed_cmd).is_err() {
            break;
        }
        if let Decider::Classical(pilot) = &mut decider {
            pilot.note_executed(executed_cmd);
        }
    }
    let metrics = episode.metrics();
    FlightSummary {
        tier,
        seed,
        teacher,
        strict: is_strict_success(&metrics),
        outcome: metrics.outcome,
        turns: metrics.turns_taken,
        ticks: metrics.elapsed_ticks,
        impulse_n_s: metrics.total_impulse_n_s,
        holds_completed: metrics.holds_completed,
        safety_violations: metrics.safety_violations,
        hashes: episode.hashes(),
        reference,
    }
}

/// The pilot that decides for one flight. The classical pilot is boxed so the enum stays small.
enum Decider {
    Classical(Box<ClassicalPilot>),
    Random(RandomPilot),
}

impl Decider {
    fn decide(&mut self, brief: &PublicBrief, obs: &PilotDisplay) -> Command {
        match self {
            Decider::Classical(pilot) => pilot.decide(brief, obs),
            Decider::Random(pilot) => pilot.decide(brief, obs),
        }
    }
}
