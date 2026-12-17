//! (mtg-hillengine) Simultaneous mulligans (CR 103.5): while a player still has
//! an opening decision, the viewer projection must not tell them what the
//! other player chose. A kept mulligan has already put cards on the bottom, so
//! the raw counts (hand 5, library 55) and the pending entry's mulligan count
//! would say "they went to five".

use engine::game::derived_views::derive_filtered_views;
use engine::game::engine::{apply, start_game_with_starting_player};
use engine::game::interaction::derive_viewer_interaction;
use engine::game::log::resolve_log_entries;
use engine::game::scenario::{P0, P1};
use engine::game::visibility::filter_state_for_viewer;
use engine::game::zones::create_object;
use engine::game::{filter_events_for_viewer, filter_log_entries_for_viewer};
use engine::types::actions::{GameAction, MulliganChoice};
use engine::types::game_state::{GameState, MulliganDecisionPhase, WaitingFor};
use engine::types::identifiers::CardId;
use engine::types::log::{GameLogEntry, LogSegment};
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
    // P1 is done, but P0 still sees them as undecided, with nothing prepaid.
    let WaitingFor::MulliganDecision {
        pending, declared, ..
    } = &view.waiting_for
    else {
        panic!("still in the opening");
    };
    let p1 = pending
        .iter()
        .find(|e| e.player == P1)
        .expect("P0 must not learn that P1 already finished");
    assert_eq!(
        (p1.mulligan_count, p1.phase.clone()),
        (0, MulliganDecisionPhase::Declare)
    );
    assert!(declared.iter().all(|d| d.player != P1));
    assert!(!view.prepaid_mulligan_bottoms.contains_key(&P1));
    // The zone-change history would count P1's redraws and bottoms.
    assert!(state.zone_changes_this_turn.iter().any(|r| r.owner == P1));
    assert!(view.zone_changes_this_turn.iter().all(|r| r.owner != P1));
    // Who may act still lists P1 for P0 (the raw state lists only P0).
    let derived = derive_filtered_views(&state, &view, Some(P0));
    assert_eq!(derived.unique_authorized_submitter, None);
    let interaction = derive_viewer_interaction(&state, &view, P0);
    assert!(interaction.authorized_submitters.contains(&P1.0));
    assert!(interaction.can_submit);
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

/// What reaches the other seat with each of P1's opening decisions: nothing
/// in the events, and no log line naming P1 (the raw log says "draws 7").
#[test]
fn the_other_seat_gets_no_event_or_log_line_from_an_opening_decision() {
    let mut state = opening(60);
    let names_p1 = |entry: &GameLogEntry| {
        entry
            .segments
            .iter()
            .any(|s| matches!(s, LogSegment::PlayerName { player_id, .. } if *player_id == P1))
    };
    let mut step = |state: &mut GameState, action: GameAction| {
        let before = state.clone();
        let result = apply(state, P1, action).expect("P1 decides");
        let log = resolve_log_entries(&result.events, &before, state);
        (result.events, log)
    };

    let (events, log) = step(
        &mut state,
        GameAction::MulliganDecision {
            choice: MulliganChoice::Mulligan,
        },
    );
    assert!(log.iter().any(|e| names_p1(e)), "raw log names the redraw");
    assert!(filter_events_for_viewer(&events, &state, P0).is_empty());
    assert!(!filter_log_entries_for_viewer(&log, &state, P0)
        .iter()
        .any(|e| names_p1(e)));
    // P1 still gets its own line.
    assert!(filter_log_entries_for_viewer(&log, &state, P1)
        .iter()
        .any(|e| names_p1(e)));

    let (events, log) = step(
        &mut state,
        GameAction::MulliganDecision {
            choice: MulliganChoice::Keep,
        },
    );
    assert!(filter_events_for_viewer(&events, &state, P0).is_empty());
    assert!(!filter_log_entries_for_viewer(&log, &state, P0)
        .iter()
        .any(|e| names_p1(e)));

    let bottom: Vec<_> = state.players[1].hand.iter().copied().take(1).collect();
    let (events, log) = step(&mut state, GameAction::SelectCards { cards: bottom });
    assert!(filter_events_for_viewer(&events, &state, P0).is_empty());
    assert!(!filter_log_entries_for_viewer(&log, &state, P0)
        .iter()
        .any(|e| names_p1(e)));
}

/// Top-level numbers of P0's projection (counters, ids, revisions) must not
/// move when P1 makes an opening decision: a counter that steps by 14 per
/// mulligan would count them.
#[test]
fn no_top_level_number_in_the_other_seats_view_moves_with_an_opening_decision() {
    let mut state = opening(60);
    let numbers = |state: &GameState| -> Vec<(String, serde_json::Value)> {
        let view = filter_state_for_viewer(state, P0);
        let serde_json::Value::Object(map) = serde_json::to_value(&view).unwrap() else {
            panic!("state serializes as an object");
        };
        map.into_iter().filter(|(_, v)| v.is_number()).collect()
    };
    let mut before = numbers(&state);
    let actions = [
        GameAction::MulliganDecision {
            choice: MulliganChoice::Mulligan,
        },
        GameAction::MulliganDecision {
            choice: MulliganChoice::Keep,
        },
    ];
    for action in actions {
        apply(&mut state, P1, action).expect("P1 decides");
        let after = numbers(&state);
        assert_eq!(before, after);
        before = after;
    }
    let bottom: Vec<_> = state.players[1].hand.iter().copied().take(1).collect();
    apply(&mut state, P1, GameAction::SelectCards { cards: bottom }).expect("bottom one");
    assert_eq!(before, numbers(&state));
}
