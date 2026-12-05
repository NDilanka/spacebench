//! The state behind one handle: an episode, an optional classical pilot and the teacher caches.
//!
//! Every change is computed on copies and committed only when the call succeeds, so a rejected
//! action or a too-small buffer changes nothing that a caller can observe.

use spacebench_dock::{ClassicalPilot, Command, Episode, Pilot, Tier, TurnReport};
use spacebench_labels::{
    OracleBudget, ReferenceFlight, is_strict_success, oracle_coast, reference_flight,
    stretch_pure_coast,
};
use spacebench_text::{
    ActionEncoding, parse_action, project_to_ladder16, render_action, render_brief,
    render_display,
};

use crate::codes::{INTERNAL, command_detail, interrupt_code, outcome_code, parse_detail};
use crate::{
    SB_ERR_ACTION_PARSE, SB_ERR_COMMAND, SB_ERR_EPISODE_ENDED, SB_ERR_NO_REFERENCE,
    SB_ERR_NO_TEACHER, SbHashes, SbMetrics, SbTurn,
};

/// A teacher query with its parameter already checked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TeacherKind {
    /// The classical decision.
    Classical,
    /// The classical decision through the coast rule with this multiplier.
    CoastRule { multiplier: u32 },
    /// The classical decision through the budget oracle with these limits.
    BudgetOracle(OracleBudget),
}

/// A rejected step: the status, and the turn record that `sb_step_text` writes to `*out`.
pub(crate) struct Rejected {
    pub(crate) status: i32,
    pub(crate) turn: SbTurn,
}

/// A teacher text rendered on copies of the pilot and the decision. It is committed by
/// `Session::teacher_apply` only after the text has been written to the caller's buffer.
pub(crate) struct Staged {
    pub(crate) text: String,
    pilot: ClassicalPilot,
    decision: Command,
}

/// One episode with its teacher state. `Clone` copies all of it, which is what `sb_clone` needs.
#[derive(Clone)]
pub(crate) struct Session {
    tier: Tier,
    seed: u64,
    episode: Episode,
    pilot: Option<ClassicalPilot>,
    /// The classical decision of the current turn, once one has been made.
    decision: Option<Command>,
    /// `None` until the first oracle request; then the reference flight, or `None` if it is not
    /// a strict success.
    reference: Option<Option<ReferenceFlight>>,
}

impl Session {
    pub(crate) fn new(tier: Tier, seed: u64, teacher: bool) -> Self {
        let episode = Episode::new(tier, seed);
        let pilot = teacher.then(|| ClassicalPilot::new(episode.brief()));
        Self {
            tier,
            seed,
            episode,
            pilot,
            decision: None,
            reference: None,
        }
    }

    pub(crate) fn brief_text(&self, encoding: ActionEncoding) -> Result<String, i32> {
        let mut text = String::new();
        render_brief(self.episode.brief(), encoding, &mut text).map_err(|_| INTERNAL)?;
        Ok(text)
    }

    pub(crate) fn display_text(&self) -> Result<String, i32> {
        let mut text = String::new();
        let precision = &self.episode.brief().display_precision;
        render_display(&self.episode.observe(), precision, &mut text).map_err(|_| INTERNAL)?;
        Ok(text)
    }

    /// Parses and steps one action. A parse error or a command error changes nothing.
    ///
    /// On success the classical pilot decides once for this turn, on the display from before the
    /// step, unless a teacher query already did, and then hears the executed command.
    pub(crate) fn step(&mut self, encoding: ActionEncoding, text: &str) -> Result<SbTurn, Rejected> {
        let command = match parse_action(text, encoding) {
            Ok(command) => command,
            Err(err) => return Err(self.rejected(SB_ERR_ACTION_PARSE, parse_detail(&err))),
        };
        let display = self.episode.observe();
        let mut next = self.episode;
        let report = match next.step_turn(command) {
            Ok(report) => report,
            Err(err) => return Err(self.rejected(SB_ERR_COMMAND, command_detail(&err))),
        };
        let decided = self.decision.is_some();
        self.pilot = self.pilot.map(|mut pilot| {
            if !decided {
                pilot.decide(self.episode.brief(), &display);
            }
            pilot.note_executed(command);
            pilot
        });
        self.episode = next;
        self.decision = None;
        Ok(turn_record(report))
    }

