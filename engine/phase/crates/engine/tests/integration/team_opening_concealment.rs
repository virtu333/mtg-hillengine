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
    let step = |state: &mut GameState, action: GameAction| {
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

/// Seat 1 still deciding: nothing it is sent changes when seat 0 keeps seven
/// (state, derived views, who may act and its order), and the order of who
/// may act does not change when seat 0 mulligans either.
#[test]
fn a_keep_by_the_other_seat_changes_nothing_a_deciding_seat_is_sent() {
    let mut state = opening(60);
    let sent = |state: &GameState| {
        let view = filter_state_for_viewer(state, P1);
        let derived = derive_filtered_views(state, &view, Some(P1));
        let interaction = derive_viewer_interaction(state, &view, P1);
        (
            serde_json::to_value(&view).unwrap(),
            serde_json::to_value(&derived).unwrap(),
            serde_json::to_value(&interaction).unwrap(),
        )
    };
    let submitters = |state: &GameState| {
        let view = filter_state_for_viewer(state, P1);
        derive_viewer_interaction(state, &view, P1).authorized_submitters
    };
    assert_eq!(submitters(&state), vec![0, 1]);

    let mut kept = state.clone();
    let before = sent(&kept);
    decide(&mut kept, P0, MulliganChoice::Keep);
    assert!(matches!(
        &kept.waiting_for,
        WaitingFor::MulliganDecision { pending, .. } if pending.len() == 1
    ));
    let after = sent(&kept);
    let mut changed = Vec::new();
    diff("state", &before.0, &after.0, &mut changed);
    diff("derived", &before.1, &after.1, &mut changed);
    // The revision counts every action; it says something happened, not what
    // (a known residual, like the server's state_revision).
    changed.retain(|path| !path.starts_with("derived.state_revision:"));
    diff("interaction", &before.2, &after.2, &mut changed);
    assert!(
        changed.is_empty(),
        "P0's keep shows in what P1 is sent: {changed:?}"
    );

    decide(&mut state, P0, MulliganChoice::Mulligan);
    assert_eq!(submitters(&state), vec![0, 1]);
}

/// A spectator is shown every opening as undecided until all seats are done.
#[test]
fn a_spectator_sees_no_opening_until_everyone_has_kept() {
    let spectator = PlayerId(9);
    let mut state = opening(60);
    let before = state.clone();
    let result = apply(
        &mut state,
        P1,
        GameAction::MulliganDecision {
            choice: MulliganChoice::Mulligan,
        },
    )
    .expect("P1 mulligans");
    assert!(filter_events_for_viewer(&result.events, &state, spectator).is_empty());
    let log = resolve_log_entries(&result.events, &before, &state);
    assert!(!log.is_empty(), "the raw log has the redraw");
    assert!(filter_log_entries_for_viewer(&log, &state, spectator).is_empty());

    decide(&mut state, P1, MulliganChoice::Keep);
    let bottom: Vec<_> = state.players[1].hand.iter().copied().take(1).collect();
    apply(&mut state, P1, GameAction::SelectCards { cards: bottom }).expect("bottom one");
    let view = filter_state_for_viewer(&state, spectator);
    assert_eq!(counts(&view, P1), (7, 53));
    assert_eq!(mulligan_count(&view, P1), Some(0));
    assert!(view.zone_changes_this_turn.iter().all(|r| r.owner != P1));
    let derived = derive_filtered_views(&state, &view, None);
    assert_eq!(derived.unique_authorized_submitter, None);
    let interaction = derive_viewer_interaction(&state, &view, spectator);
    assert_eq!(interaction.authorized_submitters, vec![0, 1]);

    // Once everyone has kept, the spectator sees the truth.
    decide(&mut state, P0, MulliganChoice::Keep);
    assert_eq!(
        counts(&filter_state_for_viewer(&state, spectator), P1),
        (6, 54)
    );
}

/// Paths where two JSON values differ.
fn diff(path: &str, a: &serde_json::Value, b: &serde_json::Value, out: &mut Vec<String>) {
    use serde_json::Value;
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for key in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                let null = Value::Null;
                diff(
                    &format!("{path}.{key}"),
                    x.get(key).unwrap_or(&null),
                    y.get(key).unwrap_or(&null),
                    out,
                );
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                diff(&format!("{path}[{i}]"), p, q, out);
            }
        }
        _ if a != b => out.push(format!("{path}: {a} -> {b}")),
        _ => {}
    }
}

