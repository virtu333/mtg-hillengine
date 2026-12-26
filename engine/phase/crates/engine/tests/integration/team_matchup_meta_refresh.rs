//! Card checks for the four decks the 2026-12-21 metagame refresh added: Gruul
//! Leyline Aggro, Izzet Aggro, Jeskai Momo and 4c Reanimator. One section per
//! card that none of the earlier team decks plays.
//!
//! Every card is the real parsed card from the card export (`add_real_card`).
//! A is P0, B is P1. Each test drives the production pipeline (cast, activate,
//! pass priority, combat) and asserts what the card's Oracle text says happens.
//! The same situations run on the simulation engine as
//! `engine/antikythera/scenarios/m5/meta-refresh-*.scn`, so a difference
//! between the two engines shows as one of the two failing.

use engine::game::casting::can_cast_object_now;
use engine::game::combat::AttackTarget;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::{AlternativeCastDecision, GameAction};
use engine::types::counter::CounterType;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn db() -> &'static engine::database::card_db::CardDatabase {
    shared_card_db().expect("card data")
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

fn add(scenario: &mut GameScenario, player: PlayerId, name: &str, zone: Zone) -> ObjectId {
    scenario.add_real_card(player, name, zone, db())
}

fn add_n(
    scenario: &mut GameScenario,
    player: PlayerId,
    name: &str,
    zone: Zone,
    n: usize,
) -> Vec<ObjectId> {
    (0..n).map(|_| add(scenario, player, name, zone)).collect()
}

/// Put `names` on top of `player`'s library, top card first (`add_real_card`
/// appends to the bottom, so the first name ends up on top).
fn library(scenario: &mut GameScenario, player: PlayerId, names: &[&str]) -> Vec<ObjectId> {
    names
        .iter()
        .map(|name| add(scenario, player, name, Zone::Library))
        .collect()
}

fn obj(runner: &GameRunner, id: ObjectId) -> &engine::game::game_object::GameObject {
    &runner.state().objects[&id]
}

fn zone(runner: &GameRunner, id: ObjectId) -> Zone {
    obj(runner, id).zone
}

fn pt(runner: &GameRunner, id: ObjectId) -> (i32, i32) {
    let o = obj(runner, id);
    (o.power.unwrap_or(0), o.toughness.unwrap_or(0))
}

fn has(runner: &GameRunner, id: ObjectId, keyword: Keyword) -> bool {
    obj(runner, id).keywords.contains(&keyword)
}

fn plus_counters(runner: &GameRunner, id: ObjectId) -> u32 {
    obj(runner, id)
        .counters
        .get(&CounterType::Plus1Plus1)
        .copied()
        .unwrap_or(0)
}

fn hand_size(runner: &GameRunner, player: PlayerId) -> usize {
    runner.state().players[player.0 as usize].hand.len()
}

fn graveyard_names(runner: &GameRunner, player: PlayerId) -> Vec<String> {
    let mut names: Vec<String> = runner.state().players[player.0 as usize]
        .graveyard
        .iter()
        .map(|id| runner.state().objects[id].name.clone())
        .collect();
    names.sort();
    names
}

fn is_priority(runner: &GameRunner) -> bool {
    matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
}

/// Make it `active`'s turn at `phase` with `priority` holding priority
/// (setup only).
fn set_turn(runner: &mut GameRunner, active: PlayerId, phase: Phase, priority: PlayerId) {
    let state = runner.state_mut();
    state.active_player = active;
    state.phase = phase;
    state.priority_player = priority;
    state.waiting_for = WaitingFor::Priority { player: priority };
}

/// Resolve everything on the stack. Fails if a prompt is left pending.
fn settle(runner: &mut GameRunner) {
    runner.advance_until_stack_empty();
    assert!(
        is_priority(runner) && runner.state().stack.is_empty(),
        "expected an empty stack and a priority window, got {:?}",
        runner.state().waiting_for,
    );
}

fn cast_action(runner: &GameRunner, spell: ObjectId) -> GameAction {
    GameAction::CastSpell {
        object_id: spell,
        card_id: runner.state().objects[&spell].card_id,
        targets: vec![],
        payment_mode: CastPaymentMode::Auto,
    }
}

/// A creature attacks B alone and is not blocked; returns after combat damage.
fn attack_unblocked(runner: &mut GameRunner, attacker: ObjectId) {
    runner.advance_to_combat();
    runner
        .declare_attackers(&[(attacker, AttackTarget::Player(P1))])
        .expect("declare the attacker");
    runner.combat_damage();
}

// ---------------------------------------------------------------------------
// Izzet Aggro
// ---------------------------------------------------------------------------

/// Ojer Axonil, Deepest Might: "If a red source you control would deal an
/// amount of noncombat damage less than Ojer Axonil's power to an opponent,
/// that source deals damage equal to Ojer Axonil's power instead."
/// Shock's 2 becomes 4. CR 614.1a.
#[test]
fn ojer_axonil_raises_shock_to_its_power() {
    let mut s = new_scenario();
    add(&mut s, P0, "Ojer Axonil, Deepest Might", Zone::Battlefield);
    add(&mut s, P0, "Mountain", Zone::Battlefield);
    let shock = add(&mut s, P0, "Shock", Zone::Hand);
    let mut runner = build(s);

    runner.cast(shock).target_player(P1).resolve();
    settle(&mut runner);
    assert_eq!(runner.life(P1), 16, "Shock deals 4 with Ojer Axonil out");
}

/// The replacement applies only to an amount LESS than Ojer Axonil's power:
/// 5 damage from a red spell stays 5.
#[test]
fn ojer_axonil_leaves_larger_damage_alone() {
    let mut s = new_scenario();
    add(&mut s, P0, "Ojer Axonil, Deepest Might", Zone::Battlefield);
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 5);
    let axe = add(&mut s, P0, "Lava Axe", Zone::Hand);
    let mut runner = build(s);

    runner.cast(axe).target_player(P1).resolve();
    settle(&mut runner);
    assert_eq!(runner.life(P1), 15, "Lava Axe still deals 5");
}

/// Only damage to an opponent is raised: Shock at a creature deals 2, and an
/// opponent's own Shock at Ojer Axonil's controller deals 2.
#[test]
fn ojer_axonil_does_not_raise_damage_to_creatures_or_from_opponents() {
    let mut s = new_scenario();
    add(&mut s, P0, "Ojer Axonil, Deepest Might", Zone::Battlefield);
    add(&mut s, P0, "Mountain", Zone::Battlefield);
    add(&mut s, P1, "Mountain", Zone::Battlefield);
    let giant = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let shock = add(&mut s, P0, "Shock", Zone::Hand);
    let their_shock = add(&mut s, P1, "Shock", Zone::Hand);
    let mut runner = build(s);

    runner.cast(shock).target_object(giant).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, giant), Zone::Battlefield, "2 damage on a 3/3");
    assert_eq!(obj(&runner, giant).damage_marked, 2);

    set_turn(&mut runner, P0, Phase::PreCombatMain, P1);
    runner.cast(their_shock).target_player(P0).resolve();
    settle(&mut runner);
    assert_eq!(runner.life(P0), 18, "the opponent's Shock deals 2");
}