    /// Computes the teacher text for the current turn without changing the session.
    ///
    /// The classical decision is made here if this turn has none yet. The oracle's reference flight
    /// is computed here at the first oracle request and then kept, even when it is not a strict
    /// success.
    pub(crate) fn teacher_stage(
        &mut self,
        kind: TeacherKind,
        encoding: ActionEncoding,
    ) -> Result<Staged, i32> {
        let mut pilot = self.pilot.ok_or(SB_ERR_NO_TEACHER)?;
        if self.episode.outcome().is_some() {
            return Err(SB_ERR_EPISODE_ENDED);
        }
        let decision = match self.decision {
            Some(decision) => decision,
            None => pilot.decide(self.episode.brief(), &self.episode.observe()),
        };
        let max_turn_ticks = self.episode.brief().max_turn_ticks;
        let command = match kind {
            TeacherKind::Classical => decision,
            TeacherKind::CoastRule { multiplier } => {
                stretch_pure_coast(decision, multiplier, max_turn_ticks)
            }
            TeacherKind::BudgetOracle(budget) => {
                let Some(reference) = self.known_reference() else {
                    return Err(SB_ERR_NO_REFERENCE);
                };
                oracle_coast(&self.episode, &pilot, decision, &reference, &budget)
            }
        };
        let command = match encoding {
            ActionEncoding::Ticks => command,
            ActionEncoding::Ladder16 => project_to_ladder16(&command, max_turn_ticks),
        };
        let mut text = String::new();
        render_action(&command, encoding, &mut text).map_err(|_| INTERNAL)?;
        Ok(Staged {
            text,
            pilot,
            decision,
        })
    }

    /// Commits a staged teacher query: the pilot has decided and the decision is kept for the turn.
    pub(crate) fn teacher_apply(&mut self, staged: Staged) {
        self.pilot = Some(staged.pilot);
        self.decision = Some(staged.decision);
    }

    pub(crate) fn metrics(&self) -> SbMetrics {
        let metrics = self.episode.metrics();
        SbMetrics {
            elapsed_ticks: metrics.elapsed_ticks,
            total_impulse_n_s: metrics.total_impulse_n_s,
            remaining_impulse_n_s: self.episode.truth().remaining_impulse_n_s,
            turns_taken: metrics.turns_taken,
            safety_violations: metrics.safety_violations,
            outcome: outcome_code(metrics.outcome),
            holds_completed: metrics.holds_completed.map(u8::from),
            strict_success: u8::from(is_strict_success(&metrics)),
        }
    }

    pub(crate) fn hashes(&self) -> SbHashes {
        let hashes = self.episode.hashes();
        SbHashes {
            config: hashes.config_hash,
            truth: hashes.truth_hash,
            display: hashes.display_hash,
            command: hashes.command_hash,
            outcome: hashes.outcome_hash,
        }
    }

    fn rejected(&self, status: i32, detail: i32) -> Rejected {
        Rejected {
            status,
            turn: SbTurn {
                elapsed_turn_ticks: 0,
                interrupt: 0,
                interrupt_arg: 0,
                outcome: outcome_code(self.episode.outcome()),
                detail,
            },
        }
    }

    fn known_reference(&mut self) -> Option<ReferenceFlight> {
        if self.reference.is_none() {
            self.reference = Some(reference_flight(self.tier, self.seed));
        }
        self.reference.flatten()
    }
}

fn turn_record(report: TurnReport) -> SbTurn {
    let (interrupt, interrupt_arg) = interrupt_code(report.interrupt);
    SbTurn {
        elapsed_turn_ticks: report.elapsed_turn_ticks,
        interrupt,
        interrupt_arg,
        outcome: outcome_code(report.outcome),
        detail: 0,
    }
}
