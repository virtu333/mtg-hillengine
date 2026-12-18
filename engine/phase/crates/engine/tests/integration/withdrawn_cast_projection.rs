//! A cast a player backs out of leaves nothing for the other players to read
//! (whole-table review 2026-12-18, HL-01).
//!
//! CR 733.1: the entire action is reversed. The engine keeps two pieces of
//! bookkeeping across the cancel: the cancel ledger (`cancelled_casts`, an AI
//! loop guard naming the object whose cast was started and withdrawn) and the
//! spell-announcement allocator, which is never rewound, so every announced
//! spell's number counts the undone announcements before it. Both are rules
//! execution state. A viewer copy that carried them told the opponent that a
//! spell was picked up and put back, and, for a card everyone can see (a
//! flashback card, a permanent's ability), which one.

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::game::visibility::{filter_state_for_unseated_viewer, filter_state_for_viewer};
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, GameState, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::zones::Zone;
use engine::types::TargetRef;

use crate::support::shared_card_db;

struct Board {
    runner: GameRunner,
    sheriff: ObjectId,
    elves: ObjectId,
}

/// P0 holds Shoot the Sheriff with two legal targets, so the cast stops at
/// the target prompt.
fn board() -> Board {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    for _ in 0..2 {
        scenario.add_real_card(P0, "Swamp", Zone::Battlefield, db);
    }
    let sheriff = scenario.add_real_card(P0, "Shoot the Sheriff", Zone::Hand, db);
    scenario.add_real_card(P0, "Llanowar Elves", Zone::Battlefield, db);
    let elves = scenario.add_real_card(P1, "Llanowar Elves", Zone::Battlefield, db);
    let mut runner = scenario.build();
    engine::game::layers::evaluate_layers(runner.state_mut());
    Board {
        runner,
        sheriff,
        elves,
    }
}

fn start_cast(runner: &mut GameRunner, spell: ObjectId) {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("the cast starts");
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::TargetSelection { .. }
        ),
        "reach-guard: the cast waits for its target: {:?}",
        runner.state().waiting_for
    );
}

fn announcements_carried(state: &GameState) -> usize {
    state
        .objects
        .values()
        .filter(|object| object.spell_announcement.is_some())
        .count()
}

#[test]
fn a_cancelled_cast_is_not_in_any_other_viewers_copy() {
    let mut board = board();
    start_cast(&mut board.runner, board.sheriff);
    board
        .runner
        .act(GameAction::CancelCast)
        .expect("backing out of the cast is legal");

    // Reach-guard: the engine did keep its bookkeeping.
    let state = board.runner.state();
    assert_eq!(state.cancelled_casts, vec![board.sheriff]);
    assert_eq!(state.next_spell_announcement, 1);
    assert_eq!(state.objects[&board.sheriff].zone, Zone::Hand);

    for (who, seen) in [
        ("the opponent", filter_state_for_viewer(state, P1)),
        ("the caster", filter_state_for_viewer(state, P0)),
        ("a spectator", filter_state_for_unseated_viewer(state)),
    ] {
        assert!(seen.cancelled_casts.is_empty(), "{who}: cancel ledger");
        assert_eq!(seen.next_spell_announcement, 0, "{who}: allocator");
        let wire = serde_json::to_value(&seen).expect("a viewer copy serializes");
        assert_eq!(wire["cancelled_casts"], serde_json::json!([]), "{who}");
        assert_eq!(wire["next_spell_announcement"], 0, "{who}");
    }
}

#[test]
fn a_spell_cast_after_a_cancel_does_not_count_the_cancel_for_viewers() {
    let mut board = board();
    start_cast(&mut board.runner, board.sheriff);
    board
        .runner
        .act(GameAction::CancelCast)
        .expect("backing out of the cast is legal");
    start_cast(&mut board.runner, board.sheriff);
    board
        .runner
        .act(GameAction::ChooseTarget {
            target: Some(TargetRef::Object(board.elves)),
        })
        .expect("the Elves are a legal target");

    let state = board.runner.state();
    assert_eq!(state.objects[&board.sheriff].zone, Zone::Stack);
    // Reach-guard: the spell on the stack is the second announcement.
    assert_eq!(state.next_spell_announcement, 2);
    assert_eq!(announcements_carried(state), 1);

    for (who, seen) in [
        ("the opponent", filter_state_for_viewer(state, P1)),
        ("the caster", filter_state_for_viewer(state, P0)),
        ("a spectator", filter_state_for_unseated_viewer(state)),
    ] {
        assert_eq!(seen.objects[&board.sheriff].zone, Zone::Stack, "{who}");
        assert_eq!(announcements_carried(&seen), 0, "{who}: spell numbers");
        assert_eq!(seen.next_spell_announcement, 0, "{who}: allocator");
    }
}