/// Combat damage is not raised: a red 1/1 attacker deals 1.
#[test]
fn ojer_axonil_does_not_raise_combat_damage() {
    let mut s = new_scenario();
    add(&mut s, P0, "Ojer Axonil, Deepest Might", Zone::Battlefield);
    let goblin = add(&mut s, P0, "Raging Goblin", Zone::Battlefield);
    let mut runner = build(s);

    attack_unblocked(&mut runner, goblin);
    assert_eq!(runner.life(P1), 19);
}

/// Razorkin Needlehead's trigger is noncombat damage from a red source, so
/// with Ojer Axonil each card an opponent draws costs them 4.
#[test]
fn ojer_axonil_raises_needlehead_trigger() {
    let mut s = new_scenario();
    add(&mut s, P0, "Ojer Axonil, Deepest Might", Zone::Battlefield);
    add(&mut s, P0, "Razorkin Needlehead", Zone::Battlefield);
    library(&mut s, P1, &["Mountain", "Mountain"]);
    library(&mut s, P0, &["Mountain", "Mountain"]);
    let mut runner = build(s);
    set_turn(&mut runner, P1, Phase::Upkeep, P1);

    runner.advance_to_phase(Phase::PreCombatMain);
    settle(&mut runner);
    assert_eq!(runner.life(P1), 16, "one draw, 4 damage");
}

/// Ojer Axonil dies and returns tapped as Temple of Power, a land.
#[test]
fn ojer_axonil_returns_as_temple_of_power() {
    let mut s = new_scenario();
    let ojer = add(&mut s, P0, "Ojer Axonil, Deepest Might", Zone::Battlefield);
    add_n(&mut s, P1, "Swamp", Zone::Battlefield, 3);
    let murder = add(&mut s, P1, "Murder", Zone::Hand);
    let mut runner = build(s);
    set_turn(&mut runner, P0, Phase::PreCombatMain, P1);

    runner.cast(murder).target_object(ojer).resolve();
    settle(&mut runner);
    let temple = runner
        .state()
        .battlefield
        .iter()
        .copied()
        .find(|id| obj(&runner, *id).name == "Temple of Power")
        .expect("Ojer Axonil is back as Temple of Power");
    assert!(obj(&runner, temple).tapped, "it returns tapped");
    assert_eq!(obj(&runner, temple).controller, P0);
}

/// Razorkin Needlehead: 1 damage to an opponent for each card they draw, and
/// first strike only during its controller's turn.
#[test]
fn razorkin_needlehead_pings_draws_and_has_first_strike_on_its_turn() {
    let mut s = new_scenario();
    let needle = add(&mut s, P0, "Razorkin Needlehead", Zone::Battlefield);
    library(&mut s, P1, &["Mountain", "Mountain"]);
    library(&mut s, P0, &["Mountain", "Mountain"]);
    let mut runner = build(s);
    assert!(has(&runner, needle, Keyword::FirstStrike), "its own turn");

    set_turn(&mut runner, P1, Phase::Upkeep, P1);
    engine::game::layers::evaluate_layers(runner.state_mut());
    assert!(
        !has(&runner, needle, Keyword::FirstStrike),
        "no first strike on the opponent's turn"
    );
    runner.advance_to_phase(Phase::PreCombatMain);
    settle(&mut runner);
    assert_eq!(runner.life(P1), 19);
    assert_eq!(runner.life(P0), 20);
}

/// Scalding Viper: an opponent's spell with mana value 3 or less costs them 1
/// life; mana value 4 does not, and neither does its controller's own spell.
#[test]
fn scalding_viper_punishes_cheap_spells_only() {
    let mut s = new_scenario();
    add(&mut s, P0, "Scalding Viper", Zone::Battlefield);
    add(&mut s, P0, "Mountain", Zone::Battlefield);
    add_n(&mut s, P1, "Mountain", Zone::Battlefield, 8);
    let own = add(&mut s, P0, "Shock", Zone::Hand);
    let cheap = add(&mut s, P1, "Raging Goblin", Zone::Hand);
    let three = add(&mut s, P1, "Gray Ogre", Zone::Hand);
    let four = add(&mut s, P1, "Hill Giant", Zone::Hand);
    let mut runner = build(s);

    runner.cast(own).target_player(P1).resolve();
    settle(&mut runner);
    assert_eq!(runner.life(P0), 20, "its controller's spells are free");
    assert_eq!(runner.life(P1), 18);

    set_turn(&mut runner, P1, Phase::PreCombatMain, P1);
    runner.cast(cheap).resolve();
    settle(&mut runner);
    assert_eq!(runner.life(P1), 17, "mana value 1");
    runner.cast(three).resolve();
    settle(&mut runner);
    assert_eq!(runner.life(P1), 16, "mana value 3");
    runner.cast(four).resolve();
    settle(&mut runner);
    assert_eq!(runner.life(P1), 16, "mana value 4 is safe");
}

/// Steam Clean (Scalding Viper's Adventure) returns a nonland permanent to
/// hand, then the card waits in exile and the Viper can be cast from there.
#[test]
fn steam_clean_bounces_then_viper_is_cast_from_exile() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, 2);
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 2);
    let viper = add(&mut s, P0, "Scalding Viper", Zone::Hand);
    let giant = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let mut runner = build(s);

    runner
        .cast(viper)
        .adventure_face(false)
        .target_object(giant)
        .resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, giant), Zone::Hand, "Hill Giant is bounced");
    assert_eq!(zone(&runner, viper), Zone::Exile, "on an adventure");

    assert!(can_cast_object_now(runner.state(), P0, viper));
    runner.cast(viper).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, viper), Zone::Battlefield);
}

