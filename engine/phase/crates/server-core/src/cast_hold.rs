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
//! to the board the others are shown as well, so they see it at once. A game
//! of a match that ends in the middle of a play (a concession) leaves the play
//! on the real board between games, so the others keep the board from before
//! it, with the between-games choices applied, until the next game's board.
//!
//! Presentation policy only, like `pass_hold`: the engine and the caster's own
//! view are unchanged. Runtime bookkeeping, never persisted: a play under way
//! when the server restarts is shown to the others from then on, and so is a
//! play a takeback lands in the middle of when none was held.

use std::sync::Arc;

use engine::types::actions::GameAction;
use engine::types::events::{ActivatedAbilityKind, GameEvent};
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::log::GameLogEntry;
use engine::types::match_config::MatchPhase;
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
        /// The others decide on `base` themselves (between games, after a
        /// game that ended mid-play): they get their decisions. While the play
        /// is under way the decision is the caster's, and they get none.
        decisions: bool,
    },
    /// The play is made (a spell cast, an ability activated, a land played),
    /// or another seat has to answer in the middle of it: the others get the
    /// events and log lines that were withheld, ahead of this transition's
    /// own.
    Released {
        caster: PlayerId,
        events: Vec<GameEvent>,
        log_entries: Vec<GameLogEntry>,
    },
    /// The play ended without being made (the caster backed out, or the
    /// engine withdrew it): the others see the state as it is now, with none
    /// of this transition's events or log lines.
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
    /// Whose play it is, as the engine names it (the caster, unless the
    /// caster controls another player's turn).
    announcer: PlayerId,
    base: Arc<GameState>,
    events: Vec<GameEvent>,
    log_entries: Vec<GameLogEntry>,
    /// The game ended in the middle of the play; the hold lasts while the
    /// match is between games after this game number (`between_games`).
    ended: Option<u8>,
}

impl Held {
    /// Applies another seat's action (or the caster's concession) to `base`
    /// as well, returning the lines it makes there.
    fn replay(
        &mut self,
        actor: PlayerId,
        action: &GameAction,
    ) -> (Vec<GameEvent>, Vec<GameLogEntry>) {
        let mut base = (*self.base).clone();
        match engine::game::engine::apply(&mut base, actor, action.clone()) {
            Ok(result) => {
                self.base = Arc::new(base);
                (result.events, result.log_entries)
            }
            Err(_) => (Vec::new(), Vec::new()),
        }
    }

    /// Whether the others are still shown `base` for `state`.
    fn holds(&self, state: &GameState) -> bool {
        match self.ended {
            Some(game_number) => between_games(state, game_number),
            None => still_casting(state, self.caster),
        }
    }

    fn view(&self, events: Vec<GameEvent>, log_entries: Vec<GameLogEntry>) -> Arc<CastView> {
        self.view_deciding(events, log_entries, self.ended.is_some())
    }

    fn view_deciding(
        &self,
        events: Vec<GameEvent>,
        log_entries: Vec<GameLogEntry>,
        decisions: bool,
    ) -> Arc<CastView> {
        Arc::new(CastView::Held {
            caster: self.caster,
            base: Arc::clone(&self.base),
            events,
            log_entries,
            decisions,
        })
    }

