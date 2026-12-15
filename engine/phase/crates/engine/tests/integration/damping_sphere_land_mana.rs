//! Damping Sphere: "If a land is tapped for two or more mana, it produces {C}
//! instead of any other type and amount." (CR 106.12b + CR 614.1a). The
//! replacement reads the mana ability's whole production, so Urza's Tower
//! with the other two Urza lands and a bounce land each make one {C}, while a
//! land that makes one mana and nonland sources are untouched.

use engine::ai_support::legal_actions;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::game_state::CastPaymentMode;
use engine::types::identifiers::ObjectId;
use engine::types::mana::ManaType;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

fn board(sphere: bool, lands: &[&str]) -> (GameRunner, Vec<ObjectId>) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    if sphere {
        scenario.add_real_card(P0, "Damping Sphere", Zone::Battlefield, db);
    }
    let ids = lands
        .iter()
        .map(|name| scenario.add_real_card(P0, name, Zone::Battlefield, db))
        .collect();
    (scenario.build(), ids)
}

const TRON: [&str; 3] = ["Urza's Tower", "Urza's Mine", "Urza's Power Plant"];

#[test]
fn urzas_tower_makes_one_colorless_under_damping_sphere() {
    let (mut runner, lands) = board(true, &TRON);
    let outcome = runner.activate(lands[0], 0).resolve();
    assert_eq!(outcome.mana_pool_total(P0), 1);
    assert_eq!(outcome.mana_pool_color(P0, ManaType::Colorless), 1);
}

/// Reach guard: without the Sphere the Tower makes three.
#[test]
fn urzas_tower_makes_three_without_damping_sphere() {
    let (mut runner, lands) = board(false, &TRON);
    let outcome = runner.activate(lands[0], 0).resolve();
    assert_eq!(outcome.mana_pool_total(P0), 3);
}

/// A bounce land's {G}{U} becomes one {C}: "any other type and amount".
#[test]
fn bounce_land_makes_one_colorless_under_damping_sphere() {
    let (mut runner, lands) = board(true, &["Simic Growth Chamber"]);
    // The bounce land enters tapped; untap it as if a turn had passed.
    runner.state_mut().objects.get_mut(&lands[0]).unwrap().tapped = false;
    let outcome = runner.activate(lands[0], 0).resolve();
    assert_eq!(outcome.mana_pool_total(P0), 1);
    assert_eq!(outcome.mana_pool_color(P0, ManaType::Colorless), 1);
}

/// A land tapped for one mana is not affected.
#[test]
fn forest_still_makes_green_under_damping_sphere() {
    let (mut runner, lands) = board(true, &["Forest"]);
    let outcome = runner.activate(lands[0], 0).resolve();
    assert_eq!(outcome.mana_pool_total(P0), 1);
    assert_eq!(outcome.mana_pool_color(P0, ManaType::Green), 1);
}

/// Only lands are affected: Sol Ring still makes two.
#[test]
fn sol_ring_still_makes_two_under_damping_sphere() {
    let (mut runner, sources) = board(true, &["Sol Ring"]);
    let outcome = runner.activate(sources[0], 0).resolve();
    assert_eq!(outcome.mana_pool_total(P0), 2);
    assert_eq!(outcome.mana_pool_color(P0, ManaType::Colorless), 2);
}

fn castable(runner: &GameRunner, spell: ObjectId) -> bool {
    legal_actions(runner.state()).iter().any(
        |action| matches!(action, GameAction::CastSpell { object_id, .. } if *object_id == spell),
    )
}

fn tron_and_forest_with(spell: &str, sphere: bool) -> (GameRunner, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    if sphere {
        scenario.add_real_card(P0, "Damping Sphere", Zone::Battlefield, db);
    }
    for land in TRON.iter().chain(["Forest"].iter()) {
        scenario.add_real_card(P0, land, Zone::Battlefield, db);
    }
    let spell = scenario.add_real_card(P0, spell, Zone::Hand, db);
    (scenario.build(), spell)
}