/// Greasewrench Goblin: "Exhaust — {2}{R}: Discard up to two cards, then draw
/// that many cards. Put a +1/+1 counter on this creature." Once only.
#[test]
fn greasewrench_goblin_exhaust_loots_two_once() {
    let mut s = new_scenario();
    let goblin = add(&mut s, P0, "Greasewrench Goblin", Zone::Battlefield);
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 6);
    let a = add(&mut s, P0, "Hill Giant", Zone::Hand);
    let b = add(&mut s, P0, "Raging Goblin", Zone::Hand);
    add(&mut s, P0, "Lava Axe", Zone::Hand);
    library(&mut s, P0, &["Shock", "Shock", "Shock"]);
    let mut runner = build(s);

    runner
        .act(GameAction::ActivateAbility {
            source_id: goblin,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("exhaust is offered");
    runner.advance_until_stack_empty();
    match runner.state().waiting_for.clone() {
        WaitingFor::DiscardChoice { cards, .. } => {
            assert!(cards.contains(&a) && cards.contains(&b));
            runner
                .act(GameAction::SelectCards { cards: vec![a, b] })
                .expect("discard two");
        }
        other => panic!("expected the discard choice, got {other:?}"),
    }
    settle(&mut runner);
    assert_eq!(
        graveyard_names(&runner, P0),
        vec!["Hill Giant", "Raging Goblin"]
    );
    assert_eq!(hand_size(&runner, P0), 3, "Lava Axe and two drawn cards");
    assert_eq!(plus_counters(&runner, goblin), 1);

    let again = runner.act(GameAction::ActivateAbility {
        source_id: goblin,
        ability_index: 0,
        payment_mode: CastPaymentMode::Auto,
    });
    assert!(again.is_err(), "an exhaust ability is activated only once");
}

/// Greasewrench Goblin discarding nothing draws nothing but still grows.
#[test]
fn greasewrench_goblin_exhaust_may_discard_nothing() {
    let mut s = new_scenario();
    let goblin = add(&mut s, P0, "Greasewrench Goblin", Zone::Battlefield);
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 3);
    add(&mut s, P0, "Hill Giant", Zone::Hand);
    library(&mut s, P0, &["Shock", "Shock", "Shock"]);
    let mut runner = build(s);

    runner
        .act(GameAction::ActivateAbility {
            source_id: goblin,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("exhaust is offered");
    runner.advance_until_stack_empty();
    match runner.state().waiting_for.clone() {
        WaitingFor::DiscardChoice { .. } => {
            runner
                .act(GameAction::SelectCards { cards: vec![] })
                .expect("discard nothing");
        }
        other => panic!("expected the discard choice, got {other:?}"),
    }
    settle(&mut runner);
    assert_eq!(
        hand_size(&runner, P0),
        1,
        "nothing discarded, nothing drawn"
    );
    assert_eq!(plus_counters(&runner, goblin), 1);
}

/// Scorching Shot: 5 damage to target creature; it cannot target a player.
#[test]
fn scorching_shot_kills_a_five_toughness_creature() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 2);
    let shot = add(&mut s, P0, "Scorching Shot", Zone::Hand);
    let big = add(&mut s, P1, "Colossal Dreadmaw", Zone::Battlefield);
    let small = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let mut runner = build(s);

    runner.cast(shot).target_object(big).resolve();
    settle(&mut runner);
    assert_eq!(obj(&runner, big).damage_marked, 5, "a 6/6 survives with 5");
    assert_eq!(zone(&runner, small), Zone::Battlefield);
    assert_eq!(runner.life(P1), 20);
}

/// Vibrant Outburst: 3 damage to any target and tap up to one target creature.
#[test]
fn vibrant_outburst_burns_and_taps() {
    let mut s = new_scenario();
    add(&mut s, P0, "Mountain", Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let outburst = add(&mut s, P0, "Vibrant Outburst", Zone::Hand);
    let giant = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let dreadmaw = add(&mut s, P1, "Colossal Dreadmaw", Zone::Battlefield);
    let mut runner = build(s);

    runner
        .cast(outburst)
        .target_objects(&[giant, dreadmaw])
        .resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, giant), Zone::Graveyard, "3 damage");
    assert!(obj(&runner, dreadmaw).tapped, "the other target is tapped");
    assert_eq!(obj(&runner, dreadmaw).damage_marked, 0);
    assert_eq!(runner.life(P1), 20);
}

// ---------------------------------------------------------------------------
// Gruul Leyline Aggro
// ---------------------------------------------------------------------------

/// Blossoming Defense: +2/+2 and hexproof until end of turn, own creature only.
#[test]
fn blossoming_defense_pumps_and_protects() {
    let mut s = new_scenario();
    add(&mut s, P0, "Forest", Zone::Battlefield);
    add(&mut s, P1, "Mountain", Zone::Battlefield);
    let bears = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    let defense = add(&mut s, P0, "Blossoming Defense", Zone::Hand);
    let shock = add(&mut s, P1, "Shock", Zone::Hand);
    let mut runner = build(s);

    runner.cast(defense).target_object(bears).resolve();
    settle(&mut runner);
    assert_eq!(pt(&runner, bears), (4, 4));
    assert!(has(&runner, bears, Keyword::Hexproof));

    set_turn(&mut runner, P0, Phase::PreCombatMain, P1);
    let action = cast_action(&runner, shock);
    runner.act(action).expect("Shock has the player to aim at");
    let offered = format!("{:?}", runner.state().waiting_for);
    assert!(
        matches!(
            runner.state().waiting_for,
            WaitingFor::TargetSelection { .. }
        ),
        "expected Shock's target choice, got {offered}"
    );
    assert!(
        !offered.contains(&format!("Object({bears:?})")),
        "an opponent cannot target a hexproof creature: {offered}"
    );
}

/// Leyline of Resonance: "Whenever you cast an instant or sorcery spell that
/// targets only a single creature you control, copy that spell." Blossoming
/// Defense on your own creature gives +4/+4 in all.
#[test]
fn leyline_of_resonance_copies_a_pump_spell() {
    let mut s = new_scenario();
    add(&mut s, P0, "Leyline of Resonance", Zone::Battlefield);
    add(&mut s, P0, "Forest", Zone::Battlefield);
    let bears = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    let defense = add(&mut s, P0, "Blossoming Defense", Zone::Hand);
    let mut runner = build(s);

    runner.cast(defense).target_object(bears).resolve();
    take_first_offers(&mut runner);
    assert_eq!(pt(&runner, bears), (6, 6), "the spell and its copy");
}

/// Leyline of Resonance does not copy a spell aimed at an opponent's creature
/// or at a player.
#[test]
fn leyline_of_resonance_ignores_spells_aimed_elsewhere() {
    let mut s = new_scenario();
    add(&mut s, P0, "Leyline of Resonance", Zone::Battlefield);
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 2);
    let giant = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let one = add(&mut s, P0, "Shock", Zone::Hand);
    let two = add(&mut s, P0, "Shock", Zone::Hand);
    let mut runner = build(s);

    runner.cast(one).target_object(giant).resolve();
    take_first_offers(&mut runner);
    assert_eq!(obj(&runner, giant).damage_marked, 2, "no copy");
    runner.cast(two).target_player(P1).resolve();
    take_first_offers(&mut runner);
    assert_eq!(runner.life(P1), 18, "no copy");
}

/// Leyline of Resonance copies Might of the Meek on your own creature: two
/// cards drawn, and with a Mouse +2/+0 in all.
#[test]
fn leyline_of_resonance_copies_might_of_the_meek() {
    let mut s = new_scenario();
    add(&mut s, P0, "Leyline of Resonance", Zone::Battlefield);
    add(&mut s, P0, "Mountain", Zone::Battlefield);
    add(&mut s, P0, "Heartfire Hero", Zone::Battlefield);
    let bears = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    let might = add(&mut s, P0, "Might of the Meek", Zone::Hand);
    library(&mut s, P0, &["Forest", "Forest", "Forest"]);
    let mut runner = build(s);

    runner.cast(might).target_object(bears).resolve();
    take_first_offers(&mut runner);
    assert_eq!(
        hand_size(&runner, P0),
        2,
        "the spell and its copy each draw"
    );
    assert_eq!(pt(&runner, bears), (4, 2), "+1/+0 twice with a Mouse");
    assert!(has(&runner, bears, Keyword::Trample));
}

