//! Hidden casting for team games (mtg-hillengine fork).
//!
//! At a real table a player can pick a card up, think about targets and mana,
//! and put it back without the opponent learning anything. Under fixed stops
//! (games between people) the server gives the other seats and spectators the
//! same: while a player is putting a spell or activated ability on the stack
//! that they started from priority, the others keep seeing the board as it was
//! when the play began, and the play's events and log lines wait. Once it is on
//! the stack the others get the real board and every withheld line at once; a
//! play the player backs out of is never shown.
//!
//! Anything another seat does meanwhile (a setting, a concession) is applied
//! to the board the others are shown as well, so they see it at once.
//!
//! Presentation policy only, like `pass_hold`: the engine and the caster's own
//! view are unchanged. Runtime bookkeeping, never persisted: a play under way
//! when the server restarts is shown to the others from then on, and so is a
//! play a takeback lands in the middle of when none was held.

use std::sync::Arc;

use engine::types::actions::GameAction;
use engine::types::events::GameEvent;
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::log::GameLogEntry;
use engine::types::player::PlayerId;

/// What one transition shows every seat but the caster, and spectators.
#[derive(Debug)]
pub enum CastView {
    /// The play is under way: the others are shown `base`, the board from
    /// before it began, with the events and log lines of anything another
    /// seat did in this transition and none of the caster's.
    Held {
        caster: PlayerId,
        base: Arc<GameState>,
        events: Vec<GameEvent>,
        log_entries: Vec<GameLogEntry>,
    },
    /// The play is on the stack (or a land played through a face choice is
    /// on the battlefield): the others get the events and log lines that were
    /// withheld, ahead of this transition's own.
    Released {
        caster: PlayerId,
        events: Vec<GameEvent>,
        log_entries: Vec<GameLogEntry>,
    },
    /// The caster backed out: the others see the state as it is now, with
    /// none of this transition's events or log lines.
    Withdrawn { caster: PlayerId },
}

impl CastView {
    /// The seat that sees everything as it happens.
    pub fn caster(&self) -> PlayerId {
        match self {
            CastView::Held { caster, .. }
            | CastView::Released { caster, .. }
            | CastView::Withdrawn { caster } => *caster,
        }
    }
}

#[derive(Debug)]
struct Held {
    caster: PlayerId,
    base: Arc<GameState>,
    events: Vec<GameEvent>,
    log_entries: Vec<GameLogEntry>,
}

impl Held {
    fn view(&self, events: Vec<GameEvent>, log_entries: Vec<GameLogEntry>) -> Arc<CastView> {
        Arc::new(CastView::Held {
            caster: self.caster,
            base: Arc::clone(&self.base),
            events,
            log_entries,
        })
    }
}

/// The play under way, if any, and what the latest human transition shows
/// the others.
#[derive(Debug, Default)]
pub struct CastHold {
    held: Option<Held>,
    transition: Option<Arc<CastView>>,
}

/// One human transition, as `CastHold::after_action` reads it.
pub struct Transition<'a> {
    pub actor: PlayerId,
    pub action: &'a GameAction,
    pub state: &'a GameState,
    pub events: &'a [GameEvent],
    pub log_entries: &'a [GameLogEntry],
    /// The engine applied the action, rather than ending an activation it
    /// could not complete.
    pub applied: bool,
    /// The transition was replaced by an approved takeback (`after_rollback`
    /// has settled the hold).
    pub rolled_back: bool,
}

/// Whether `caster` is still the one deciding, short of getting priority back.
fn still_casting(state: &GameState, caster: PlayerId) -> bool {
    state.format_config.fixed_stops
        && crate::is_acting(state, caster)
        && !matches!(
            state.waiting_for,
            WaitingFor::Priority { .. } | WaitingFor::GameOver { .. }
        )
}

/// Whether `action`, taken at priority, can begin a play. Passing, settings
/// and sandbox edits never do, and need no copy of the state.
fn could_begin_play(action: &GameAction) -> bool {
    !matches!(action, GameAction::PassPriority | GameAction::Debug(_))
        && !action.is_actor_scoped_preference()
}