/// Automatic payment counts the Sphere: Tron plus a Forest make 1 + 1 + 1 + 1
/// mana, enough for Thought-Knot Seer ({3}{C}).
#[test]
fn tron_pays_for_a_four_drop_under_damping_sphere() {
    let (mut runner, seer) = tron_and_forest_with("Thought-Knot Seer", true);
    assert!(castable(&runner, seer));
    runner
        .act(GameAction::CastSpell {
            object_id: seer,
            card_id: runner.state().objects[&seer].card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("cast");
    assert!(
        runner.state().stack.iter().any(|entry| entry.id == seer),
        "Thought-Knot Seer is on the stack: {:?}",
        runner.state().waiting_for
    );
}

/// ... but not for Wurmcoil Engine ({6}), which Tron alone pays for without
/// the Sphere.
#[test]
fn tron_cannot_pay_for_a_six_drop_under_damping_sphere() {
    let (runner, wurmcoil) = tron_and_forest_with("Wurmcoil Engine", false);
    assert!(castable(&runner, wurmcoil), "reach guard: 3 + 2 + 2 + 1 mana");
    let (runner, wurmcoil) = tron_and_forest_with("Wurmcoil Engine", true);
    assert!(!castable(&runner, wurmcoil));
}

/// `permanents` on P0's battlefield, all untapped (bounce lands and Lotus
/// Field enter tapped), the Sphere first when `sphere`, and `spell` in hand.
fn untapped_board_with(
    sphere: bool,
    permanents: &[&str],
    spell: &str,
) -> (GameRunner, Vec<ObjectId>, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    if sphere {
        scenario.add_real_card(P0, "Damping Sphere", Zone::Battlefield, db);
    }
    let ids: Vec<ObjectId> = permanents
        .iter()
        .map(|name| scenario.add_real_card(P0, name, Zone::Battlefield, db))
        .collect();
    let spell = scenario.add_real_card(P0, spell, Zone::Hand, db);
    let mut runner = scenario.build();
    for id in &ids {
        let object = runner.state_mut().objects.get_mut(id).unwrap();
        object.tapped = false;
        object.summoning_sick = false;
    }
    (runner, ids, spell)
}

/// CR 614.5 + CR 616.1: the Sphere applies once. Applied first, it leaves the
/// Tower's production at one {C}, which Mana Reflection then doubles; it does
/// not apply again to the doubled amount.
#[test]
fn mana_reflection_doubles_the_one_colorless_under_damping_sphere() {
    let mut permanents = vec!["Mana Reflection"];
    permanents.extend(TRON);
    let (mut runner, ids, _) = untapped_board_with(true, &permanents, "Opt");
    let outcome = runner.activate(ids[1], 0).resolve();
    assert_eq!(outcome.mana_pool_total(P0), 2);
    assert_eq!(outcome.mana_pool_color(P0, ManaType::Colorless), 2);
}

#[test]
fn nyxbloom_ancient_triples_the_one_colorless_under_damping_sphere() {
    let mut permanents = vec!["Nyxbloom Ancient"];
    permanents.extend(TRON);
    let (mut runner, ids, _) = untapped_board_with(true, &permanents, "Opt");
    let outcome = runner.activate(ids[1], 0).resolve();
    assert_eq!(outcome.mana_pool_total(P0), 3);
    assert_eq!(outcome.mana_pool_color(P0, ManaType::Colorless), 3);
}

/// Lotus Field ("Add three mana of any one color") makes one {C}: with one
/// Forest it no longer pays for Centaur Courser ({2}{G}).
#[test]
fn lotus_field_counts_as_one_colorless_under_damping_sphere() {
    let (runner, _, courser) =
        untapped_board_with(false, &["Lotus Field", "Forest"], "Centaur Courser");
    assert!(castable(&runner, courser), "reach guard: three green and one");
    let (runner, _, courser) =
        untapped_board_with(true, &["Lotus Field", "Forest"], "Centaur Courser");
    assert!(!castable(&runner, courser));
}

/// With two Forests, Lotus Field's {C} and the Forests' {G}{G} pay for the
/// Courser through automatic payment.
#[test]
fn lotus_field_pays_its_one_colorless_under_damping_sphere() {
    let (mut runner, _, courser) = untapped_board_with(
        true,
        &["Lotus Field", "Forest", "Forest"],
        "Centaur Courser",
    );
    assert!(castable(&runner, courser));
    runner
        .act(GameAction::CastSpell {
            object_id: courser,
            card_id: runner.state().objects[&courser].card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("cast");
    assert!(
        runner.state().stack.iter().any(|entry| entry.id == courser),
        "Centaur Courser is on the stack: {:?}",
        runner.state().waiting_for
    );
}

/// A filter land ({B/G}, {T}: Add {B}{B}, {B}{G}, or {G}{G}) fed by a Forest
/// makes one {C}, so the pair no longer pays for Kalonian Tusker ({G}{G}).
#[test]
fn filter_land_counts_as_one_colorless_under_damping_sphere() {
    let (runner, _, tusker) =
        untapped_board_with(false, &["Twilight Mire", "Forest"], "Kalonian Tusker");
    assert!(castable(&runner, tusker), "reach guard: Forest into {{G}}{{G}}");
    let (runner, _, tusker) =
        untapped_board_with(true, &["Twilight Mire", "Forest"], "Kalonian Tusker");
    assert!(!castable(&runner, tusker));
}

/// A source that needs a choice (City of Brass) sends castability through the
/// manual-payment capacity count; that count also sees Tron as three {C}.
#[test]
fn tron_with_city_of_brass_cannot_pay_for_a_six_drop_under_damping_sphere() {
    let mut permanents = TRON.to_vec();
    permanents.push("City of Brass");
    let (runner, _, wurmcoil) = untapped_board_with(false, &permanents, "Wurmcoil Engine");
    assert!(castable(&runner, wurmcoil), "reach guard: 7 + 1 mana");
    let (runner, _, wurmcoil) = untapped_board_with(true, &permanents, "Wurmcoil Engine");
    assert!(!castable(&runner, wurmcoil));
}


fn tron_with_sphere_for(owner: engine::types::player::PlayerId, zone: Zone) -> (GameRunner, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_real_card(owner, "Damping Sphere", zone, db);
    let tower = scenario.add_real_card(P0, TRON[0], Zone::Battlefield, db);
    for land in &TRON[1..] {
        scenario.add_real_card(P0, land, Zone::Battlefield, db);
    }
    (scenario.build(), tower)
}

/// The Sphere affects every player's lands: the opponent's Sphere is the
/// usual case.
#[test]
fn opponents_damping_sphere_makes_urzas_tower_one_colorless() {
    let (mut runner, tower) = tron_with_sphere_for(P1, Zone::Battlefield);
    let outcome = runner.activate(tower, 0).resolve();
    assert_eq!(outcome.mana_pool_total(P0), 1);
    assert_eq!(outcome.mana_pool_color(P0, ManaType::Colorless), 1);
}

/// A Sphere in hand does nothing.
#[test]
fn damping_sphere_in_hand_leaves_urzas_tower_alone() {
    let (mut runner, tower) = tron_with_sphere_for(P0, Zone::Hand);
    let outcome = runner.activate(tower, 0).resolve();
    assert_eq!(outcome.mana_pool_total(P0), 3);
}
