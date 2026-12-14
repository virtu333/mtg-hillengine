//! Which mana sources automatic payment selects (CR 601.2g + CR 601.2h) when
//! the first plan cannot be carried out or a cheaper one exists:
//!
//! - a "Tap an untapped creature you control" source (Springleaf Drum) is
//!   dropped from the plan when no creature is left to pay its cost, and the
//!   cost is planned again with the remaining sources;
//! - a source's wider mana ability with an extra cost (Crystal Vein's
//!   sacrifice) replaces its plain one only when nothing else can pay.
//!
//! The castability preview runs the same planner, so each board checks that
//! the preview agrees with the live automatic payment. Real cards from the
//! card export, except the Treasure token and the spells being paid for.

use engine::game::casting::can_cast_object_now;
use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaColor, ManaCost, ManaCostShard};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const TREASURE: &str = "{T}, Sacrifice this artifact: Add one mana of any color.";

fn real(scenario: &mut GameScenario, name: &str) -> ObjectId {
    scenario.add_real_card(
        P0,
        name,
        Zone::Battlefield,
        shared_card_db().expect("card data"),
    )
}

fn sorcery(scenario: &mut GameScenario, shards: &[ManaCostShard], generic: u32) -> ObjectId {
    scenario
        .add_spell_to_hand_from_oracle(P0, "Payment Witness", false, "Draw a card.")
        .with_mana_cost(ManaCost::Cost {
            shards: shards.to_vec(),
            generic,
        })
        .id()
}

fn build(scenario: GameScenario) -> GameRunner {
    let mut runner = scenario.build();
    engine::game::layers::evaluate_layers(runner.state_mut());
    runner
}

/// Casts with automatic payment after checking that the preview agrees with
/// the live payment's outcome. Returns whether the cast went through.
fn auto_cast(runner: &mut GameRunner, spell: ObjectId) -> bool {
    let offered = can_cast_object_now(runner.state(), P0, spell);
    let card_id = runner.state().objects[&spell].card_id;
    let cast = runner.act(GameAction::CastSpell {
        object_id: spell,
        card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    });
    let cast_ok = cast.is_ok()
        && matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
        && runner.state().stack.iter().any(|entry| entry.id == spell);
    assert_eq!(
        offered, cast_ok,
        "castability preview ({offered}) must agree with automatic payment ({cast:?})"
    );
    cast_ok
}

fn tapped(runner: &GameRunner, id: ObjectId) -> bool {
    runner.state().objects[&id].tapped
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    runner.state().objects[&id].zone
}

fn floating_mana(runner: &GameRunner) -> usize {
    runner.state().players[P0.0 as usize].mana_pool.total()
}

/// CR 601.2g + CR 601.2h + CR 118.3: Springleaf Drum, Llanowar Elves (the only
/// creature) and a Treasure can pay {1}{G}: Elves for {G}, Treasure for {1}.
/// The planner prefers the Drum to the Treasure, but the Elves cannot both
/// make {G} and be tapped for the Drum, so the Drum is left out and the
/// Treasure pays. The spell is offered and cast; the Drum stays untapped.
#[test]
fn drum_without_a_free_creature_is_replaced_by_another_source() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let drum = real(&mut scenario, "Springleaf Drum");
    let elves = real(&mut scenario, "Llanowar Elves");
    let treasure = scenario
        .add_artifact_from_oracle(P0, "Treasure", TREASURE)
        .id();
    let spell = sorcery(&mut scenario, &[ManaCostShard::Green], 1);
    let mut runner = build(scenario);

    assert!(auto_cast(&mut runner, spell));
    assert!(tapped(&runner, elves), "Elves pay {{G}}");
    assert_ne!(
        zone(&runner, treasure),
        Zone::Battlefield,
        "the Treasure is sacrificed for {{1}}"
    );
    assert!(!tapped(&runner, drum), "the Drum had no creature to tap");
    assert_eq!(floating_mana(&runner), 0);
}

