//! Automatic payment makes the choices a player makes while activating mana
//! abilities to pay a cost (CR 601.2g + CR 601.2h): which permanents pay a
//! "Tap an untapped creature you control" leg (Springleaf Drum class), and
//! which of a source's alternative mana abilities to activate (Tablet of
//! Discovery's `{R}{R}` beside its `{R}`). The castability preview runs the same
//! planner, so every board here checks that the preview and the live automatic
//! payment agree.

use engine::game::casting::can_cast_object_now;
use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaColor, ManaCost, ManaCostShard};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

const TAP_A_CREATURE: &str =
    "{T}, Tap an untapped creature you control: Add one mana of any color.";
const TAP_AN_ARTIFACT_OR_CREATURE: &str =
    "{T}, Tap an untapped artifact or creature you control: Add one mana of any color.";
const ELF: &str = "{T}: Add {G}.";
/// Tablet of Discovery's two mana abilities.
const ONE_OR_TWO_RED: &str =
    "{T}: Add {R}.\n{T}: Add {R}{R}. Spend this mana only to cast instant and sorcery spells.";

fn cost(shards: &[ManaCostShard], generic: u32) -> ManaCost {
    ManaCost::Cost {
        shards: shards.to_vec(),
        generic,
    }
}

fn sorcery(scenario: &mut GameScenario, cost: ManaCost) -> ObjectId {
    scenario
        .add_spell_to_hand_from_oracle(P0, "Payment Witness", false, "Draw a card.")
        .with_mana_cost(cost)
        .id()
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

fn floating_mana(runner: &GameRunner) -> usize {
    runner.state().players[P0.0 as usize].mana_pool.total()
}

/// CR 601.2g + CR 605.3a: with Plains and a Drum-class source whose only
/// creature is a vanilla 2/2, automatic payment activates the source and taps
/// the creature for its cost.
#[test]
fn tap_leg_source_taps_the_only_creature() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let plains = scenario.add_basic_land(P0, ManaColor::White);
    let drum = scenario
        .add_artifact_from_oracle(P0, "Drum", TAP_A_CREATURE)
        .id();
    let bears = scenario.add_creature(P0, "Bears", 2, 2).id();
    let spell = sorcery(&mut scenario, cost(&[ManaCostShard::White], 1));
    let mut runner = scenario.build();

    assert!(auto_cast(&mut runner, spell));
    assert!(tapped(&runner, plains) && tapped(&runner, drum) && tapped(&runner, bears));
}

/// CR 118.3 + CR 601.2h: the plan taps the Elf for its own {G}, so the Drum
/// must tap the other creature; tapping the Elf would leave the plan a mana
/// short.
#[test]
fn tap_leg_skips_a_creature_the_plan_taps_for_mana() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let drum = scenario
        .add_artifact_from_oracle(P0, "Drum", TAP_A_CREATURE)
        .id();
    let elf = scenario.add_creature_from_oracle(P0, "Elf", 1, 1, ELF).id();
    let bears = scenario.add_creature(P0, "Bears", 2, 2).id();
    let spell = sorcery(&mut scenario, cost(&[ManaCostShard::Green], 1));
    let mut runner = scenario.build();

    assert!(auto_cast(&mut runner, spell));
    assert!(tapped(&runner, drum) && tapped(&runner, elf) && tapped(&runner, bears));
    assert_eq!(floating_mana(&runner), 0);
}

/// CR 601.2h: when either creature could pay the Drum's leg, automatic
/// payment taps the one without a mana ability of its own and leaves the Elf
/// untapped.
#[test]
fn tap_leg_prefers_a_creature_without_a_mana_ability() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let plains = scenario.add_basic_land(P0, ManaColor::White);
    let drum = scenario
        .add_artifact_from_oracle(P0, "Drum", TAP_A_CREATURE)
        .id();
    let elf = scenario.add_creature_from_oracle(P0, "Elf", 1, 1, ELF).id();
    let bears = scenario.add_creature(P0, "Bears", 2, 2).id();
    let spell = sorcery(&mut scenario, cost(&[ManaCostShard::White], 1));
    let mut runner = scenario.build();

    assert!(auto_cast(&mut runner, spell));
    assert!(tapped(&runner, plains) && tapped(&runner, drum) && tapped(&runner, bears));
    assert!(!tapped(&runner, elf), "the Elf keeps its own mana ability");
}

/// CR 601.2h + CR 118.3: two Drum-class sources pay one cost together, each
/// tapping a different creature.
#[test]
fn two_tap_leg_sources_pay_together() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let first = scenario
        .add_artifact_from_oracle(P0, "First Drum", TAP_A_CREATURE)
        .id();
    let second = scenario
        .add_artifact_from_oracle(P0, "Second Drum", TAP_A_CREATURE)
        .id();
    let bears = scenario.add_creature(P0, "Bears", 2, 2).id();
    let wolf = scenario.add_creature(P0, "Wolf", 2, 2).id();
    let spell = sorcery(&mut scenario, cost(&[], 2));
    let mut runner = scenario.build();

    assert!(auto_cast(&mut runner, spell));
    for id in [first, second, bears, wolf] {
        assert!(tapped(&runner, id));
    }
}