/// Might of the Meek: trample always, +1/+0 only with a Mouse, and the card is
/// drawn either way.
#[test]
fn might_of_the_meek_without_a_mouse_still_draws() {
    let mut s = new_scenario();
    add(&mut s, P0, "Mountain", Zone::Battlefield);
    let bears = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    let might = add(&mut s, P0, "Might of the Meek", Zone::Hand);
    library(&mut s, P0, &["Forest", "Forest"]);
    let mut runner = build(s);

    runner.cast(might).target_object(bears).resolve();
    settle(&mut runner);
    assert_eq!(pt(&runner, bears), (2, 2), "no Mouse, no +1/+0");
    assert!(has(&runner, bears, Keyword::Trample));
    assert_eq!(hand_size(&runner, P0), 1, "draw a card");
}

#[test]
fn might_of_the_meek_with_a_mouse_gives_plus_one() {
    let mut s = new_scenario();
    add(&mut s, P0, "Mountain", Zone::Battlefield);
    add(&mut s, P0, "Heartfire Hero", Zone::Battlefield);
    let bears = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    let might = add(&mut s, P0, "Might of the Meek", Zone::Hand);
    library(&mut s, P0, &["Forest", "Forest"]);
    let mut runner = build(s);

    runner.cast(might).target_object(bears).resolve();
    settle(&mut runner);
    assert_eq!(pt(&runner, bears), (3, 2));
    assert!(has(&runner, bears, Keyword::Trample));
    assert_eq!(hand_size(&runner, P0), 1);
}

/// Turn Inside Out: +3/+0, and when the creature dies this turn its controller
/// (the spell's) manifests dread: one of the top two cards enters face down as
/// a 2/2 and the other goes to the graveyard.
#[test]
fn turn_inside_out_manifests_dread_when_the_creature_dies() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 2);
    let goblin = add(&mut s, P0, "Raging Goblin", Zone::Battlefield);
    let tio = add(&mut s, P0, "Turn Inside Out", Zone::Hand);
    let shock = add(&mut s, P0, "Shock", Zone::Hand);
    library(&mut s, P0, &["Hill Giant", "Forest", "Forest"]);
    let mut runner = build(s);

    runner.cast(tio).target_object(goblin).resolve();
    settle(&mut runner);
    assert_eq!(pt(&runner, goblin), (4, 1));

    runner.cast(shock).target_object(goblin).resolve();
    runner.advance_until_stack_empty();
    // Manifest dread asks which of the two cards to manifest.
    for _ in 0..4 {
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } => break,
            other => {
                let actions = engine::ai_support::legal_actions(runner.state());
                let first = actions
                    .first()
                    .cloned()
                    .unwrap_or_else(|| panic!("no action offered at {other:?}"));
                runner.act(first).expect("answer the manifest dread prompt");
                runner.advance_until_stack_empty();
            }
        }
    }
    assert_eq!(zone(&runner, goblin), Zone::Graveyard);
    let face_down: Vec<ObjectId> = runner
        .state()
        .battlefield
        .iter()
        .copied()
        .filter(|id| obj(&runner, *id).face_down)
        .collect();
    assert_eq!(face_down.len(), 1, "one card is manifested");
    assert_eq!(pt(&runner, face_down[0]), (2, 2));
    assert_eq!(
        runner.state().players[0].graveyard.len(),
        4,
        "Raging Goblin, Turn Inside Out, Shock and the other card"
    );
}

/// Dreadmaw's Ire: +2/+2, trample and "Whenever this creature deals combat
/// damage to a player, destroy target artifact that player controls."
#[test]
fn dreadmaws_ire_destroys_an_artifact_on_combat_damage() {
    let mut s = new_scenario();
    add(&mut s, P0, "Mountain", Zone::Battlefield);
    let bears = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    let ire = add(&mut s, P0, "Dreadmaw's Ire", Zone::Hand);
    let relic = add(&mut s, P1, "Darksteel Relic", Zone::Battlefield);
    let rod = add(&mut s, P1, "Rod of Ruin", Zone::Battlefield);
    let mut runner = build(s);

    assert!(
        !can_cast_object_now(runner.state(), P0, ire),
        "needs an attacking creature"
    );
    runner.advance_to_combat();
    runner
        .declare_attackers(&[(bears, AttackTarget::Player(P1))])
        .expect("attack");
    runner.cast(ire).target_object(bears).resolve();
    settle(&mut runner);
    assert_eq!(pt(&runner, bears), (4, 4));
    assert!(has(&runner, bears, Keyword::Trample));

    runner.combat_damage();
    // The trigger targets one of B's artifacts.
    if let WaitingFor::TriggerTargetSelection { .. } | WaitingFor::TargetSelection { .. } =
        runner.state().waiting_for.clone()
    {
        runner
            .act(GameAction::ChooseTarget {
                target: Some(engine::types::ability::TargetRef::Object(rod)),
            })
            .expect("target Rod of Ruin");
    }
    runner.advance_until_stack_empty();
    assert_eq!(runner.life(P1), 16);
    let destroyed = [relic, rod]
        .iter()
        .filter(|id| zone(&runner, **id) == Zone::Graveyard)
        .count();
    assert_eq!(destroyed, 1, "one artifact is destroyed");
    assert_eq!(
        zone(&runner, relic),
        Zone::Battlefield,
        "not the indestructible one"
    );
}

/// Questing Druid grows for a spell that is white, blue, black or red, and not
/// for a green one.
#[test]
fn questing_druid_grows_for_nongreen_colors() {
    let mut s = new_scenario();
    let druid = add(&mut s, P0, "Questing Druid", Zone::Battlefield);
    add(&mut s, P0, "Mountain", Zone::Battlefield);
    add(&mut s, P0, "Forest", Zone::Battlefield);
    let shock = add(&mut s, P0, "Shock", Zone::Hand);
    let growth = add(&mut s, P0, "Giant Growth", Zone::Hand);
    let mut runner = build(s);

    runner.cast(shock).target_player(P1).resolve();
    settle(&mut runner);
    assert_eq!(plus_counters(&runner, druid), 1, "a red spell");
    runner.cast(growth).target_object(druid).resolve();
    settle(&mut runner);
    assert_eq!(
        plus_counters(&runner, druid),
        1,
        "a green spell does nothing"
    );
}

/// Seek the Beast exiles the top two cards and they can be played until the
/// caster's next end step: cast on the opponent's turn, they are still
/// playable on the caster's own turn.
#[test]
fn seek_the_beast_cards_last_until_your_next_end_step() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 3);
    let druid = add(&mut s, P0, "Questing Druid", Zone::Hand);
    let top = library(&mut s, P0, &["Shock", "Forest", "Hill Giant", "Hill Giant"]);
    library(&mut s, P1, &["Forest", "Forest", "Forest"]);
    let mut runner = build(s);
    set_turn(&mut runner, P1, Phase::End, P0);

    runner.cast(druid).adventure_face(false).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, top[0]), Zone::Exile);
    assert_eq!(zone(&runner, top[1]), Zone::Exile);
    assert_eq!(zone(&runner, druid), Zone::Exile, "on an adventure");

    // A's next turn: the exiled Shock and Forest are playable.
    runner.advance_to_phase(Phase::Upkeep);
    runner.advance_to_phase(Phase::PreCombatMain);
    assert_eq!(runner.state().active_player, P0);
    runner
        .act(GameAction::PlayLand {
            object_id: top[1],
            card_id: obj(&runner, top[1]).card_id,
        })
        .expect("the exiled Forest is playable on A's next turn");
    assert!(can_cast_object_now(runner.state(), P0, top[0]));
    runner.cast(top[0]).target_player(P1).resolve();
    settle(&mut runner);
    assert_eq!(runner.life(P1), 18);
}