/// CR 118.3: with only the Drum and the Elves, one creature can pay for one
/// mana in all. A {1}{G} spell is neither offered nor paid, and nothing is
/// tapped.
#[test]
fn drum_and_its_only_creature_cannot_pay_two_mana() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let drum = real(&mut scenario, "Springleaf Drum");
    let elves = real(&mut scenario, "Llanowar Elves");
    let spell = sorcery(&mut scenario, &[ManaCostShard::Green], 1);
    let mut runner = build(scenario);

    assert!(!auto_cast(&mut runner, spell));
    assert_eq!(zone(&runner, spell), Zone::Hand);
    assert!(!tapped(&runner, drum) && !tapped(&runner, elves));
}

/// Positive control for the test above: a second creature pays the Drum's
/// cost, so the Drum is used and the Treasure is kept.
#[test]
fn drum_pays_when_a_spare_creature_can_be_tapped() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let drum = real(&mut scenario, "Springleaf Drum");
    let elves = real(&mut scenario, "Llanowar Elves");
    let bears = real(&mut scenario, "Grizzly Bears");
    let treasure = scenario
        .add_artifact_from_oracle(P0, "Treasure", TREASURE)
        .id();
    let spell = sorcery(&mut scenario, &[ManaCostShard::Green], 1);
    let mut runner = build(scenario);

    assert!(auto_cast(&mut runner, spell));
    assert!(tapped(&runner, drum) && tapped(&runner, elves) && tapped(&runner, bears));
    assert_eq!(zone(&runner, treasure), Zone::Battlefield);
    assert!(!tapped(&runner, treasure));
    assert_eq!(floating_mana(&runner), 0);
}

/// CR 601.2h: Crystal Vein, Dwarven Ruins and an Island pay {2}{R}{R}. Only
/// the Ruins' sacrifice ability makes {R}{R}. The generic {2} is then paid by
/// Crystal Vein's {C} and the Island: Crystal Vein is not sacrificed for
/// {C}{C} while the Island can pay.
#[test]
fn sacrifice_row_does_not_replace_a_plain_row_while_a_land_can_pay() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let vein = real(&mut scenario, "Crystal Vein");
    let ruins = real(&mut scenario, "Dwarven Ruins");
    let island = scenario.add_basic_land(P0, ManaColor::Blue);
    let spell = sorcery(&mut scenario, &[ManaCostShard::Red, ManaCostShard::Red], 2);
    let mut runner = build(scenario);
    // Dwarven Ruins enters tapped; this board has it untapped, as on a later turn.
    runner.state_mut().objects.get_mut(&ruins).unwrap().tapped = false;

    assert!(auto_cast(&mut runner, spell));
    assert_ne!(
        zone(&runner, ruins),
        Zone::Battlefield,
        "Dwarven Ruins is sacrificed for {{R}}{{R}}"
    );
    assert!(tapped(&runner, island), "the Island pays generic");
    assert_eq!(zone(&runner, vein), Zone::Battlefield);
    assert!(tapped(&runner, vein));
    assert_eq!(floating_mana(&runner), 0);
}

/// CR 601.2g + CR 601.2h: Crystal Vein alone can pay {2} only by its sacrifice
/// ability, so that ability is used: a payable spell stays castable.
#[test]
fn sacrifice_row_pays_generic_when_nothing_else_can() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let vein = real(&mut scenario, "Crystal Vein");
    let spell = sorcery(&mut scenario, &[], 2);
    let mut runner = build(scenario);

    assert!(auto_cast(&mut runner, spell));
    assert_ne!(zone(&runner, vein), Zone::Battlefield);
    assert_eq!(floating_mana(&runner), 0);
}

/// CR 601.2h: Crystal Vein alone cannot pay {3} either way. The spell is
/// neither offered nor paid, and Crystal Vein is not sacrificed for a payment
/// that fails.
#[test]
fn sacrifice_row_is_not_used_for_a_payment_that_stays_short() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let vein = real(&mut scenario, "Crystal Vein");
    let spell = sorcery(&mut scenario, &[], 3);
    let mut runner = build(scenario);

    assert!(!auto_cast(&mut runner, spell));
    assert_eq!(zone(&runner, spell), Zone::Hand);
    assert_eq!(zone(&runner, vein), Zone::Battlefield);
    assert!(!tapped(&runner, vein));
}