impl CastHold {
    /// Called before a human action is applied (`action` is `None` while an
    /// interaction's action is not known yet). Forgets a play the state has
    /// moved past without this tracker seeing it, and returns the state the
    /// action starts from when the action could begin a play to hold.
    pub fn before_action(
        &mut self,
        state: &GameState,
        actor: PlayerId,
        action: Option<&GameAction>,
    ) -> Option<GameState> {
        self.transition = None;
        if self
            .held
            .as_ref()
            .is_some_and(|held| !still_casting(state, held.caster))
        {
            self.held = None;
        }
        let could_start = self.held.is_none()
            && state.format_config.fixed_stops
            && matches!(state.waiting_for, WaitingFor::Priority { .. })
            && crate::is_acting(state, actor)
            && action.is_none_or(could_begin_play);
        could_start.then(|| state.clone())
    }

    /// Called after a human action was applied, with the state
    /// `before_action` returned. Records what this transition shows the
    /// others; `take_transition` hands it to the publisher.
    pub fn after_action(&mut self, before: Option<GameState>, transition: Transition<'_>) {
        let Transition {
            actor,
            action,
            state,
            events,
            log_entries,
            applied,
            rolled_back,
        } = transition;
        if rolled_back {
            return;
        }
        self.transition = None;
        let Some(mut held) = self.held.take() else {
            let Some(before) = before else {
                return;
            };
            if engine::game::announcing_player(state).is_none() || !still_casting(state, actor) {
                return;
            }
            let held = Held {
                caster: actor,
                base: Arc::new(before),
                events: events.to_vec(),
                log_entries: log_entries.to_vec(),
            };
            self.transition = Some(held.view(Vec::new(), Vec::new()));
            self.held = Some(held);
            return;
        };
        let caster = held.caster;
        // Another seat acted (a setting, a concession), or the caster
        // conceded: the board the others are shown takes the same action, so
        // they see it and its lines, and still nothing of the play.
        if actor != caster || matches!(action, GameAction::Concede { .. }) {
            let mut base = (*held.base).clone();
            let shown = match engine::game::engine::apply(&mut base, actor, action.clone()) {
                Ok(result) => {
                    held.base = Arc::new(base);
                    (result.events, result.log_entries)
                }
                Err(_) => (Vec::new(), Vec::new()),
            };
            self.transition = Some(held.view(shown.0, shown.1));
            if still_casting(state, caster) {
                self.held = Some(held);
            }
            return;
        }
        if still_casting(state, caster) {
            held.events.extend_from_slice(events);
            held.log_entries.extend_from_slice(log_entries);
            self.transition = Some(held.view(Vec::new(), Vec::new()));
            self.held = Some(held);
            return;
        }
        self.transition = Some(Arc::new(
            if matches!(action, GameAction::CancelCast) || !applied {
                CastView::Withdrawn { caster }
            } else {
                // This transition's own lines are already in the update; the
                // withheld ones ride ahead of them.
                CastView::Released {
                    caster,
                    events: held.events,
                    log_entries: held.log_entries,
                }
            },
        ));
    }

    /// Called once an approved takeback has installed its state. A play the
    /// restored state is still in the middle of stays held from the same
    /// board; the withheld lines belong to the discarded branch and go.
    pub fn after_rollback(&mut self, state: &GameState) {
        self.transition = None;
        let Some(mut held) = self.held.take() else {
            return;
        };
        if still_casting(state, held.caster) && engine::game::announcing_player(state).is_some() {
            held.events.clear();
            held.log_entries.clear();
            self.transition = Some(held.view(Vec::new(), Vec::new()));
            self.held = Some(held);
        }
    }

    /// What the latest human transition shows the others, once.
    pub fn take_transition(&mut self) -> Option<Arc<CastView>> {
        self.transition.take()
    }

    /// The board `viewer` is shown in a full snapshot of `state` (a reconnect,
    /// a resync, a new spectator): the board from before the play under way,
    /// unless `viewer` is making it.
    pub fn board_for<'a>(&'a self, state: &GameState, viewer: PlayerId) -> Option<&'a GameState> {
        let held = self.held.as_ref()?;
        (held.caster != viewer && still_casting(state, held.caster)).then(|| held.base.as_ref())
    }
}