// ---------------------------------------------------------------------------
// Jeskai Momo
// ---------------------------------------------------------------------------

/// Frostcliff Siege, Jeskai: one card per combat in which creatures deal
/// combat damage to a player, however many connect.
#[test]
fn frostcliff_siege_jeskai_draws_once_per_combat() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 2);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let siege = add(&mut s, P0, "Frostcliff Siege", Zone::Hand);
    let a = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    let b = add(&mut s, P0, "Hill Giant", Zone::Battlefield);
    library(&mut s, P0, &["Forest", "Forest", "Forest"]);
    let mut runner = build(s);

    runner.cast(siege).choose_option("Jeskai").resolve();
    settle(&mut runner);
    assert_eq!(pt(&runner, a), (2, 2), "Jeskai gives no bonus");

    runner.advance_to_combat();
    runner
        .declare_attackers(&[(a, AttackTarget::Player(P1)), (b, AttackTarget::Player(P1))])
        .expect("attack with both");
    runner.combat_damage();
    runner.advance_until_stack_empty();
    assert_eq!(runner.life(P1), 15);
    assert_eq!(hand_size(&runner, P0), 1, "one card for the combat");
}

/// Frostcliff Siege, Temur: +1/+0, trample and haste, and no card.
#[test]
fn frostcliff_siege_temur_pumps_and_hastes() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 2);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let siege = add(&mut s, P0, "Frostcliff Siege", Zone::Hand);
    let a = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    library(&mut s, P0, &["Forest", "Forest", "Forest"]);
    let mut runner = build(s);

    runner.cast(siege).choose_option("Temur").resolve();
    settle(&mut runner);
    assert_eq!(pt(&runner, a), (3, 2));
    assert!(has(&runner, a, Keyword::Trample) && has(&runner, a, Keyword::Haste));

    attack_unblocked(&mut runner, a);
    runner.advance_until_stack_empty();
    assert_eq!(runner.life(P1), 17);
    assert_eq!(hand_size(&runner, P0), 0, "Temur draws nothing");
}

/// Spectacular Spider-Man: {1} gives it flying; {1} and sacrificing it gives
/// the controller's other creatures hexproof and indestructible this turn.
#[test]
fn spectacular_spider_man_abilities() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Plains", Zone::Battlefield, 2);
    let spidey = add(&mut s, P0, "Spectacular Spider-Man", Zone::Battlefield);
    let bears = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    let theirs = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let mut runner = build(s);

    runner.activate(spidey, 0).resolve();
    settle(&mut runner);
    assert!(has(&runner, spidey, Keyword::Flying));

    runner.activate(spidey, 1).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, spidey), Zone::Graveyard);
    assert!(has(&runner, bears, Keyword::Hexproof));
    assert!(has(&runner, bears, Keyword::Indestructible));
    assert!(!has(&runner, theirs, Keyword::Indestructible));
}

// ---------------------------------------------------------------------------
// 4c Reanimator
// ---------------------------------------------------------------------------

/// Answer every prompt with the first action the engine offers until a
/// priority window with an empty stack is reached. For "you may" prompts the
/// engine lists the yes answer first.
fn take_first_offers(runner: &mut GameRunner) {
    for _ in 0..40 {
        runner.advance_until_stack_empty();
        if is_priority(runner) && runner.state().stack.is_empty() {
            return;
        }
        take_one_offer(runner);
    }
    panic!("prompts did not finish: {:?}", runner.state().waiting_for);
}

/// Answer the pending prompt: yes to "you may", a card when one may be chosen,
/// otherwise the first action offered.
fn take_one_offer(runner: &mut GameRunner) {
    let actions = engine::ai_support::legal_actions(runner.state());
    let action = match runner.state().waiting_for.clone() {
        WaitingFor::OptionalEffectChoice { .. } => {
            GameAction::DecideOptionalEffect { accept: true }
        }
        WaitingFor::EffectZoneChoice { .. } | WaitingFor::SearchChoice { .. } => {
            actions.last().cloned().expect("a card choice is offered")
        }
        other => actions
            .first()
            .cloned()
            .unwrap_or_else(|| panic!("no action offered at {other:?}")),
    };
    runner
        .act(action)
        .unwrap_or_else(|e| panic!("offered action refused: {e:?}"));
}

/// Pass priority, declaring no attackers or blockers and answering other
/// prompts with the engine's offers, until `stop` holds.
fn pass_until(runner: &mut GameRunner, what: &str, stop: impl Fn(&GameRunner) -> bool) {
    for _ in 0..200 {
        if stop(runner) {
            return;
        }
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } => {
                runner.act(GameAction::PassPriority).expect("pass priority");
            }
            WaitingFor::DeclareAttackers { .. } => {
                runner.declare_attackers(&[]).expect("no attack");
            }
            WaitingFor::DeclareBlockers { .. } => {
                runner.declare_blockers(&[]).expect("no blocks");
            }
            _ => take_one_offer(runner),
        }
    }
    panic!("never reached {what}: {:?}", runner.state().waiting_for);
}

/// Go to `player`'s next precombat main phase, on a later turn than now.
fn to_next_main(runner: &mut GameRunner, player: PlayerId) {
    let turn = runner.state().turn_number;
    pass_until(runner, "the next main phase", |r| {
        r.state().turn_number > turn
            && r.state().active_player == player
            && r.state().phase == Phase::PreCombatMain
            && r.state().stack.is_empty()
            && is_priority(r)
    });
}

/// Stormkeld Vanguard can't be blocked by creatures with power 2 or less.
#[test]
fn stormkeld_vanguard_cannot_be_chump_blocked_by_small_creatures() {
    let mut s = new_scenario();
    let vanguard = add(&mut s, P0, "Stormkeld Vanguard", Zone::Battlefield);
    let bears = add(&mut s, P1, "Grizzly Bears", Zone::Battlefield);
    let giant = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let mut runner = build(s);

    runner.advance_to_combat();
    runner
        .declare_attackers(&[(vanguard, AttackTarget::Player(P1))])
        .expect("attack");
    pass_until(&mut runner, "the block", |r| {
        matches!(r.state().waiting_for, WaitingFor::DeclareBlockers { .. })
    });
    assert!(
        runner.declare_blockers(&[(bears, vanguard)]).is_err(),
        "a 2/2 cannot block Stormkeld Vanguard"
    );
    runner
        .declare_blockers(&[(giant, vanguard)])
        .expect("a 3/3 can block it");
    runner.combat_damage();
    assert_eq!(runner.life(P1), 20);
    assert_eq!(zone(&runner, giant), Zone::Graveyard);
}

