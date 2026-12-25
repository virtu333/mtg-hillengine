//! CR 103.5 + CR 402.3: the seats decide on their opening hands at the same time.
//! A seat putting cards on the bottom chooses among the cards of its own hidden
//! hand, so the choices name those cards, and no other seat may be sent them.

use std::collections::HashSet;

use engine::ai_support::{legal_actions_for_viewer, legal_actions_full};
use engine::game::engine::{apply, start_game_with_starting_player};
use engine::game::scenario::{P0, P1};
use engine::game::zones::create_object;
use engine::types::actions::{GameAction, MulliganChoice};
use engine::types::game_state::{GameState, MulliganDecisionPhase, WaitingFor};
use engine::types::identifiers::{CardId, ObjectId};
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

fn mulligan(choice: MulliganChoice) -> GameAction {
    GameAction::MulliganDecision { choice }
}

fn offered(state: &GameState, viewer: PlayerId) -> Vec<GameAction> {
    legal_actions_for_viewer(state, viewer).0
}

fn cards_named(actions: &[GameAction]) -> HashSet<ObjectId> {
    actions
        .iter()
        .filter_map(|action| match action {
            GameAction::SelectCards { cards } => Some(cards.iter().copied()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// Both seats took one mulligan; P0 then kept and owes a card to the bottom while
/// P1 is still deciding on its second hand.
fn p0_bottoms_while_p1_decides() -> GameState {
    let mut state = GameState::new_two_player(7);
    for seat in [P0, P1] {
        for i in 0..20 {
            create_object(
                &mut state,
                CardId(seat.0 as u64 * 100 + i),
                seat,
                format!("Card {i}"),
                Zone::Library,
            );
        }
    }
    start_game_with_starting_player(&mut state, P0);
    for (seat, choice) in [
        (P0, MulliganChoice::Mulligan),
        (P1, MulliganChoice::Mulligan),
        (P0, MulliganChoice::Keep),
    ] {
        apply(&mut state, seat, mulligan(choice)).expect("mulligan decision");
    }
    let WaitingFor::MulliganDecision { pending, .. } = &state.waiting_for else {
        panic!("expected MulliganDecision, got {:?}", state.waiting_for);
    };
    assert!(
        pending.iter().any(|entry| entry.player == P0
            && matches!(entry.phase, MulliganDecisionPhase::BottomCards { .. }))
            && pending
                .iter()
                .any(|entry| entry.player == P1 && entry.phase == MulliganDecisionPhase::Declare),
        "P0 owes a bottom while P1 is still declaring: {pending:?}"
    );
    state
}

#[test]
fn deciding_seat_is_not_sent_the_bottoming_seats_cards() {
    let state = p0_bottoms_while_p1_decides();
    let p0_hand: HashSet<ObjectId> = state.players[0].hand.iter().copied().collect();
    assert_eq!(
        cards_named(&legal_actions_full(&state).0),
        p0_hand,
        "reach guard: the seat-agnostic list names P0's hand"
    );

    let p1 = offered(&state, P1);
    assert!(
        cards_named(&p1).is_empty(),
        "P0's hand cards leaked: {p1:?}"
    );
    assert_eq!(
        p1,
        vec![
            mulligan(MulliganChoice::Keep),
            mulligan(MulliganChoice::Mulligan)
        ],
        "P1 is offered its own decision, once"
    );
}

#[test]
fn bottoming_seat_is_offered_only_actions_it_can_take() {
    let state = p0_bottoms_while_p1_decides();
    let p0 = offered(&state, P0);
    let p0_hand: HashSet<ObjectId> = state.players[0].hand.iter().copied().collect();
    assert_eq!(cards_named(&p0), p0_hand);
    for action in p0 {
        apply(&mut state.clone(), P0, action.clone())
            .unwrap_or_else(|error| panic!("{action:?} was offered but refused: {error:?}"));
    }
}

#[test]
fn seats_bottoming_together_each_see_their_own_cards() {
    let mut state = p0_bottoms_while_p1_decides();
    apply(&mut state, P1, mulligan(MulliganChoice::Keep)).expect("P1 keeps");
    for seat in [P0, P1] {
        let hand: HashSet<ObjectId> = state.players[seat.0 as usize]
            .hand
            .iter()
            .copied()
            .collect();
        assert_eq!(cards_named(&offered(&state, seat)), hand);
    }
}
