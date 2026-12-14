//! Hidden pass timing for team games (mtg-hillengine fork).
//!
//! How fast a player answers an opposing spell or ability tells the opponent
//! something: an instant pass says "nothing to do", whether it came from a
//! pre-committed pass or a quick look at the hand. Under fixed stops every
//! opposing object gives the other player a window, so the server holds that
//! player's first answer in the window until a fixed time after the window
//! opened. A pass, a response and an automatic pass all land no sooner than
//! that, so none of them can be told apart by speed. Answers given after the
//! floor go through at once.
//!
//! The hold is on the server because a client-side wait can be modified and
//! cannot hold manual passes. Presentation policy only: it never changes what
//! the engine accepts.

use std::time::{Duration, Instant};

use engine::types::game_state::{GameState, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::player::PlayerId;

/// The window a player is in when an opposing object is on top of the stack
/// and they hold priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Window {
    top: ObjectId,
    player: PlayerId,
}

fn opposing_window(state: &GameState) -> Option<Window> {
    let WaitingFor::Priority { player } = &state.waiting_for else {
        return None;
    };
    let top = state.stack.last()?;
    (top.controller != *player).then_some(Window {
        top: top.id,
        player: *player,
    })
}

/// When the current opposing window opened. Runtime bookkeeping, never
/// persisted: after a restart the first window is simply not held.
#[derive(Debug, Default, Clone)]
pub struct PassWindow {
    opened: Option<(Window, Instant)>,
}

impl PassWindow {
    /// Records the window the state is in now. Call after every applied
    /// transition; a window that stays the same keeps its opening time.
    pub fn observe(&mut self, state: &GameState, now: Instant) {
        match opposing_window(state) {
            Some(window) if self.opened.map(|(w, _)| w) == Some(window) => {}
            Some(window) => self.opened = Some((window, now)),
            None => self.opened = None,
        }
    }

    /// How long a submission from `seat` arriving at `now` waits before it is
    /// applied. Zero unless the game uses fixed stops, `seat` is the player in
    /// an observed opposing window, and the floor has not passed yet.
    pub fn hold_for(
        &self,
        state: &GameState,
        seat: PlayerId,
        now: Instant,
        floor: Duration,
    ) -> Duration {
        if !state.format_config.fixed_stops || floor.is_zero() {
            return Duration::ZERO;
        }
        match (self.opened, opposing_window(state)) {
            (Some((window, opened)), Some(current))
                if window == current && current.player == seat =>
            {
                floor.saturating_sub(now.saturating_duration_since(opened))
            }
            _ => Duration::ZERO,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::types::game_state::{CastingVariant, StackEntry, StackEntryKind};
    use engine::types::identifiers::CardId;

    const FLOOR: Duration = Duration::from_millis(1000);

    fn spell(id: u64, controller: u8) -> StackEntry {
        StackEntry {
            id: ObjectId(id),
            source_id: ObjectId(id),
            controller: PlayerId(controller),
            kind: StackEntryKind::Spell {
                card_id: CardId(id),
                ability: None,
                casting_variant: CastingVariant::Normal,
                actual_mana_spent: 0,
            },
        }
    }

    /// Player 1 holds priority over player 0's spell, under fixed stops.
    fn window_state(top: u64) -> GameState {
        let mut state = GameState::new_two_player(7);
        state.format_config.fixed_stops = true;
        state.stack.push_back(spell(top, 0));
        state.waiting_for = WaitingFor::Priority {
            player: PlayerId(1),
        };
        state
    }

    #[test]
    fn holds_the_first_answer_until_the_floor() {
        let state = window_state(50);
        let mut window = PassWindow::default();
        let opened = Instant::now();
        window.observe(&state, opened);
        let at = opened + Duration::from_millis(300);
        assert_eq!(
            window.hold_for(&state, PlayerId(1), at, FLOOR),
            Duration::from_millis(700)
        );
        let late = opened + Duration::from_millis(4000);
        assert_eq!(
            window.hold_for(&state, PlayerId(1), late, FLOOR),
            Duration::ZERO
        );
    }

    #[test]
    fn every_object_opens_its_own_window() {
        // A creature spell and then its enters trigger: two windows in one
        // step, each held from its own opening (the client wait paid once a step).
        let mut state = window_state(50);
        let mut window = PassWindow::default();
        let t0 = Instant::now();
        window.observe(&state, t0);
        state.stack.clear();
        state.stack.push_back(spell(51, 0));
        let t1 = t0 + Duration::from_millis(5000);
        window.observe(&state, t1);
        assert_eq!(window.hold_for(&state, PlayerId(1), t1, FLOOR), FLOOR);
    }

    #[test]
    fn no_hold_for_own_objects_other_seats_or_without_fixed_stops() {
        let state = window_state(50);
        let mut window = PassWindow::default();
        let now = Instant::now();
        window.observe(&state, now);
        // The spell's controller is not in a window.
        assert_eq!(
            window.hold_for(&state, PlayerId(0), now, FLOOR),
            Duration::ZERO
        );

        let mut own = window_state(50);
        own.waiting_for = WaitingFor::Priority {
            player: PlayerId(0),
        };
        let mut own_window = PassWindow::default();
        own_window.observe(&own, now);
        assert_eq!(
            own_window.hold_for(&own, PlayerId(0), now, FLOOR),
            Duration::ZERO
        );

        let mut open = window_state(50);
        open.format_config.fixed_stops = false;
        let mut open_window = PassWindow::default();
        open_window.observe(&open, now);
        assert_eq!(
            open_window.hold_for(&open, PlayerId(1), now, FLOOR),
            Duration::ZERO
        );
    }

    #[test]
    fn a_window_never_observed_is_not_held() {
        // An AI's spell opens a window no human submission observed: nothing
        // to time it from, so the answer goes through.
        let state = window_state(50);
        let window = PassWindow::default();
        assert_eq!(
            window.hold_for(&state, PlayerId(1), Instant::now(), FLOOR),
            Duration::ZERO
        );
    }
}
