//! Surgical Extraction: "Choose target card in a graveyard other than a basic
//! land card. Search its owner's graveyard, hand, and library for any number
//! of cards with the same name as that card and exile them. Then that player
//! shuffles." The target excluded basic lands only after the parser read the
//! trailing "other than a basic land card" (CR 205.4c).

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

struct Board {
    runner: GameRunner,
    forest: ObjectId,
    snow_forest: ObjectId,
    bolt: ObjectId,
    field: ObjectId,
}

fn board() -> Board {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let surgical = scenario.add_real_card(P0, "Surgical Extraction", Zone::Hand, db);
    scenario.add_real_card(P0, "Swamp", Zone::Battlefield, db);
    let forest = scenario.add_real_card(P1, "Forest", Zone::Graveyard, db);
    let snow_forest = scenario.add_real_card(P1, "Snow-Covered Forest", Zone::Graveyard, db);
    let bolt = scenario.add_real_card(P1, "Lightning Bolt", Zone::Graveyard, db);
    let field = scenario.add_real_card(P1, "Urza's Saga", Zone::Graveyard, db);
    let mut runner = scenario.build();
    let card_id = runner.state().objects[&surgical].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: surgical,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Surgical Extraction is announced");
    Board {
        runner,
        forest,
        snow_forest,
        bolt,
        field,
    }
}

fn legal_target_objects(runner: &GameRunner) -> Vec<ObjectId> {
    let WaitingFor::TargetSelection { target_slots, .. } = runner.state().waiting_for.clone()
    else {
        panic!("expected target selection: {:?}", runner.state().waiting_for);
    };
    target_slots[0]
        .legal_targets
        .iter()
        .filter_map(|target| match target {
            TargetRef::Object(id) => Some(*id),
            TargetRef::Player(_) => None,
        })
        .collect()
}

#[test]
fn surgical_extraction_cannot_target_a_basic_land_card() {
    let board = board();
    let targets = legal_target_objects(&board.runner);
    assert!(!targets.contains(&board.forest), "{targets:?}");
    assert!(!targets.contains(&board.snow_forest), "snow basics are basic: {targets:?}");
}

#[test]
fn surgical_extraction_targets_nonbasic_cards_including_nonbasic_lands() {
    let board = board();
    let targets = legal_target_objects(&board.runner);
    assert!(targets.contains(&board.bolt), "{targets:?}");
    assert!(targets.contains(&board.field), "a nonbasic land is fine: {targets:?}");
}