/// Previewing an answer tells the asker what it would lead to. While P0 is
/// still deciding, previewing Keep must read the same whether or not P1 has
/// already finished (ending the opening would say P1 is done).
#[test]
fn previewing_a_keep_does_not_say_whether_the_other_seat_is_done() {
    use engine::game::interaction::{
        bind_interaction_authority, interaction_action_id, preview_interaction,
    };
    use engine::types::interaction::{
        InteractionOpportunityResponse, InteractionPresentationSurface, InteractionPreviewRequest,
        InteractionResponse, InteractionSessionId, PreviewRequestId,
    };
    let preview_keep = |state: &GameState| {
        let mut state = state.clone();
        bind_interaction_authority(&mut state, InteractionSessionId("i-opening".into()))
            .expect("bind");
        let view = filter_state_for_viewer(&state, P0);
        let interaction = derive_viewer_interaction(&state, &view, P0);
        let wanted = interaction_action_id(&GameAction::MulliganDecision {
            choice: MulliganChoice::Keep,
        });
        let (interaction_id, choice_id) = interaction
            .opportunities
            .iter()
            .find_map(|opportunity| {
                let choices = match &opportunity.response {
                    InteractionOpportunityResponse::ExactChoices { choices } => choices,
                    InteractionOpportunityResponse::Schema { candidates, .. } => candidates,
                };
                choices
                    .iter()
                    .find(|choice| {
                        choice.surfaces.iter().any(|surface| {
                            matches!(
                                surface,
                                InteractionPresentationSurface::Action { action_id: Some(id), .. }
                                    if *id == wanted
                            )
                        })
                    })
                    .map(|choice| (opportunity.interaction_id.clone(), choice.id.clone()))
            })
            .expect("P0 is offered Keep");
        let preview = preview_interaction(
            &state,
            P0,
            &InteractionPreviewRequest {
                request_id: PreviewRequestId("keep".to_string()),
                interaction_id,
                response: InteractionResponse::Choose { choice_id },
            },
        );
        serde_json::to_value((preview.status, preview.outcome, preview.summaries)).unwrap()
    };
    let state = opening(60);
    let both_deciding = preview_keep(&state);
    let mut p1_done = state.clone();
    decide(&mut p1_done, P1, MulliganChoice::Keep);
    assert_eq!(both_deciding, preview_keep(&p1_done));
}

/// A game run in the player's own page (debug identity access for the local
/// seat) runs the AI seats in that page too, and they act on what the local
/// seat is shown: an AI seat that kept must not be shown as still deciding,
/// or it is asked again and the game stalls.
#[test]
fn a_local_seat_with_debug_access_sees_the_real_opening() {
    let mut state = opening(60);
    state.debug_mode = true;
    state.debug_permitted.insert(P0);

    decide(&mut state, P1, MulliganChoice::Keep);
    let view = filter_state_for_viewer(&state, P0);
    let WaitingFor::MulliganDecision { pending, .. } = &view.waiting_for else {
        panic!("P0 is still deciding");
    };
    assert_eq!(
        pending.iter().map(|e| e.player).collect::<Vec<_>>(),
        vec![P0],
        "P1's keep is shown"
    );
    let interaction = derive_viewer_interaction(&state, &view, P0);
    assert_eq!(interaction.authorized_submitters, vec![0]);

    // A seat without that access is still shielded.
    let mut other = opening(60);
    other.debug_mode = true;
    other.debug_permitted.insert(P0);
    decide(&mut other, P0, MulliganChoice::Keep);
    let view = filter_state_for_viewer(&other, P1);
    let WaitingFor::MulliganDecision { pending, .. } = &view.waiting_for else {
        panic!("P1 is still deciding");
    };
    assert!(
        pending.iter().any(|e| e.player == P0),
        "P0's keep is hidden from P1"
    );
}
