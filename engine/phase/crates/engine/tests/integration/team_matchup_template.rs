//! SCRATCH smoke test for the team matchup suite: proves real card data loads
//! through `add_real_card` and that a scenario can drive it. Removed before merge.

use engine::game::scenario::{GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::AbilityCost;
use engine::types::card_type::CoreType;
use engine::types::keywords::Keyword;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const KAITO: &str = "Kaito, Bane of Nightmares";

#[test]
fn kaito_real_card_is_a_hexproof_creature_on_his_controllers_turn() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let kaito = scenario.add_real_card(P0, KAITO, Zone::Battlefield, db);
    let _island = scenario.add_real_card(P1, "Island", Zone::Battlefield, db);
    let mut runner = scenario.build();
    // The engine derives characteristics lazily (after each action); a test that
    // inspects a freshly built board evaluates the layers first (CR 613).
    engine::game::layers::evaluate_layers(runner.state_mut());

    let obj = &runner.state().objects[&kaito];
    eprintln!(
        "kaito types={:?} p/t={:?}/{:?} loyalty={:?} keywords={:?}",
        obj.card_types, obj.power, obj.toughness, obj.loyalty, obj.keywords
    );
    for (i, ability) in obj.abilities.iter().enumerate() {
        let loyalty = match &ability.cost {
            Some(AbilityCost::Loyalty { amount }) => Some(*amount),
            _ => None,
        };
        eprintln!("ability {i}: loyalty={loyalty:?}");
    }
    assert!(obj.card_types.core_types.contains(&CoreType::Creature));
    assert!(obj.keywords.iter().any(|k| matches!(k, Keyword::Hexproof)));
}