    /// Whether the play, now that its maker has priority back, left
    /// something behind: an object put on the stack, or a card gone from
    /// their hand. Keyword actions (equip, crew) and special actions (plot,
    /// suspend) report no play event; a play the engine took back leaves
    /// neither.
    fn left_its_mark(&self, state: &GameState) -> bool {
        let hand = |state: &GameState| {
            state
                .players
                .get(usize::from(self.announcer.0))
                .map_or(0, |player| player.hand.len())
        };
        state.stack.len() > self.base.stack.len() || hand(state) < hand(&self.base)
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
    /// The transition was replaced by an approved takeback (`after_rollback`
    /// has settled the hold).
    pub rolled_back: bool,
}

/// Whether a game is being played (not over, not between games of a match).
fn in_game(state: &GameState) -> bool {
    state.match_phase == MatchPhase::InGame
        && state.game_end.is_none()
        && !matches!(state.waiting_for, WaitingFor::GameOver { .. })
}

/// Whether the match is between games, after the game numbered `game_number`
/// began (the engine numbers the next game as soon as one ends).
fn between_games(state: &GameState, game_number: u8) -> bool {
    state.match_phase == MatchPhase::BetweenGames && state.game_number == game_number
}

/// Whether `caster` is still the one deciding in a game under way, short of
/// getting priority back.
fn still_casting(state: &GameState, caster: PlayerId) -> bool {
    state.format_config.fixed_stops
        && in_game(state)
        && crate::is_acting(state, caster)
        && !matches!(state.waiting_for, WaitingFor::Priority { .. })
}

/// Whether `events` make `caster`'s play: the spell becomes cast (CR 601.2i),
/// the ability activated (CR 602.2i), or the land played (CR 305.1). Mana
/// abilities activated while paying do not.
fn makes_play(events: &[GameEvent], caster: PlayerId) -> bool {
    events.iter().any(|event| match event {
        GameEvent::SpellCast { controller, .. } => *controller == caster,
        GameEvent::AbilityActivated {
            player_id, kind, ..
        } => *player_id == caster && *kind != ActivatedAbilityKind::Mana,
        GameEvent::LandPlayed { player_id, .. } => *player_id == caster,
        _ => false,
    })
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
        if self.held.as_ref().is_some_and(|held| !held.holds(state)) {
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
            let Some(announcer) = engine::game::announcing_player(state) else {
                return;
            };
            if !still_casting(state, actor) || makes_play(events, announcer) {
                return;
            }
            let held = Held {
                caster: actor,
                announcer,
                base: Arc::new(before),
                events: events.to_vec(),
                log_entries: log_entries.to_vec(),
                ended: None,
            };
            self.transition = Some(held.view(Vec::new(), Vec::new()));
            self.held = Some(held);
            return;
        };
        let caster = held.caster;
        if let Some(game_number) = held.ended {
            // Between games after a game that ended mid-play: once the next
            // game's board (or the match's end) replaces the one holding the
            // play, everyone is shown the state as it is.
            if !between_games(state, game_number) {
                return;
            }
            let shown = held.replay(actor, action);
            self.transition = Some(held.view(shown.0, shown.1));
            self.held = Some(held);
            return;
        }
        // Another seat acted (a setting, a concession), or the caster
        // conceded: the board the others are shown takes the same action, so
        // they see it and its lines, and still nothing of the play.
        if actor != caster || matches!(action, GameAction::Concede { .. }) {
            let shown = held.replay(actor, action);
            let keep = if still_casting(state, caster) {
                true
            } else if state.match_phase == MatchPhase::BetweenGames
                && between_games(&held.base, state.game_number)
            {
                // The game ended mid-play and the match goes on: the real
                // board still holds the play until the next game, and the
                // others decide their sideboarding on the one shown.
                held.ended = Some(state.game_number);
                true
            } else {
                false
            };
            // A hold that ends here (the game is over, or the caster left a
            // game that goes on) hands the next decision to its maker.
            self.transition =
                Some(held.view_deciding(shown.0, shown.1, !keep || held.ended.is_some()));
            if keep {
                self.held = Some(held);
            }
            return;
        }
        let announcer = held.announcer;
        if makes_play(events, announcer) {
            // This transition's own lines are already in the update; the
            // withheld ones ride ahead of them.
            self.transition = Some(Arc::new(CastView::Released {
                caster,
                events: held.events,
                log_entries: held.log_entries,
            }));
            return;
        }
        if still_casting(state, caster) {
            held.events.extend_from_slice(events);
            held.log_entries.extend_from_slice(log_entries);
            self.transition = Some(held.view(Vec::new(), Vec::new()));
            self.held = Some(held);
            return;
        }
        let made = !matches!(action, GameAction::CancelCast)
            && in_game(state)
            && (engine::game::announcing_player(state) == Some(announcer)
                || (matches!(state.waiting_for, WaitingFor::Priority { .. })
                    && held.left_its_mark(state)));
        self.transition = Some(Arc::new(if made {
            // Made without a play event (a keyword or special action), or
            // another seat has to answer in the middle of it (an opponent's
            // choice while paying): it is shown from here on.
            CastView::Released {
                caster,
                events: held.events,
                log_entries: held.log_entries,
            }
        } else {
            CastView::Withdrawn { caster }
        }));
    }

    /// Called once an approved takeback has installed its state. A play the
    /// restored state is still in the middle of stays held from the same
    /// board; the withheld lines belong to the discarded branch and go.
    pub fn after_rollback(&mut self, state: &GameState) {
        self.transition = None;
        let Some(mut held) = self.held.take() else {
            return;
        };
        if held.ended.is_none()
            && still_casting(state, held.caster)
            && engine::game::announcing_player(state).is_some()
        {
            held.events.clear();
            held.log_entries.clear();
            self.transition = Some(held.view(Vec::new(), Vec::new()));
            self.held = Some(held);
        }
    }

    /// What the latest human transition shows the others, without taking it.
    pub fn peek_transition(&self) -> Option<&CastView> {
        self.transition.as_deref()
    }

    /// Whether a play is held at all.
    pub fn is_holding(&self) -> bool {
        self.held.is_some()
    }

    /// Whether `player`'s own play is under way in `state` and hidden from
    /// the others (mtg-hillengine fork).
    pub fn holds_play_of(&self, state: &GameState, player: PlayerId) -> bool {
        self.held
            .as_ref()
            .is_some_and(|held| held.caster == player && held.ended.is_none() && held.holds(state))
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
        (held.caster != viewer && held.holds(state)).then(|| held.base.as_ref())
    }

    /// Whether a play under way, made by another seat than `viewer`, may be
    /// hidden from `viewer`. Errs towards yes: a play the state has moved
    /// past counts until the next action forgets it.
    pub fn may_hide_from(&self, viewer: PlayerId) -> bool {
        self.held.as_ref().is_some_and(|held| held.caster != viewer)
    }

    /// Whether `viewer`'s full snapshot of `state` must carry no decision:
    /// the board shown is from before a play under way, and the decision is
    /// the caster's. Between games after a game that ended mid-play the
    /// others decide for themselves again.
    pub fn withholds_decision(&self, state: &GameState, viewer: PlayerId) -> bool {
        self.held
            .as_ref()
            .is_some_and(|held| held.caster != viewer && held.ended.is_none() && held.holds(state))
    }
}
