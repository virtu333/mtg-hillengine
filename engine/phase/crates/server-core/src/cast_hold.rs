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
//! Presentation policy only, like `pass_hold`: the engine and the caster's own
//! view are unchanged. Runtime bookkeeping, never persisted: a play under way
//! when the server restarts is shown to the others from then on.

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
    /// before it began, with none of this transition's events or log lines.
    Held {
        caster: PlayerId,
        base: Arc<GameState>,
    },
    /// The play is on the stack: the others get the events and log lines that
    /// were withheld, ahead of this transition's own.
    Released {
        caster: PlayerId,
        events: Vec<GameEvent>,
        log_entries: Vec<GameLogEntry>,
    },
    /// The caster backed out: the others see the state as it is now, which is
    /// the board they were shown, with none of this transition's events or
    /// log lines.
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
    /// The transition was replaced by an approved takeback.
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

impl CastHold {
    /// Called before a human action is applied. Forgets a play the state has
    /// moved past without this tracker seeing it, and returns the state the
    /// action starts from when the action could begin a play to hold.
    pub fn before_action(&mut self, state: &GameState, actor: PlayerId) -> Option<GameState> {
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
            && crate::is_acting(state, actor);
        could_start.then(|| state.clone())
    }

    /// Called after a human action was applied, with the state
    /// `before_action` returned. Records what this transition shows the
    /// others; `take_transition` hands it to the publisher.
    pub fn after_action(&mut self, before: Option<GameState>, transition: Transition<'_>) {
        self.transition = None;
        let Transition {
            actor,
            action,
            state,
            events,
            log_entries,
            rolled_back,
        } = transition;
        let Some(mut held) = self.held.take() else {
            let Some(before) = before else {
                return;
            };
            if rolled_back
                || engine::game::announcing_player(state).is_none()
                || !still_casting(state, actor)
            {
                return;
            }
            let base = Arc::new(before);
            self.transition = Some(Arc::new(CastView::Held {
                caster: actor,
                base: Arc::clone(&base),
            }));
            self.held = Some(Held {
                caster: actor,
                base,
                events: events.to_vec(),
                log_entries: log_entries.to_vec(),
            });
            return;
        };
        // A takeback replaced the game: the withheld lines describe a branch
        // that no longer exists, and the restored state is shown as it is.
        if rolled_back {
            return;
        }
        let caster = held.caster;
        if still_casting(state, caster) {
            if actor == caster {
                held.events.extend_from_slice(events);
                held.log_entries.extend_from_slice(log_entries);
            } else if action.is_actor_scoped_preference() {
                // Another seat changed one of its own settings (stops, hand
                // order): its view must show it, so the board it is shown
                // takes the same change.
                let mut base = (*held.base).clone();
                if engine::game::engine::apply(&mut base, actor, action.clone()).is_ok() {
                    held.base = Arc::new(base);
                }
            }
            self.transition = Some(Arc::new(CastView::Held {
                caster,
                base: Arc::clone(&held.base),
            }));
            self.held = Some(held);
            return;
        }
        // The play is over. Another seat's action that ended it (a concession,
        // say) is shown as it happened; the withheld lines go unsent.
        if actor != caster {
            return;
        }
        let on_stack =
            !matches!(action, GameAction::CancelCast) && state.stack.len() > held.base.stack.len();
        if on_stack {
            // This transition's own lines are already in the update; the
            // withheld ones ride ahead of them.
            self.transition = Some(Arc::new(CastView::Released {
                caster,
                events: held.events,
                log_entries: held.log_entries,
            }));
        } else if !matches!(state.waiting_for, WaitingFor::GameOver { .. }) {
            self.transition = Some(Arc::new(CastView::Withdrawn { caster }));
        }
    }

    /// What the latest human transition shows the others, once.
    pub fn take_transition(&mut self) -> Option<Arc<CastView>> {
        self.transition.take()
    }

    /// The board `viewer` is shown in a full snapshot of `state` (a reconnect
    /// or a new spectator): the board from before the play under way, unless
    /// `viewer` is making it.
    pub fn board_for<'a>(&'a self, state: &GameState, viewer: PlayerId) -> Option<&'a GameState> {
        let held = self.held.as_ref()?;
        (held.caster != viewer && still_casting(state, held.caster)).then(|| held.base.as_ref())
    }
}