/// Bear Down destroys an artifact or enchantment; the Vanguard is then cast
/// from exile.
#[test]
fn bear_down_then_vanguard_from_exile() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 8);
    let vanguard = add(&mut s, P0, "Stormkeld Vanguard", Zone::Hand);
    let rod = add(&mut s, P1, "Rod of Ruin", Zone::Battlefield);
    let mut runner = build(s);

    runner
        .cast(vanguard)
        .adventure_face(false)
        .target_object(rod)
        .resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, rod), Zone::Graveyard);
    assert_eq!(zone(&runner, vanguard), Zone::Exile);
    runner.cast(vanguard).resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, vanguard), Zone::Battlefield);
}

/// Formidable Speaker: "you may discard a card. If you do, search your library
/// for a creature card, reveal it, put it into your hand, then shuffle."
#[test]
fn formidable_speaker_discards_to_find_a_creature() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 3);
    let speaker = add(&mut s, P0, "Formidable Speaker", Zone::Hand);
    let fodder = add(&mut s, P0, "Shock", Zone::Hand);
    let lib = library(&mut s, P0, &["Forest", "Hill Giant", "Forest"]);
    let mut runner = build(s);

    runner.cast(speaker).accept_optional().resolve();
    take_first_offers(&mut runner);
    assert_eq!(zone(&runner, fodder), Zone::Graveyard, "the discard");
    assert_eq!(zone(&runner, lib[1]), Zone::Hand, "Hill Giant is found");
    assert_eq!(hand_size(&runner, P0), 1);
}

/// Declining Formidable Speaker's discard finds nothing.
#[test]
fn formidable_speaker_declined_finds_nothing() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 3);
    let speaker = add(&mut s, P0, "Formidable Speaker", Zone::Hand);
    let fodder = add(&mut s, P0, "Shock", Zone::Hand);
    let lib = library(&mut s, P0, &["Forest", "Hill Giant", "Forest"]);
    let mut runner = build(s);

    runner.cast(speaker).decline_optional().resolve();
    for _ in 0..6 {
        runner.advance_until_stack_empty();
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } => break,
            WaitingFor::OptionalEffectChoice { .. } => {
                runner
                    .act(GameAction::DecideOptionalEffect { accept: false })
                    .expect("decline");
            }
            other => panic!("unexpected prompt after declining: {other:?}"),
        }
    }
    assert_eq!(zone(&runner, fodder), Zone::Hand);
    assert_eq!(zone(&runner, lib[1]), Zone::Library);
}

/// Formidable Speaker's "{1}, {T}: Untap another target permanent."
#[test]
fn formidable_speaker_untaps_another_permanent() {
    let mut s = new_scenario();
    let speaker = add(&mut s, P0, "Formidable Speaker", Zone::Battlefield);
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 2);
    let giant = add(&mut s, P0, "Hill Giant", Zone::Battlefield);
    let mut runner = build(s);
    runner.state_mut().objects.get_mut(&giant).unwrap().tapped = true;

    runner.activate(speaker, 0).target_object(giant).resolve();
    settle(&mut runner);
    assert!(!obj(&runner, giant).tapped);
    assert!(obj(&runner, speaker).tapped);
}

/// Elektra, Daughter of the Hand: destroys a creature an opponent controls
/// with power 3 or less; a 6/6 is not a legal target.
#[test]
fn elektra_destroys_a_small_creature() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Swamp", Zone::Battlefield, 4);
    let elektra = add(&mut s, P0, "Elektra, Daughter of the Hand", Zone::Hand);
    let giant = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let big = add(&mut s, P1, "Colossal Dreadmaw", Zone::Battlefield);
    let mut runner = build(s);

    runner
        .cast(elektra)
        .target_object(big)
        .target_object(giant)
        .resolve();
    take_first_offers(&mut runner);
    assert_eq!(
        zone(&runner, big),
        Zone::Battlefield,
        "power 6 is not a target"
    );
    assert_eq!(zone(&runner, giant), Zone::Graveyard);
}

/// Elektra with only a 6/6 across the table: the trigger has no target and
/// nothing is destroyed.
#[test]
fn elektra_has_no_target_among_big_creatures() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Swamp", Zone::Battlefield, 4);
    let elektra = add(&mut s, P0, "Elektra, Daughter of the Hand", Zone::Hand);
    let big = add(&mut s, P1, "Colossal Dreadmaw", Zone::Battlefield);
    let own = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    let mut runner = build(s);

    runner.cast(elektra).resolve();
    take_first_offers(&mut runner);
    assert_eq!(zone(&runner, big), Zone::Battlefield);
    assert_eq!(
        zone(&runner, own),
        Zone::Battlefield,
        "not her controller's creature"
    );
}

/// Keen-Eyed Curator: {1} exiles a card from a graveyard; with four card types
/// among the cards exiled with it, it is 7/7 with trample.
#[test]
fn keen_eyed_curator_grows_at_four_card_types() {
    let mut s = new_scenario();
    let curator = add(&mut s, P0, "Keen-Eyed Curator", Zone::Battlefield);
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 4);
    let cards = [
        add(&mut s, P1, "Hill Giant", Zone::Graveyard),
        add(&mut s, P1, "Shock", Zone::Graveyard),
        add(&mut s, P0, "Forest", Zone::Graveyard),
        add(&mut s, P0, "Scorching Shot", Zone::Graveyard),
    ];
    let mut runner = build(s);

    for (i, card) in cards.iter().enumerate() {
        runner.activate(curator, 0).target_object(*card).resolve();
        settle(&mut runner);
        assert_eq!(zone(&runner, *card), Zone::Exile);
        if i < 3 {
            assert_eq!(pt(&runner, curator), (3, 3), "after {} exiled", i + 1);
        }
    }
    assert_eq!(
        pt(&runner, curator),
        (7, 7),
        "creature, instant, land, sorcery"
    );
    assert!(has(&runner, curator, Keyword::Trample));
}

/// Two creature cards and two lands are only two card types.
#[test]
fn keen_eyed_curator_counts_types_not_cards() {
    let mut s = new_scenario();
    let curator = add(&mut s, P0, "Keen-Eyed Curator", Zone::Battlefield);
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 4);
    let cards = [
        add(&mut s, P1, "Hill Giant", Zone::Graveyard),
        add(&mut s, P1, "Grizzly Bears", Zone::Graveyard),
        add(&mut s, P0, "Forest", Zone::Graveyard),
        add(&mut s, P0, "Mountain", Zone::Graveyard),
    ];
    let mut runner = build(s);
    for card in cards {
        runner.activate(curator, 0).target_object(card).resolve();
        settle(&mut runner);
    }
    assert_eq!(pt(&runner, curator), (3, 3));
}

