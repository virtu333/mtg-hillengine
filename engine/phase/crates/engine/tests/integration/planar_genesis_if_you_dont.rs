//! Planar Genesis: "Look at the top four cards of your library. You may put a
//! land card from among them onto the battlefield tapped. If you don't, put a
//! card from among them into your hand. Put the rest on the bottom of your
//! library in a random order." CR 608.2c: the hand keep happens only if no
//! land was put onto the battlefield.

use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

/// P0 casts Planar Genesis over `top` (four cards) above one Plains. Returns
/// the runner parked on the first keep, the top ids and the Plains.
fn cast_over(top: [&str; 4]) -> (GameRunner, Vec<ObjectId>, ObjectId) {
    cast_over_with(top, &[])
}

/// `cast_over` with `permanents` also on P0's battlefield.
fn cast_over_with(top: [&str; 4], permanents: &[&str]) -> (GameRunner, Vec<ObjectId>, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let genesis = scenario.add_real_card(P0, "Planar Genesis", Zone::Hand, db);
    for land in ["Forest", "Island"] {
        scenario.add_real_card(P0, land, Zone::Battlefield, db);
    }
    for name in permanents {
        scenario.add_real_card(P0, name, Zone::Battlefield, db);
    }
    let top: Vec<ObjectId> = top
        .iter()
        .map(|name| scenario.add_real_card(P0, name, Zone::Library, db))
        .collect();
    let plains = scenario.add_real_card(P0, "Plains", Zone::Library, db);
    let mut runner = scenario.build();
    let mut library = top.clone();
    library.push(plains);
    runner.state_mut().players[0].library = library.into();

    let card_id = runner.state().objects[&genesis].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: genesis,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Planar Genesis is castable");
    runner.pass_both_players();
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::DigChoice { .. }),
        "the land keep: {:?}",
        runner.state().waiting_for
    );
    (runner, top, plains)
}

fn assert_rest_on_bottom(runner: &GameRunner, plains: ObjectId, rest: &[ObjectId]) {
    let library: Vec<ObjectId> = runner.state().players[0].library.iter().copied().collect();
    assert_eq!(library[0], plains);
    let mut bottom = library[1..].to_vec();
    bottom.sort();
    let mut rest = rest.to_vec();
    rest.sort();
    assert_eq!(bottom, rest);
}

#[test]
fn planar_genesis_land_kept_means_no_card_to_hand() {
    let (mut runner, top, plains) = cast_over(["Forest", "Opt", "Grizzly Bears", "Lightning Bolt"]);
    let hand_before = runner.state().players[0].hand.len();
    runner
        .act(GameAction::SelectCards { cards: vec![top[0]] })
        .expect("keep the Forest");
    assert!(
        !matches!(runner.state().waiting_for, WaitingFor::DigChoice { .. }),
        "no hand keep after a land: {:?}",
        runner.state().waiting_for
    );
    let forest = &runner.state().objects[&top[0]];
    assert_eq!(forest.zone, Zone::Battlefield);
    assert!(forest.tapped, "the land enters tapped");
    assert_eq!(runner.state().players[0].hand.len(), hand_before);
    assert_rest_on_bottom(&runner, plains, &top[1..]);
}

#[test]
fn planar_genesis_no_land_kept_puts_a_card_into_hand() {
    let (mut runner, top, plains) = cast_over(["Forest", "Opt", "Grizzly Bears", "Lightning Bolt"]);
    runner
        .act(GameAction::SelectCards { cards: vec![] })
        .expect("decline the land");
    let WaitingFor::DigChoice { selectable_cards, keep_count, .. } = &runner.state().waiting_for
    else {
        panic!("the hand keep: {:?}", runner.state().waiting_for);
    };
    assert_eq!(*keep_count, 1);
    assert!(selectable_cards.contains(&top[0]), "any card, the Forest too");
    runner
        .act(GameAction::SelectCards { cards: vec![top[1]] })
        .expect("take Opt");
    assert_eq!(runner.state().objects[&top[1]].zone, Zone::Hand);
    assert_rest_on_bottom(&runner, plains, &[top[0], top[2], top[3]]);
}

#[test]
fn planar_genesis_without_a_land_still_gives_a_card() {
    let (mut runner, top, plains) =
        cast_over(["Opt", "Grizzly Bears", "Lightning Bolt", "Shock"]);
    runner
        .act(GameAction::SelectCards { cards: vec![] })
        .expect("no land to keep");
    runner
        .act(GameAction::SelectCards { cards: vec![top[2]] })
        .expect("take Lightning Bolt");
    assert_eq!(runner.state().objects[&top[2]].zone, Zone::Hand);
    assert_rest_on_bottom(&runner, plains, &[top[0], top[1], top[3]]);
}

/// CR 118.12: "If you don't" checks the choice, not what happened. A Dryad
/// Arbor kept but exiled instead by Containment Priest still counts as kept,
/// so no card goes to hand and the other three go to the bottom.
#[test]
fn planar_genesis_land_exiled_instead_gives_no_card() {
    let (mut runner, top, plains) = cast_over_with(
        ["Dryad Arbor", "Opt", "Grizzly Bears", "Lightning Bolt"],
        &["Containment Priest"],
    );
    let hand_before = runner.state().players[0].hand.len();
    runner
        .act(GameAction::SelectCards { cards: vec![top[0]] })
        .expect("keep Dryad Arbor");
    assert_eq!(runner.state().objects[&top[0]].zone, Zone::Exile);
    assert!(
        !matches!(runner.state().waiting_for, WaitingFor::DigChoice { .. }),
        "no hand keep after choosing a land: {:?}",
        runner.state().waiting_for
    );
    assert_eq!(runner.state().players[0].hand.len(), hand_before);
    assert_rest_on_bottom(&runner, plains, &top[1..]);
}
