//! Older answers in simultaneous decisions (mtg-hillengine fork).
//!
//! Mulligans, opening-hand bottoms and sideboarding are decided by both
//! players at once. The other player's answer advances the game's revision
//! without touching this player's decision, so the stale-action guard would
//! refuse an answer made against exactly what is still in front of them.
//!
//! An answer made against an older revision is let through only when the
//! answering player's own decision at that revision is the one they face now.
//! A delayed second "Mulligan" meant for the previous hand is still refused,
//! because the new hand and the higher mulligan count make a different
//! decision. Anything not recorded here (a restart, a revision this history
//! never saw) falls back to the strict guard.

use std::collections::hash_map::DefaultHasher;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

use engine::types::game_state::{
    GameState, MulliganBottomEntry, MulliganDecisionEntry, MulliganDecisionPhase,
    MulliganDeclaration, MulliganDeclarationKind, PendingMulliganAction, SideboardPendingEntry,
    WaitingFor,
};
use engine::types::player::PlayerId;

/// How many recent revisions are remembered. A window rarely sees more than
/// a handful of answers; older answers than this fall back to the strict guard.
const KEPT: usize = 32;

/// What `player` is deciding in a simultaneous window, as a hash: the window
/// and game, their pending entry (mulligan count and phase, bottom count,
/// sideboard bounds), their own declared mulligan, their hand, and for
/// sideboarding whether they are ready, their submitted lists and, for the
/// chooser, the play/draw choice. Another player's answer never changes it.
/// `None` outside these windows.
pub fn decision_fingerprint(state: &GameState, player: PlayerId) -> Option<u64> {
    let mut h = DefaultHasher::new();
    state.game_number.hash(&mut h);
    match &state.waiting_for {
        WaitingFor::MulliganDecision {
            pending, declared, ..
        } => {
            0u8.hash(&mut h);
            // Destructured so a field added later fails to compile here
            // rather than being left out of the decision.
            if let Some(MulliganDecisionEntry {
                player: _,
                mulligan_count,
                free_reveals_taken,
                phase,
            }) = pending.iter().find(|e| e.player == player)
            {
                1u8.hash(&mut h);
                mulligan_count.hash(&mut h);
                free_reveals_taken.hash(&mut h);
                match *phase {
                    MulliganDecisionPhase::Declare => 0u8.hash(&mut h),
                    MulliganDecisionPhase::BottomCards { count, then } => {
                        1u8.hash(&mut h);
                        count.hash(&mut h);
                        match then {
                            PendingMulliganAction::Keep => 0u8.hash(&mut h),
                            PendingMulliganAction::UseSerumPowder { object_id } => {
                                1u8.hash(&mut h);
                                object_id.hash(&mut h);
                            }
                        }
                    }
                }
            }
            // Only this player's own declaration: in shared-library formats
            // the declared mulligans are carried out together, and that shows
            // up as a new hand below.
            if let Some(MulliganDeclaration {
                player: _,
                mulligan_count,
                free_reveals_taken,
                kind,
            }) = declared.iter().find(|d| d.player == player)
            {
                2u8.hash(&mut h);
                mulligan_count.hash(&mut h);
                free_reveals_taken.hash(&mut h);
                match kind {
                    MulliganDeclarationKind::Regular => 0u8.hash(&mut h),
                    MulliganDeclarationKind::FreeReveal => 1u8.hash(&mut h),
                }
            }
            hash_hand(state, player, &mut h);
        }
        WaitingFor::OpeningHandBottomCards { pending, .. } => {
            1u8.hash(&mut h);
            pending
                .iter()
                .find(|e| e.player == player)
                .map(|MulliganBottomEntry { player: _, count }| count)
                .hash(&mut h);
            hash_hand(state, player, &mut h);
        }
        WaitingFor::BetweenGamesSideboard {
            pending,
            game_number,
            play_draw_chooser,
            ..
        } => {
            2u8.hash(&mut h);
            game_number.hash(&mut h);
            pending
                .iter()
                .find(|e| e.player == player)
                .map(
                    |SideboardPendingEntry {
                         player: _,
                         min_main_deck_size,
                         max_sideboard_size,
                     }| (min_main_deck_size, max_sideboard_size),
                )
                .hash(&mut h);
            state.sideboard_submitted.contains(&player).hash(&mut h);
            if let Some(pool) = state.deck_pools.iter().find(|pool| pool.player == player) {
                for list in [&pool.current_main, &pool.current_sideboard] {
                    list.len().hash(&mut h);
                    for entry in list.iter() {
                        entry.card.name.hash(&mut h);
                        entry.count.hash(&mut h);
                    }
                }
            }
            if *play_draw_chooser == Some(player) {
                state.next_game_play_first.hash(&mut h);
            }
        }
        _ => return None,
    }
    Some(h.finish())
}

fn hash_hand(state: &GameState, player: PlayerId, h: &mut DefaultHasher) {
    match state.players.iter().find(|p| p.id == player) {
        Some(p) => {
            p.hand.len().hash(h);
            for id in p.hand.iter() {
                id.hash(h);
            }
        }
        None => usize::MAX.hash(h),
    }
}