/// Terror of the Peaks: another creature entering under your control deals
/// damage equal to its power, and an opponent's spell that targets the Terror
/// costs 3 more life.
#[test]
fn terror_of_the_peaks_damage_and_life_tax() {
    let mut s = new_scenario();
    let terror = add(&mut s, P0, "Terror of the Peaks", Zone::Battlefield);
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 4);
    let giant = add(&mut s, P0, "Hill Giant", Zone::Hand);
    add_n(&mut s, P1, "Mountain", Zone::Battlefield, 2);
    let shock = add(&mut s, P1, "Shock", Zone::Hand);
    let shot = add(&mut s, P1, "Scorching Shot", Zone::Hand);
    let mut runner = build(s);

    runner.cast(giant).target_player(P1).resolve();
    take_first_offers(&mut runner);
    assert_eq!(runner.life(P1), 17, "Hill Giant's power");

    set_turn(&mut runner, P1, Phase::PreCombatMain, P1);
    runner.cast(shock).target_object(terror).resolve();
    settle(&mut runner);
    assert_eq!(runner.life(P1), 14, "3 life to target the Terror");
    assert_eq!(obj(&runner, terror).damage_marked, 2);

    runner.state_mut().players[1].life = 2;
    assert!(
        runner
            .cast(shot)
            .target_object(terror)
            .try_resolve()
            .is_err()
            || zone(&runner, shot) == Zone::Hand,
        "with 2 life the 3 life can't be paid"
    );
}

/// Town Greeter: mill four, may take a land from among them, gain 2 life only
/// if the land taken is a Town.
#[test]
fn town_greeter_takes_a_land_from_the_milled_cards() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 2);
    let greeter = add(&mut s, P0, "Town Greeter", Zone::Hand);
    let lib = library(
        &mut s,
        P0,
        &[
            "Shock",
            "Hill Giant",
            "Mountain",
            "Shock",
            "Forest",
            "Forest",
        ],
    );
    let mut runner = build(s);

    runner.cast(greeter).resolve();
    take_first_offers(&mut runner);
    assert_eq!(zone(&runner, lib[2]), Zone::Hand, "the milled Mountain");
    assert_eq!(runner.state().players[0].graveyard.len(), 3);
    assert_eq!(zone(&runner, lib[4]), Zone::Library, "the fifth card stays");
    assert_eq!(runner.life(P0), 20, "Mountain is not a Town");
}

#[test]
fn town_greeter_gains_life_for_a_town() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 2);
    let greeter = add(&mut s, P0, "Town Greeter", Zone::Hand);
    let lib = library(
        &mut s,
        P0,
        &["Shock", "Starting Town", "Shock", "Shock", "Forest"],
    );
    let mut runner = build(s);

    runner.cast(greeter).resolve();
    take_first_offers(&mut runner);
    assert_eq!(zone(&runner, lib[1]), Zone::Hand);
    assert_eq!(runner.life(P0), 22);
}

/// Wistfulness cast with {G}{G} among its mana exiles an opponent's artifact
/// and does not loot; cast with {U}{U} it loots and does not exile.
#[test]
fn wistfulness_checks_the_colors_spent() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Forest", Zone::Battlefield, 5);
    let wist = add(&mut s, P0, "Wistfulness", Zone::Hand);
    let rod = add(&mut s, P1, "Rod of Ruin", Zone::Battlefield);
    library(&mut s, P0, &["Shock", "Shock", "Shock"]);
    let mut runner = build(s);

    runner
        .cast(wist)
        .alternative_cast(AlternativeCastDecision::Normal)
        .target_object(rod)
        .resolve();
    take_first_offers(&mut runner);
    assert_eq!(zone(&runner, wist), Zone::Battlefield);
    assert_eq!(zone(&runner, rod), Zone::Exile, "{{G}}{{G}} was spent");
    assert_eq!(hand_size(&runner, P0), 0, "no blue, no cards");
}

#[test]
fn wistfulness_with_blue_loots() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Island", Zone::Battlefield, 5);
    let wist = add(&mut s, P0, "Wistfulness", Zone::Hand);
    let rod = add(&mut s, P1, "Rod of Ruin", Zone::Battlefield);
    library(&mut s, P0, &["Shock", "Shock", "Shock"]);
    let mut runner = build(s);

    runner
        .cast(wist)
        .alternative_cast(AlternativeCastDecision::Normal)
        .resolve();
    take_first_offers(&mut runner);
    assert_eq!(zone(&runner, rod), Zone::Battlefield, "no green was spent");
    assert_eq!(hand_size(&runner, P0), 1, "draw two, discard one");
    assert_eq!(runner.state().players[0].graveyard.len(), 1);
}

