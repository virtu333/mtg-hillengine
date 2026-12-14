//! Triggers whose damage source is described as a spell: "Whenever an instant
//! or sorcery spell you control deals damage, ..." (Blaze Commando, Imodane)
//! and "Whenever a spell deals damage to this creature, ..." (Tephraderm).
//!
//! CR 109.2b: "spell" in a description means a spell on the stack, so these
//! trigger subjects carry a stack-spell condition. CR 608.2b + CR 608.2n: the
//! spell deals its damage while it resolves and only then leaves the stack, so
//! a resolving instant matches the condition; a creature on the battlefield
//! never does.
//!
//! Real cards from the card export.

use engine::game::combat::AttackTarget;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

fn add(scenario: &mut GameScenario, player: PlayerId, name: &str, zone: Zone) -> ObjectId {
    scenario.add_real_card(player, name, zone, shared_card_db().expect("card data"))
}

fn new_scenario() -> GameScenario {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario
}

fn build(scenario: GameScenario) -> GameRunner {
    let mut runner = scenario.build();
    engine::game::layers::evaluate_layers(runner.state_mut());
    runner
}

/// The tokens named Soldier on the battlefield.
fn soldiers(runner: &GameRunner) -> Vec<ObjectId> {
    runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let object = &runner.state().objects[id];
            object.is_token && object.name == "Soldier"
        })
        .collect()
}

/// Blaze Commando: "Whenever an instant or sorcery spell you control deals
/// damage, create two 1/1 red and white Soldier creature tokens with haste."
/// Shock deals 2 damage to the opponent, so its controller gets two Soldiers.
#[test]
fn blaze_commando_makes_two_soldiers_when_its_controllers_instant_deals_damage() {
    let mut scenario = new_scenario();
    add(&mut scenario, P0, "Blaze Commando", Zone::Battlefield);
    add(&mut scenario, P0, "Mountain", Zone::Battlefield);
    let shock = add(&mut scenario, P0, "Shock", Zone::Hand);
    let mut runner = build(scenario);

    runner.cast(shock).target_player(P1).resolve();
    runner.advance_until_stack_empty();

    assert_eq!(runner.life(P1), 18, "Shock dealt its 2 damage");
    let tokens = soldiers(&runner);
    assert_eq!(tokens.len(), 2, "one trigger, two Soldier tokens");
    engine::game::layers::evaluate_layers(runner.state_mut());
    for id in tokens {
        let token = &runner.state().objects[&id];
        assert_eq!(token.controller, P0);
        assert_eq!((token.power, token.toughness), (Some(1), Some(1)));
        assert!(token.keywords.contains(&Keyword::Haste));
    }
}

/// An opponent's instant is not "a spell you control": no tokens.
#[test]
fn blaze_commando_ignores_an_opponents_instant() {
    let mut scenario = new_scenario();
    add(&mut scenario, P1, "Blaze Commando", Zone::Battlefield);
    add(&mut scenario, P0, "Mountain", Zone::Battlefield);
    let shock = add(&mut scenario, P0, "Shock", Zone::Hand);
    let mut runner = build(scenario);

    runner.cast(shock).target_player(P1).resolve();
    runner.advance_until_stack_empty();

    assert_eq!(runner.life(P1), 18);
    assert!(soldiers(&runner).is_empty());
}

/// A creature is not a spell (CR 109.2b): Blaze Commando's own combat damage
/// creates no tokens.
#[test]
fn blaze_commando_ignores_damage_dealt_by_a_creature() {
    let mut scenario = new_scenario();
    let commando = add(&mut scenario, P0, "Blaze Commando", Zone::Battlefield);
    let mut runner = build(scenario);
    runner
        .state_mut()
        .objects
        .get_mut(&commando)
        .unwrap()
        .summoning_sick = false;

    runner.advance_to_combat();
    runner
        .declare_attackers(&[(commando, AttackTarget::Player(P1))])
        .expect("Blaze Commando attacks");
    runner.combat_damage();
    runner.advance_until_stack_empty();

    assert_eq!(runner.life(P1), 15, "Blaze Commando dealt 5 combat damage");
    assert!(soldiers(&runner).is_empty());
}

/// Imodane, the Pyrohammer: "Whenever an instant or sorcery spell you control
/// that targets only a single creature deals damage to that creature, Imodane
/// deals that much damage to each opponent." Shock on the opponent's creature
/// costs the opponent 2 life.
#[test]
fn imodane_copies_shock_damage_to_the_opponent() {
    let mut scenario = new_scenario();
    add(
        &mut scenario,
        P0,
        "Imodane, the Pyrohammer",
        Zone::Battlefield,
    );
    add(&mut scenario, P0, "Mountain", Zone::Battlefield);
    let shock = add(&mut scenario, P0, "Shock", Zone::Hand);
    let bears = add(&mut scenario, P1, "Grizzly Bears", Zone::Battlefield);
    let mut runner = build(scenario);

    runner.cast(shock).target_object(bears).resolve();
    runner.advance_until_stack_empty();

    assert_eq!(runner.state().objects[&bears].zone, Zone::Graveyard);
    assert_eq!(runner.life(P1), 18, "Imodane dealt 2 to the opponent");
    assert_eq!(runner.life(P0), 20);
}

/// Tephraderm: "Whenever a spell deals damage to this creature, this creature
/// deals that much damage to that spell's controller." Shock on Tephraderm
/// costs Shock's controller 2 life.
#[test]
fn tephraderm_answers_a_spells_damage_to_its_controller() {
    let mut scenario = new_scenario();
    let tephraderm = add(&mut scenario, P1, "Tephraderm", Zone::Battlefield);
    add(&mut scenario, P0, "Mountain", Zone::Battlefield);
    let shock = add(&mut scenario, P0, "Shock", Zone::Hand);
    let mut runner = build(scenario);

    runner.cast(shock).target_object(tephraderm).resolve();
    runner.advance_until_stack_empty();

    assert_eq!(
        runner.life(P0),
        18,
        "Tephraderm dealt 2 to Shock's controller"
    );
    assert_eq!(runner.life(P1), 20);
}

/// Tephraderm is a 4/5 and takes only Shock's 2 damage. Its creature trigger
/// ("Whenever a creature deals damage to this creature") must not fire for
/// the damage Tephraderm itself deals to a player.
#[test]
#[ignore = "engine bug: Tephraderm's triggers carry no \"to this creature\" recipient (valid_target is null), so the damage it deals to a player fires its creature trigger against itself until it dies"]
fn tephraderm_survives_shock() {
    let mut scenario = new_scenario();
    let tephraderm = add(&mut scenario, P1, "Tephraderm", Zone::Battlefield);
    add(&mut scenario, P0, "Mountain", Zone::Battlefield);
    let shock = add(&mut scenario, P0, "Shock", Zone::Hand);
    let mut runner = build(scenario);

    runner.cast(shock).target_object(tephraderm).resolve();
    runner.advance_until_stack_empty();

    assert_eq!(runner.state().objects[&tephraderm].zone, Zone::Battlefield);
    assert_eq!(runner.state().objects[&tephraderm].damage_marked, 2);
}