/// Each player's decision at recent revisions while the game is in a
/// simultaneous window. Runtime bookkeeping, never persisted.
#[derive(Debug, Default, Clone)]
pub struct DecisionHistory {
    seen: VecDeque<(u64, Vec<(PlayerId, u64)>)>,
}

impl DecisionHistory {
    /// Records each player's decision at `revision`. Call with the state as it
    /// stands at that revision: before checking a submission, and after each
    /// applied transition. Outside simultaneous windows the history empties.
    pub fn observe(&mut self, state: &GameState, revision: u64) {
        let marks: Vec<(PlayerId, u64)> = state
            .players
            .iter()
            .filter_map(|p| decision_fingerprint(state, p.id).map(|f| (p.id, f)))
            .collect();
        if marks.is_empty() {
            self.seen.clear();
            return;
        }
        if self.seen.iter().any(|(r, _)| *r == revision) {
            return;
        }
        self.seen.push_back((revision, marks));
        while self.seen.len() > KEPT {
            self.seen.pop_front();
        }
    }

    /// Whether an answer from `player` made against revision `expected` may
    /// apply to `state` at revision `current`: only when every revision from
    /// `expected` through `current` is recorded and shows them the decision
    /// they face now. Comparing only the two ends would let a delayed answer
    /// through after the player changed their mind and changed it back
    /// (Ready, Withdraw, then an old Ready; Play, Draw, Play, then an old Draw).
    pub fn unchanged_since(
        &self,
        state: &GameState,
        player: PlayerId,
        expected: u64,
        current: u64,
    ) -> bool {
        let Some(now) = decision_fingerprint(state, player) else {
            return false;
        };
        if expected > current {
            return false;
        }
        let mut recorded: u64 = 0;
        for (revision, marks) in &self.seen {
            if *revision < expected || *revision > current {
                continue;
            }
            match marks.iter().find(|(p, _)| *p == player) {
                Some((_, then)) if *then == now => recorded += 1,
                _ => return false,
            }
        }
        // Revisions are recorded once each, so a full count means none in
        // the span is missing.
        recorded == current - expected + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::types::game_state::{MulliganDecisionEntry, MulliganDeclaration};
    use engine::types::identifiers::ObjectId;

    fn mulligans(state: &mut GameState, entries: &[(PlayerId, u8)]) {
        state.waiting_for = WaitingFor::MulliganDecision {
            pending: entries
                .iter()
                .map(|&(player, mulligan_count)| MulliganDecisionEntry {
                    free_reveals_taken: 0,
                    player,
                    mulligan_count,
                    phase: MulliganDecisionPhase::Declare,
                })
                .collect(),
            free_first_mulligan: false,
            declared: Vec::new(),
        };
    }

    fn deal(state: &mut GameState, player: PlayerId, first: u64) {
        let hand = (first..first + 7).map(ObjectId).collect();
        state.players[player.0 as usize].hand = hand;
    }

    #[test]
    fn the_other_players_keep_does_not_make_an_answer_stale() {
        let (p0, p1) = (PlayerId(0), PlayerId(1));
        let mut state = GameState::new_two_player(7);
        deal(&mut state, p0, 100);
        deal(&mut state, p1, 200);
        mulligans(&mut state, &[(p0, 0), (p1, 0)]);
        let mut history = DecisionHistory::default();
        history.observe(&state, 5);

        // Player 0 keeps: revision 6, player 1's decision is untouched.
        mulligans(&mut state, &[(p1, 0)]);
        history.observe(&state, 6);
        assert!(history.unchanged_since(&state, p1, 5, 6));
    }

    #[test]
    fn a_delayed_mulligan_for_the_previous_hand_is_stale() {
        let p0 = PlayerId(0);
        let mut state = GameState::new_two_player(7);
        deal(&mut state, p0, 100);
        mulligans(&mut state, &[(p0, 0)]);
        let mut history = DecisionHistory::default();
        history.observe(&state, 5);

        // Player 0 mulligans: a fresh seven and one more mulligan taken.
        deal(&mut state, p0, 300);
        mulligans(&mut state, &[(p0, 1)]);
        history.observe(&state, 6);
        assert!(!history.unchanged_since(&state, p0, 5, 6));
        assert!(history.unchanged_since(&state, p0, 6, 6));
    }

    #[test]
    fn unrecorded_revisions_and_other_prompts_stay_strict() {
        let p0 = PlayerId(0);
        let mut state = GameState::new_two_player(7);
        deal(&mut state, p0, 100);
        mulligans(&mut state, &[(p0, 0)]);
        let mut history = DecisionHistory::default();
        history.observe(&state, 5);
        assert!(!history.unchanged_since(&state, p0, 4, 5));
        assert!(!history.unchanged_since(&state, p0, 6, 5));

        state.waiting_for = WaitingFor::Priority { player: p0 };
        history.observe(&state, 6);
        assert!(!history.unchanged_since(&state, p0, 5, 6));
    }

    #[test]
    fn another_players_declared_mulligan_does_not_make_an_answer_stale() {
        let (p0, p1) = (PlayerId(0), PlayerId(1));
        let mut state = GameState::new_two_player(7);
        deal(&mut state, p0, 100);
        deal(&mut state, p1, 200);
        mulligans(&mut state, &[(p0, 0), (p1, 0)]);
        let mut history = DecisionHistory::default();
        history.observe(&state, 5);

        // Shared library: player 1 declares a mulligan that waits for player 0.
        let WaitingFor::MulliganDecision {
            pending, declared, ..
        } = &mut state.waiting_for
        else {
            unreachable!()
        };
        pending.retain(|e| e.player == p0);
        declared.push(MulliganDeclaration {
            player: p1,
            mulligan_count: 0,
            free_reveals_taken: 0,
            kind: MulliganDeclarationKind::Regular,
        });
        history.observe(&state, 6);
        assert!(history.unchanged_since(&state, p0, 5, 6));
    }

    #[test]
    fn a_changed_sideboard_submission_makes_an_older_answer_stale() {
        use engine::game::deck_loading::DeckEntry;
        use engine::types::game_state::PlayerDeckPool;
        use std::sync::Arc;

        let p0 = PlayerId(0);
        let mut state = GameState::new_two_player(7);
        state.waiting_for = WaitingFor::BetweenGamesSideboard {
            pending: vec![SideboardPendingEntry {
                player: p0,
                min_main_deck_size: 60,
                max_sideboard_size: Some(15),
            }],
            game_number: 2,
            score: Default::default(),
            play_draw_chooser: None,
        };
        let card = |name: &str| {
            let mut face = engine::types::card::CardFace::default();
            face.name = name.to_string();
            face
        };
        let pool = |main: &str| PlayerDeckPool {
            player: p0,
            current_main: Arc::new(vec![DeckEntry {
                card: card(main),
                count: 60,
            }]),
            ..Default::default()
        };
        state.deck_pools = vec![pool("Island")];
        let mut history = DecisionHistory::default();
        history.observe(&state, 5);

        state.deck_pools = vec![pool("Swamp")];
        history.observe(&state, 6);
        assert!(!history.unchanged_since(&state, p0, 5, 6));
        assert!(history.unchanged_since(&state, p0, 6, 6));
    }

    fn boarding(state: &mut GameState, chooser: Option<PlayerId>) {
        state.waiting_for = WaitingFor::BetweenGamesSideboard {
            pending: vec![
                SideboardPendingEntry {
                    player: PlayerId(0),
                    min_main_deck_size: 60,
                    max_sideboard_size: Some(15),
                },
                SideboardPendingEntry {
                    player: PlayerId(1),
                    min_main_deck_size: 60,
                    max_sideboard_size: Some(15),
                },
            ],
            game_number: 2,
            score: Default::default(),
            play_draw_chooser: chooser,
        };
    }

    #[test]
    fn a_delayed_ready_after_a_withdraw_is_stale() {
        let p0 = PlayerId(0);
        let mut state = GameState::new_two_player(7);
        boarding(&mut state, None);
        let mut history = DecisionHistory::default();
        history.observe(&state, 5);

        // Ready at 5 applies (6), Withdraw at 6 applies (7): the player faces
        // the same open board as at 5, but a Ready sent at 5 is out of date.
        state.sideboard_submitted.push(p0);
        history.observe(&state, 6);
        state.sideboard_submitted.clear();
        history.observe(&state, 7);
        assert!(!history.unchanged_since(&state, p0, 5, 7));
        assert!(history.unchanged_since(&state, p0, 7, 7));
    }

    #[test]
    fn a_delayed_draw_does_not_override_a_final_play() {
        let (p0, p1) = (PlayerId(0), PlayerId(1));
        let mut state = GameState::new_two_player(7);
        boarding(&mut state, Some(p0));
        state.next_game_play_first = Some(true);
        let mut history = DecisionHistory::default();
        history.observe(&state, 5);

        // Draw (6), then Play again (7): a Draw sent at 5 must not land now.
        state.next_game_play_first = Some(false);
        history.observe(&state, 6);
        state.next_game_play_first = Some(true);
        history.observe(&state, 7);
        assert!(!history.unchanged_since(&state, p0, 5, 7));

        // The other player's Ready in between never makes p0's answer stale.
        state.sideboard_submitted.push(p1);
        history.observe(&state, 8);
        assert!(history.unchanged_since(&state, p0, 7, 8));
    }

    #[test]
    fn a_revision_missing_from_the_span_keeps_the_guard_strict() {
        let p0 = PlayerId(0);
        let mut state = GameState::new_two_player(7);
        boarding(&mut state, None);
        let mut history = DecisionHistory::default();
        history.observe(&state, 5);
        history.observe(&state, 7);
        assert!(!history.unchanged_since(&state, p0, 5, 7));
        assert!(history.unchanged_since(&state, p0, 7, 7));
    }
}