/// CR 601.2h: the legs are assigned together. The artifact-or-creature
/// source's first choice is the summoning-sick creature, which is also the
/// Drum's only creature; it must take the spare artifact instead so both pay.
#[test]
fn tap_legs_with_different_filters_share_the_candidates() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let relic = scenario
        .add_artifact_from_oracle(P0, "Relic", TAP_AN_ARTIFACT_OR_CREATURE)
        .id();
    let drum = scenario
        .add_artifact_from_oracle(P0, "Drum", TAP_A_CREATURE)
        .id();
    let wall = scenario.add_creature(P0, "Wall", 0, 4).id();
    let trinket = scenario.add_artifact_from_oracle(P0, "Trinket", "").id();
    let spell = sorcery(&mut scenario, cost(&[], 2));
    let mut runner = scenario.build();
    runner
        .state_mut()
        .objects
        .get_mut(&wall)
        .unwrap()
        .summoning_sick = true;

    assert!(auto_cast(&mut runner, spell));
    for id in [relic, drum, wall, trinket] {
        assert!(tapped(&runner, id));
    }
}

/// CR 118.3: the Elf is the only creature, so it can pay either for its own
/// {G} or for the Drum's leg, not both: one mana in all. A {1}{G} spell is
/// neither offered nor paid, and nothing is tapped.
#[test]
fn tap_leg_source_without_a_spare_creature_is_not_castable() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let drum = scenario
        .add_artifact_from_oracle(P0, "Drum", TAP_A_CREATURE)
        .id();
    let elf = scenario.add_creature_from_oracle(P0, "Elf", 1, 1, ELF).id();
    let spell = sorcery(&mut scenario, cost(&[ManaCostShard::Green], 1));
    let mut runner = scenario.build();

    assert!(!auto_cast(&mut runner, spell));
    assert_eq!(runner.state().objects[&spell].zone, Zone::Hand);
    assert!(!tapped(&runner, drum) && !tapped(&runner, elf));
}

/// CR 601.2g + CR 106.6: Island pays {U}; the generic {2} needs Tablet's
/// restricted {R}{R}, which a sorcery may spend, rather than its {R}.
#[test]
fn wider_mana_ability_pays_generic_when_the_narrow_one_falls_short() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let island = scenario.add_basic_land(P0, ManaColor::Blue);
    let tablet = scenario
        .add_artifact_from_oracle(P0, "Tablet", ONE_OR_TWO_RED)
        .id();
    let spell = sorcery(&mut scenario, cost(&[ManaCostShard::Blue], 2));
    let mut runner = scenario.build();

    assert!(auto_cast(&mut runner, spell));
    assert!(tapped(&runner, island) && tapped(&runner, tablet));
    assert_eq!(floating_mana(&runner), 0);
}

/// With a Mountain to help, Tablet's {R} is enough: automatic payment does not
/// make two mana where one is needed, so nothing is left floating.
#[test]
fn narrow_mana_ability_kept_when_it_is_enough() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let island = scenario.add_basic_land(P0, ManaColor::Blue);
    let mountain = scenario.add_basic_land(P0, ManaColor::Red);
    let tablet = scenario
        .add_artifact_from_oracle(P0, "Tablet", ONE_OR_TWO_RED)
        .id();
    let spell = sorcery(&mut scenario, cost(&[ManaCostShard::Blue], 2));
    let mut runner = scenario.build();

    assert!(auto_cast(&mut runner, spell));
    assert!(tapped(&runner, island) && tapped(&runner, mountain) && tapped(&runner, tablet));
    assert_eq!(floating_mana(&runner), 0);
}

/// CR 106.6: Tablet's {R}{R} can't be spent on a creature spell, so its wider
/// ability is no help there: a {2}{U} creature from Island + Tablet is neither
/// offered nor paid.
#[test]
fn restricted_wider_mana_ability_never_pays_a_creature_spell() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let island = scenario.add_basic_land(P0, ManaColor::Blue);
    let tablet = scenario
        .add_artifact_from_oracle(P0, "Tablet", ONE_OR_TWO_RED)
        .id();
    let creature = scenario
        .add_creature_to_hand(P0, "Payment Witness Creature", 2, 2)
        .with_mana_cost(cost(&[ManaCostShard::Blue], 2))
        .id();
    let mut runner = scenario.build();

    assert!(!auto_cast(&mut runner, creature));
    assert_eq!(runner.state().objects[&creature].zone, Zone::Hand);
    assert!(!tapped(&runner, island) && !tapped(&runner, tablet));
}
