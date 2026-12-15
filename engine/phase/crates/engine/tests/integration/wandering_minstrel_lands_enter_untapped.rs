//! The Wandering Minstrel: "Lands you control enter untapped." Same
//! replacement as Spelunking. Rulings: a land with its own "enters tapped"
//! ability can enter untapped (its controller orders the two effects, CR
//! 616.1); an opponent's land is unaffected.

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::game_state::WaitingFor;
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

fn play_land_with_minstrel(minstrel_owner: Option<engine::types::player::PlayerId>, land: &str) -> (GameRunner, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    if let Some(owner) = minstrel_owner {
        scenario.add_real_card(owner, "The Wandering Minstrel", Zone::Battlefield, db);
    }
    let land = scenario.add_real_card(P0, land, Zone::Hand, db);
    let mut runner = scenario.build();
    let card_id = runner.state().objects[&land].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: land,
            card_id,
        })
        .expect("play the land");
    (runner, land)
}

/// CR 616.1: the land's controller orders the two replacements; the one
/// applied last decides. `first` names the one applied first.
fn order_replacements(runner: &mut GameRunner, first: &str) {
    let WaitingFor::ReplacementChoice { candidates, .. } = runner.state().waiting_for.clone()
    else {
        panic!("expected a replacement order choice: {:?}", runner.state().waiting_for);
    };
    let index = candidates
        .iter()
        .position(|candidate| candidate.source_name == first)
        .expect("candidate");
    runner
        .act(GameAction::ChooseReplacement { index })
        .expect("order the replacements");
}

#[test]
fn guildgate_can_enter_untapped_with_the_wandering_minstrel() {
    let (mut runner, gate) = play_land_with_minstrel(Some(P0), "Azorius Guildgate");
    order_replacements(&mut runner, "Azorius Guildgate");
    assert_eq!(runner.state().objects[&gate].zone, Zone::Battlefield);
    assert!(!runner.state().objects[&gate].tapped);
}

#[test]
fn guildgate_can_enter_tapped_if_the_minstrel_applies_first() {
    let (mut runner, gate) = play_land_with_minstrel(Some(P0), "Azorius Guildgate");
    order_replacements(&mut runner, "The Wandering Minstrel");
    assert!(runner.state().objects[&gate].tapped);
}

#[test]
fn guildgate_enters_tapped_without_the_wandering_minstrel() {
    let (runner, gate) = play_land_with_minstrel(None, "Azorius Guildgate");
    assert!(runner.state().objects[&gate].tapped, "reach guard");
}

#[test]
fn opponents_wandering_minstrel_does_not_untap_my_lands() {
    let (runner, gate) = play_land_with_minstrel(Some(P1), "Azorius Guildgate");
    assert!(runner.state().objects[&gate].tapped);
}
