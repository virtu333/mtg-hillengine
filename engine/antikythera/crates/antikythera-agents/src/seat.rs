//! Seats and the game driver: the seam between the engine and whatever
//! plays it. An [`Agent`] is a seat that always answers; a [`Controller`]
//! is a seat that can fail (a language model behind a network call, a
//! person who disconnects) and can leave a note about its decision for the
//! `GameRecord`. [`play`] is the one loop that asks the seats and steps the
//! engine.
//!
//! The driver takes the engine by `&mut` and adds notes to the caller's
//! vector, so a game that stops on a seat's error is not lost: the engine
//! still holds every action taken, and calling [`play`] again carries on
//! from the same decision. Across processes, `GameRecord::replay` rebuilds
//! the engine first.

use antikythera_core::decision::{ChoiceId, Decision, StepResult};
use antikythera_core::engine::{Engine, EngineError};
use antikythera_core::ids::PlayerId;
use antikythera_core::record::DecisionNote;
use antikythera_core::state::GameResult;

use crate::Agent;

/// Why a seat could not answer.
pub type SeatError = Box<dyn std::error::Error + Send + Sync>;

/// A seat's answer to one decision.
#[derive(Clone, Debug)]
pub struct Answer {
    pub choice: ChoiceId,
    /// Kept with the game's record. The driver fills in `action` and
    /// `player`; the rest is the seat's.
    pub note: Option<DecisionNote>,
}

impl From<ChoiceId> for Answer {
    fn from(choice: ChoiceId) -> Self {
        Answer { choice, note: None }
    }
}

/// Whatever plays a seat.
pub trait Controller {
    /// Choose one of `decision.options`. An error stops the game where it
    /// is, with nothing stepped, so the same decision can be asked again.
    fn decide(&mut self, engine: &Engine, decision: &Decision) -> Result<Answer, SeatError>;
}

/// Every agent is a seat that never fails and leaves no notes.
impl<A: Agent> Controller for A {
    fn decide(&mut self, engine: &Engine, decision: &Decision) -> Result<Answer, SeatError> {
        Ok(self.choose_in(engine, decision).into())
    }
}

/// An auto-pass policy: the choice for a decision the seat is not asked.
pub type Automatic<'a> = &'a dyn Fn(&Decision) -> Option<ChoiceId>;

/// The harness's rules for one call of [`play`]. None of them is a rule of
/// the game.
#[derive(Clone, Copy)]
pub struct Rules<'a> {
    /// Decisions this call may take (automatic ones included) before it
    /// returns [`End::DecisionLimit`].
    pub max_decisions: u32,
    /// Decisions answered without asking the seat (an auto-pass policy).
    pub automatic: Option<Automatic<'a>>,
    /// Checked before every decision; true ends the call with
    /// [`End::Stopped`] (a puzzle stops when its turn ends).
    pub stop: Option<&'a dyn Fn(&Engine) -> bool>,
}

impl Rules<'_> {
    pub fn limit(max_decisions: u32) -> Self {
        Rules {
            max_decisions,
            automatic: None,
            stop: None,
        }
    }
}

/// How a call of [`play`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Over(GameResult),
    Stopped,
    DecisionLimit,
}

impl End {
    pub fn result(self) -> Option<GameResult> {
        match self {
            End::Over(r) => Some(r),
            End::Stopped | End::DecisionLimit => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Played {
    pub end: End,
    /// Decisions taken in this call.
    pub decisions: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum PlayError {
    /// The seat could not answer. Nothing was stepped.
    #[error("player {} could not answer: {source}", player.0 + 1)]
    Seat {
        player: PlayerId,
        #[source]
        source: SeatError,
    },
    /// The seat answered with something that is not an option.
    #[error("player {} answered illegally: {source}", player.0 + 1)]
    Illegal {
        player: PlayerId,
        #[source]
        source: EngineError,
    },
}

/// Ask the seats and step the engine until the game is over, `rules` end
/// the call, or a seat fails. Notes the seats leave are added to `notes`
/// with their action index.
pub fn play(
    engine: &mut Engine,
    seats: &mut [&mut dyn Controller; 2],
    rules: &Rules<'_>,
    notes: &mut Vec<DecisionNote>,
) -> Result<Played, PlayError> {
    let mut decisions = 0u32;
    let end = loop {
        if rules.stop.is_some_and(|stop| stop(engine)) {
            break End::Stopped;
        }
        let (player, answer) = match engine.current() {
            StepResult::Over(r) => break End::Over(*r),
            StepResult::Decision(d) => {
                if decisions >= rules.max_decisions {
                    break End::DecisionLimit;
                }
                let answer = match rules.automatic.and_then(|auto| auto(d)) {
                    Some(choice) => choice.into(),
                    None => seats[d.player.index()]
                        .decide(engine, d)
                        .map_err(|source| PlayError::Seat {
                            player: d.player,
                            source,
                        })?,
                };
                (d.player, answer)
            }
        };
        let action = engine.history().len();
        engine
            .step(answer.choice)
            .map_err(|source| PlayError::Illegal { player, source })?;
        decisions += 1;
        if let Some(mut note) = answer.note {
            note.action = action;
            note.player = player.0;
            notes.push(note);
        }
    };
    Ok(Played { end, decisions })
}
