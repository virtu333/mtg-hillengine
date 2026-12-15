//! Sanctum Prelate: "As Sanctum Prelate enters, choose a number. Noncreature
//! spells with mana value equal to the chosen number can't be cast." The ban
//! dropped its mana value clause and stopped every noncreature spell; it now
//! reads the chosen number (CR 202.3, 107.3).

use engine::ai_support::legal_actions;
use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::ChosenAttribute;
use engine::types::actions::GameAction;
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

struct Board {
    runner: GameRunner,
    bolt: ObjectId,
    think_twice: ObjectId,
    bears: ObjectId,
}

/// A Prelate that named `number` (its ban covers every player, its controller
/// included); P0 holds Lightning Bolt (MV 1), Think Twice (MV 2) and Grizzly
/// Bears (MV 2) with lands for each.
fn board(number: Option<u32>) -> Board {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let prelate = number.map(|_| scenario.add_real_card(P0, "Sanctum Prelate", Zone::Battlefield, db));
    for land in ["Island", "Island", "Mountain", "Forest", "Forest"] {
        scenario.add_real_card(P0, land, Zone::Battlefield, db);
    }
    let bolt = scenario.add_real_card(P0, "Lightning Bolt", Zone::Hand, db);
    let think_twice = scenario.add_real_card(P0, "Think Twice", Zone::Hand, db);
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Hand, db);
    let mut runner = scenario.build();
    if let (Some(prelate), Some(number)) = (prelate, number) {
        runner
            .state_mut()
            .objects
            .get_mut(&prelate)
            .unwrap()
            .chosen_attributes
            .push(ChosenAttribute::Number(number));
    }
    Board {
        runner,
        bolt,
        think_twice,
        bears,
    }
}

fn castable(runner: &GameRunner, spell: ObjectId) -> bool {
    legal_actions(runner.state()).iter().any(
        |action| matches!(action, GameAction::CastSpell { object_id, .. } if *object_id == spell),
    )
}

#[test]
fn prelate_on_two_stops_two_mana_noncreature_spells_only() {
    let board = board(Some(2));
    assert!(!castable(&board.runner, board.think_twice));
    assert!(castable(&board.runner, board.bolt), "mana value 1 is allowed");
    assert!(castable(&board.runner, board.bears), "creature spells are allowed");
}

#[test]
fn prelate_on_one_stops_lightning_bolt() {
    let board = board(Some(1));
    assert!(!castable(&board.runner, board.bolt));
    assert!(castable(&board.runner, board.think_twice));
}

#[test]
fn without_prelate_all_three_are_castable() {
    let board = board(None);
    assert!(castable(&board.runner, board.bolt));
    assert!(castable(&board.runner, board.think_twice));
    assert!(castable(&board.runner, board.bears));
}

