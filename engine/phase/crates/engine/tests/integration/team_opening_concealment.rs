//! (mtg-hillengine) Simultaneous mulligans (CR 103.5): while a player still has
//! an opening decision, the viewer projection must not tell them what the
//! other player chose. A kept mulligan has already put cards on the bottom, so
//! the raw counts (hand 5, library 55) and the pending entry's mulligan count
//! would say "they went to five".

use engine::game::engine::{apply, start_game_with_starting_player};
use engine::game::scenario::{P0, P1};
use engine::game::visibility::filter_state_for_viewer;
use engine::game::zones::create_object;
use engine::types::actions::{GameAction, MulliganChoice};
use engine::types::game_state::{GameState, MulliganDecisionPhase, WaitingFor};
use engine::types::identifiers::CardId;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

fn opening(cards: usize) -> GameState {
    let mut state = GameState::new_two_player(7);
    for owner in [P0, P1] {
        for i in 0..cards {
            let card_id = CardId(state.next_object_id);
            create_object(
                &mut state,
                card_id,
                owner,
                format!("Card {i}"),
                Zone::Library,
            );
        }
    }
    start_game_with_starting_player(&mut state, P0);
    assert!(matches!(
        state.waiting_for,
        WaitingFor::MulliganDecision { .. }
    ));
    state
}

fn decide(state: &mut GameState, player: PlayerId, choice: MulliganChoice) {
    apply(state, player, GameAction::MulliganDecision { choice }).expect("mulligan decision");
}

fn counts(state: &GameState, player: PlayerId) -> (usize, usize) {
    let p = &state.players[player.0 as usize];
    (p.hand.len(), p.library.len())
}

fn mulligan_count(state: &GameState, player: PlayerId) -> Option<u8> {
    match &state.waiting_for {
        WaitingFor::MulliganDecision { pending, .. } => pending
            .iter()
            .find(|e| e.player == player)
            .map(|e| e.mulligan_count),
        _ => None,
    }
}

#[test]
fn a_player_still_deciding_sees_the_other_seats_opening_as_seven_cards() {
    let mut state = opening(60);

    // P1 mulligans twice: while still deciding, the count must not show.
    decide(&mut state, P1, MulliganChoice::Mulligan);
    decide(&mut state, P1, MulliganChoice::Mulligan);
    assert_eq!(mulligan_count(&state, P1), Some(2));
    let view = filter_state_for_viewer(&state, P0);
    assert_eq!(
        mulligan_count(&view, P1),
        Some(0),
        "P0 must not see P1's mulligans"
    );

    // P1 keeps and owes two bottoms.
    decide(&mut state, P1, MulliganChoice::Keep);
    let view = filter_state_for_viewer(&state, P0);
    let WaitingFor::MulliganDecision { pending, .. } = &view.waiting_for else {
        panic!("still in the opening");
    };
    let p1 = pending
        .iter()
        .find(|e| e.player == P1)
        .expect("P1 still bottoming");
    assert_eq!(
        p1.phase,
        MulliganDecisionPhase::Declare,
        "P0 must not see P1's bottom step"
    );

    // P1 puts two cards on the bottom: the real counts say five.
    let bottom: Vec<_> = state.players[1].hand.iter().copied().take(2).collect();
    apply(&mut state, P1, GameAction::SelectCards { cards: bottom }).expect("bottom two");
    assert_eq!(counts(&state, P1), (5, 55));

    // P0, still deciding, sees seven in hand and 53 in library, and every
    // card the projection shows in P1's hand says it is in a hand.
    let view = filter_state_for_viewer(&state, P0);
    assert_eq!(counts(&view, P1), (7, 53));
    for id in view.players[1].hand.iter() {
        assert_eq!(view.objects[id].zone, Zone::Hand);
    }
    // P1's own view is the truth.
    assert_eq!(counts(&filter_state_for_viewer(&state, P1), P1), (5, 55));

    // Once P0 keeps, P0 sees the real counts.
    decide(&mut state, P0, MulliganChoice::Keep);
    assert!(!matches!(
        state.waiting_for,
        WaitingFor::MulliganDecision { .. }
    ));
    assert_eq!(counts(&filter_state_for_viewer(&state, P0), P1), (5, 55));
}
