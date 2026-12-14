//! A card that returns from an "until this leaves the battlefield" exile is
//! checked by state-based actions before any player receives priority
//! (CR 610.3 + CR 704.3). This file covers the legend rule (CR 704.5j): a
//! legendary permanent returns while its controller has another permanent
//! with the same name; that player keeps one and the other is put into its
//! owner's graveyard.
//!
//! Real cards from the card export: Borrowed Time ("When this enchantment
//! enters, exile target nonland permanent an opponent controls until this
//! enchantment leaves the battlefield."), Isamaru, Hound of Konda (legendary
//! 2/2) and Disenchant.

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::game_state::WaitingFor;
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const ISAMARU: &str = "Isamaru, Hound of Konda";

fn add(scenario: &mut GameScenario, player: PlayerId, name: &str, zone: Zone) -> ObjectId {
    scenario.add_real_card(player, name, zone, shared_card_db().expect("card data"))
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    runner.state().objects[&id].zone
}

/// Setup only: make it `active`'s precombat main phase with `active` holding
/// priority. No untap or cleanup step runs; nothing in this file depends on
/// one.
fn give_turn_to(runner: &mut GameRunner, active: PlayerId) {
    let state = runner.state_mut();
    state.active_player = active;
    state.phase = Phase::PreCombatMain;
    state.turn_number += 1;
    state.priority_player = active;
    state.priority_passes.clear();
    state.waiting_for = WaitingFor::Priority { player: active };
    state.layers_dirty.mark_full();
    engine::game::layers::evaluate_layers(state);
}

struct Returned {
    runner: GameRunner,
    exiled_copy: ObjectId,
    second_copy: ObjectId,
}

/// P0's Borrowed Time exiles P1's Isamaru. P1 then casts a second Isamaru and
/// destroys Borrowed Time with Disenchant. Returns the game as it stands when
/// Disenchant has resolved and the engine next waits for a player.
fn isamaru_returns_beside_a_second_copy() -> Returned {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    for _ in 0..3 {
        add(&mut scenario, P0, "Plains", Zone::Battlefield);
        add(&mut scenario, P1, "Plains", Zone::Battlefield);
    }
    let borrowed_time = add(&mut scenario, P0, "Borrowed Time", Zone::Hand);
    let exiled_copy = add(&mut scenario, P1, ISAMARU, Zone::Battlefield);
    let second_copy = add(&mut scenario, P1, ISAMARU, Zone::Hand);
    let disenchant = add(&mut scenario, P1, "Disenchant", Zone::Hand);
    let mut runner = scenario.build();
    engine::game::layers::evaluate_layers(runner.state_mut());

    runner
        .cast(borrowed_time)
        .target_object(exiled_copy)
        .resolve();
    runner.advance_until_stack_empty();
    assert_eq!(zone(&runner, borrowed_time), Zone::Battlefield);
    assert_eq!(zone(&runner, exiled_copy), Zone::Exile);

    give_turn_to(&mut runner, P1);
    runner.cast(second_copy).resolve();
    assert_eq!(zone(&runner, second_copy), Zone::Battlefield);

    runner
        .cast(disenchant)
        .target_object(borrowed_time)
        .commit();
    // Both players pass; Disenchant resolves and Borrowed Time leaves.
    for _ in 0..4 {
        if runner.state().stack.is_empty()
            || !matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
        {
            break;
        }
        runner.act(GameAction::PassPriority).expect("pass priority");
    }
    assert_eq!(zone(&runner, borrowed_time), Zone::Graveyard);
    Returned {
        runner,
        exiled_copy,
        second_copy,
    }
}

/// CR 704.5j: the returned Isamaru and the second one are both on the
/// battlefield under P1's control, so before anyone receives priority P1 is
/// asked which to keep. P1 keeps the second copy; the returned one is put
/// into its owner's graveyard.
#[test]
fn returned_legend_meets_the_legend_rule_before_priority() {
    let Returned {
        mut runner,
        exiled_copy,
        second_copy,
    } = isamaru_returns_beside_a_second_copy();

    match &runner.state().waiting_for {
        WaitingFor::ChooseLegend {
            player, candidates, ..
        } => {
            assert_eq!(*player, P1);
            assert!(candidates.contains(&exiled_copy) && candidates.contains(&second_copy));
            assert_eq!(candidates.len(), 2);
        }
        other => panic!("the legend rule must apply before priority, got {other:?}"),
    }
    assert_eq!(zone(&runner, exiled_copy), Zone::Battlefield);

    runner
        .act(GameAction::ChooseLegend { keep: second_copy })
        .expect("keep the second copy");

    assert_eq!(zone(&runner, second_copy), Zone::Battlefield);
    assert_eq!(zone(&runner, exiled_copy), Zone::Graveyard);
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { .. }
    ));
}

/// The choice is the controller's: keeping the returned copy puts the second
/// one into the graveyard instead.
#[test]
fn controller_may_keep_the_returned_legend() {
    let Returned {
        mut runner,
        exiled_copy,
        second_copy,
    } = isamaru_returns_beside_a_second_copy();

    runner
        .act(GameAction::ChooseLegend { keep: exiled_copy })
        .expect("keep the returned copy");

    assert_eq!(zone(&runner, exiled_copy), Zone::Battlefield);
    assert_eq!(zone(&runner, second_copy), Zone::Graveyard);
}