/// Evoked for {G/U}{G/U} with one Forest and one Island, neither {G}{G} nor
/// {U}{U} was spent: nothing happens and Wistfulness is sacrificed.
#[test]
fn wistfulness_evoked_with_one_of_each_does_nothing() {
    let mut s = new_scenario();
    add(&mut s, P0, "Forest", Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let wist = add(&mut s, P0, "Wistfulness", Zone::Hand);
    let rod = add(&mut s, P1, "Rod of Ruin", Zone::Battlefield);
    library(&mut s, P0, &["Shock", "Shock", "Shock"]);
    let mut runner = build(s);

    runner
        .cast(wist)
        .alternative_cast(AlternativeCastDecision::Alternative)
        .resolve();
    take_first_offers(&mut runner);
    assert_eq!(zone(&runner, wist), Zone::Graveyard, "evoke sacrifices it");
    assert_eq!(zone(&runner, rod), Zone::Battlefield);
    assert_eq!(hand_size(&runner, P0), 0);
}

/// Willowrush Verge taps for {G} only while its controller controls a Forest
/// or an Island; the opponent's Forest does not count.
#[test]
fn willowrush_verge_green_needs_your_own_forest_or_island() {
    let mut s = new_scenario();
    add(&mut s, P0, "Willowrush Verge", Zone::Battlefield);
    add(&mut s, P1, "Forest", Zone::Battlefield);
    let bears = add(&mut s, P0, "Grizzly Bears", Zone::Hand);
    let elves = add(&mut s, P0, "Llanowar Elves", Zone::Hand);
    let mut runner = build(s);
    assert!(
        !can_cast_object_now(runner.state(), P0, elves),
        "no green from the Verge off the opponent's Forest"
    );
    assert!(!can_cast_object_now(runner.state(), P0, bears));

    let mut s = new_scenario();
    add(&mut s, P0, "Willowrush Verge", Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let elves = add(&mut s, P0, "Llanowar Elves", Zone::Hand);
    let mut runner2 = build(s);
    assert!(can_cast_object_now(runner2.state(), P0, elves));
    runner2.cast(elves).resolve();
    settle(&mut runner2);
    assert_eq!(zone(&runner2, elves), Zone::Battlefield);
    let _ = &mut runner;
}

/// Awaken the Honored Dead, chapter I: destroy target nonland permanent as it
/// enters.
#[test]
fn awaken_the_honored_dead_chapter_one_destroys() {
    let mut s = new_scenario();
    add(&mut s, P0, "Swamp", Zone::Battlefield);
    add(&mut s, P0, "Forest", Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let saga = add(&mut s, P0, "Awaken the Honored Dead", Zone::Hand);
    let giant = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let mut runner = build(s);

    runner.cast(saga).target_object(giant).resolve();
    take_first_offers(&mut runner);
    assert_eq!(zone(&runner, giant), Zone::Graveyard);
    assert_eq!(zone(&runner, saga), Zone::Battlefield);
}

/// Chapters II and III over the next two turns: mill three, then discard a
/// card to return a creature or land card from the graveyard to hand, and the
/// Saga is sacrificed.
#[test]
fn awaken_the_honored_dead_chapters_two_and_three() {
    let mut s = new_scenario();
    add(&mut s, P0, "Swamp", Zone::Battlefield);
    add(&mut s, P0, "Forest", Zone::Battlefield);
    add(&mut s, P0, "Island", Zone::Battlefield);
    let saga = add(&mut s, P0, "Awaken the Honored Dead", Zone::Hand);
    let lib = library(
        &mut s,
        P0,
        &[
            "Mountain",
            "Shock",
            "Hill Giant",
            "Shock",
            "Mountain",
            "Mountain",
            "Mountain",
        ],
    );
    library(&mut s, P1, &["Forest", "Forest", "Forest", "Forest"]);
    // Chapter I needs a target other than the Saga itself.
    let giant = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let mut runner = build(s);

    runner.cast(saga).target_object(giant).resolve();
    take_first_offers(&mut runner);

    // A's next turn: chapter II after the draw.
    to_next_main(&mut runner, P0);
    assert_eq!(zone(&runner, lib[0]), Zone::Hand, "the turn's draw");
    for id in &lib[1..4] {
        assert_eq!(
            zone(&runner, *id),
            Zone::Graveyard,
            "chapter II mills three"
        );
    }

    // The turn after: chapter III.
    to_next_main(&mut runner, P0);
    assert_eq!(zone(&runner, lib[2]), Zone::Hand, "Hill Giant comes back");
    assert_eq!(zone(&runner, saga), Zone::Graveyard, "sacrificed after III");
}

// ---------------------------------------------------------------------------
// Differences found by playing the same games on both engines
// ---------------------------------------------------------------------------

/// Lunar Convocation's "{1}{B}, Pay 2 life: Draw a card." at exactly 2 life.
/// CR 119.4: a player may pay life equal to their life total (they then lose
/// to CR 704.5a, but the payment is legal).
#[test]
fn paying_two_life_at_two_life_is_legal() {
    let mut s = new_scenario();
    let conv = add(&mut s, P0, "Lunar Convocation", Zone::Battlefield);
    add_n(&mut s, P0, "Swamp", Zone::Battlefield, 2);
    library(&mut s, P0, &["Forest", "Forest"]);
    s.with_life(P0, 2);
    let mut runner = build(s);

    let offered = engine::ai_support::legal_actions(runner.state());
    assert!(
        offered.iter().any(|a| matches!(
            a,
            GameAction::ActivateAbility { source_id, .. } if *source_id == conv
        )),
        "the ability is offered at 2 life: {offered:?}"
    );
    runner
        .act(GameAction::ActivateAbility {
            source_id: conv,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("activation at 2 life");
    assert_eq!(runner.life(P0), 0);
}

/// Firebending Lesson needs a creature to target (CR 601.2c): with none on
/// the battlefield it is not offered, kicked or not.
#[test]
fn firebending_lesson_needs_a_creature_to_target() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 5);
    add(&mut s, P1, "Rod of Ruin", Zone::Battlefield);
    let lesson = add(&mut s, P0, "Firebending Lesson", Zone::Hand);
    let mut runner = build(s);

    let offered = engine::ai_support::legal_actions(runner.state());
    assert!(
        !offered.iter().any(|a| matches!(
            a,
            GameAction::CastSpell { object_id, .. } if *object_id == lesson
        )),
        "no creature to target, so no cast: {offered:?}"
    );
    assert!(!can_cast_object_now(runner.state(), P0, lesson));
    let action = cast_action(&runner, lesson);
    assert!(runner.act(action).is_err(), "the cast is refused");
}

/// Firebending Lesson with a creature to target: 2 damage unkicked, 5 to the
/// same creature kicked ("that creature instead" picks no new target).
#[test]
fn firebending_lesson_deals_two_or_five_to_its_one_target() {
    let mut s = new_scenario();
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 5);
    let giant = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let lesson = add(&mut s, P0, "Firebending Lesson", Zone::Hand);
    let mut runner = build(s);
    assert!(can_cast_object_now(runner.state(), P0, lesson));
    runner
        .cast(lesson)
        .target_object(giant)
        .accept_optional()
        .resolve();
    settle(&mut runner);
    assert_eq!(zone(&runner, giant), Zone::Graveyard, "kicked: 5 damage");

    let mut s = new_scenario();
    add_n(&mut s, P0, "Mountain", Zone::Battlefield, 1);
    let giant = add(&mut s, P1, "Hill Giant", Zone::Battlefield);
    let lesson = add(&mut s, P0, "Firebending Lesson", Zone::Hand);
    let mut runner = build(s);
    runner.cast(lesson).target_object(giant).resolve();
    settle(&mut runner);
    assert_eq!(
        zone(&runner, giant),
        Zone::Battlefield,
        "unkicked: 2 damage"
    );
    assert_eq!(obj(&runner, giant).damage_marked, 2);
}

/// Requiting Hex needs a creature with mana value 2 or less (CR 601.2c); the
/// optional blight cost does not change what it can target.
#[test]
fn requiting_hex_needs_a_small_creature_to_target() {
    let offered_with = |target: &str| {
        let mut s = new_scenario();
        add_n(&mut s, P0, "Swamp", Zone::Battlefield, 2);
        add(&mut s, P0, "Grizzly Bears", Zone::Graveyard);
        add(&mut s, P1, target, Zone::Battlefield);
        let hex = add(&mut s, P0, "Requiting Hex", Zone::Hand);
        let runner = build(s);
        engine::ai_support::legal_actions(runner.state())
            .iter()
            .any(|a| matches!(a, GameAction::CastSpell { object_id, .. } if *object_id == hex))
    };
    assert!(offered_with("Grizzly Bears"));
    assert!(!offered_with("Gray Ogre"), "mana value 3 is no target");
}

/// CR 605.3a: Springleaf Drum taps a creature for mana while a cost is paid,
/// so a creature with no land behind it still pays for Spectacular
/// Spider-Man's ability.
///
/// Known gap, not asserted here: with Spider-Man as the only creature the
/// engine does not offer the ability, because the automatic payment keeps the
/// ability's own source untapped even when the ability's cost does not tap it.
#[test]
fn springleaf_drum_pays_for_spider_man_by_tapping_another_creature() {
    let mut s = new_scenario();
    add(&mut s, P0, "Springleaf Drum", Zone::Battlefield);
    let spidey = add(&mut s, P0, "Spectacular Spider-Man", Zone::Battlefield);
    let bears = add(&mut s, P0, "Grizzly Bears", Zone::Battlefield);
    let mut runner = build(s);
    let offered = engine::ai_support::legal_actions(runner.state());
    assert!(
        offered.iter().any(
            |a| matches!(a, GameAction::ActivateAbility { source_id, .. } if *source_id == spidey)
        ),
        "the Drum pays the {{1}}: {offered:?}"
    );
    runner.activate(spidey, 0).resolve();
    settle(&mut runner);
    assert!(has(&runner, spidey, Keyword::Flying));
    assert!(obj(&runner, bears).tapped);
    assert!(!obj(&runner, spidey).tapped);
}
