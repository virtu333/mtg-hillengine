//! Outside-review P2 cards (St. Louis Standard lists):
//!
//! - Captain Jean-Luc Picard: the searched Spacecraft enters with seven charge
//!   counters (CR 122.1 + CR 614.1c).
//! - Dr. Leonard "Bones" McCoy, mode two: when the chosen creature dies this
//!   turn, return that card at the beginning of the next end step with a
//!   +1/+1 counter (CR 603.7c + CR 400.7). Phase used to schedule the end step
//!   first and only then start watching for the death, so the card stayed in
//!   the graveyard.
//! - Dragonhawk, Fate's Tempest: the end-step damage is 2 for each card of the
//!   exile batch still in exile (CR 406.3 + CR 603.7c), not a fixed 2.
//! - Overlord of the Hauntwoods: Everywhere is a land with all five basic land
//!   types (CR 305.6).

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::TargetRef;
use engine::types::actions::{AlternativeCastDecision, GameAction};
use engine::types::counter::CounterType;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

fn add_mana(runner: &mut GameRunner, mana: &[ManaType]) {
    let pool = &mut runner.state_mut().players[0].mana_pool;
    for kind in mana {
        pool.add(ManaUnit::new(*kind, ObjectId(0), false, vec![]));
    }
}

fn cast_from_hand(runner: &mut GameRunner, spell: ObjectId) {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("the cast is accepted");
}

/// Pass priority until the stack is empty, answering a mode choice with
/// `mode` and any target prompt with `target`.
fn resolve_stack(runner: &mut GameRunner, mode: Option<usize>, target: Option<ObjectId>) {
    for _ in 0..60 {
        let action = match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return,
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::DeclareAttackers { .. } => GameAction::DeclareAttackers {
                attacks: vec![],
                bands: vec![],
            },
            WaitingFor::AbilityModeChoice { .. } => GameAction::SelectModes {
                indices: vec![mode.expect("a mode was expected")],
            },
            WaitingFor::TriggerTargetSelection { .. } | WaitingFor::TargetSelection { .. } => {
                GameAction::ChooseTarget {
                    target: target.map(TargetRef::Object),
                }
            }
            other => panic!("unexpected prompt {other:?}"),
        };
        runner.act(action).expect("the prompt answer is accepted");
    }
    panic!("the stack never emptied");
}

/// Advance to the end step, declaring no attackers on the way.
fn to_end_step(runner: &mut GameRunner) {
    for _ in 0..8 {
        runner.advance_to_end_step();
        if runner.state().phase == Phase::End {
            return;
        }
        if let WaitingFor::DeclareAttackers { .. } = runner.state().waiting_for {
            runner
                .act(GameAction::DeclareAttackers {
                    attacks: vec![],
                    bands: vec![],
                })
                .expect("no attackers");
        }
    }
    panic!("never reached the end step");
}

// ---------------------------------------------------------------------------
// Captain Jean-Luc Picard
// ---------------------------------------------------------------------------

/// Seven untapped Officers pay the cost; the found Spacecraft enters with
/// seven charge counters.
#[test]
fn picard_searched_spacecraft_enters_with_seven_charge_counters() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let picard = scenario.add_real_card(P0, "Captain Jean-Luc Picard", Zone::Battlefield, db);
    let officers: Vec<ObjectId> = (0..7)
        .map(|i| {
            scenario
                .add_creature(P0, &format!("Officer {i}"), 1, 1)
                .with_subtypes(vec!["Officer"])
                .id()
        })
        .collect();
    let craft = scenario.add_real_card(P0, "Borg Scout Sphere", Zone::Library, db);
    scenario.add_real_card(P0, "Island", Zone::Library, db);
    let mut runner = scenario.build();

    runner
        .activate(picard, 0)
        .pay_with(&officers)
        .search_first_legal()
        .resolve();

    assert_eq!(runner.state().objects[&craft].zone, Zone::Battlefield);
    assert_eq!(
        runner.state().objects[&craft]
            .counters
            .get(&CounterType::Generic("charge".into()))
            .copied(),
        Some(7)
    );
    for officer in &officers {
        assert!(runner.state().objects[officer].tapped);
    }
}

// ---------------------------------------------------------------------------
// Dr. Leonard "Bones" McCoy
// ---------------------------------------------------------------------------

/// P0 holds McCoy with {1}{G}{G}; `ally` is P0's creature and `foe` is P1's.
fn mccoy_board() -> (GameRunner, ObjectId, ObjectId, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let mccoy = scenario.add_real_card(P0, "Dr. Leonard \"Bones\" McCoy", Zone::Hand, db);
    let ally = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    let foe = scenario.add_real_card(P1, "Grizzly Bears", Zone::Battlefield, db);
    let mut runner = scenario.build();
    add_mana(
        &mut runner,
        &[ManaType::Green, ManaType::Green, ManaType::Colorless],
    );
    (runner, mccoy, ally, foe)
}

/// Destroy `victim` with a state-based death (lethal damage).
fn kill(runner: &mut GameRunner, victim: ObjectId) {
    runner
        .state_mut()
        .objects
        .get_mut(&victim)
        .unwrap()
        .damage_marked = 10;
    // The next priority check runs state-based actions (CR 704.3) through the
    // engine's own pipeline, delayed triggers included.
    runner.act(GameAction::PassPriority).expect("pass");
    resolve_stack(runner, None, None);
}

/// The protected creature dies; at the next end step it returns under its
/// owner's control with a +1/+1 counter.
#[test]
fn mccoy_returns_the_protected_creature_at_the_next_end_step() {
    let (mut runner, mccoy, ally, _) = mccoy_board();
    cast_from_hand(&mut runner, mccoy);
    resolve_stack(&mut runner, Some(1), Some(ally));
    assert_eq!(runner.state().objects[&mccoy].zone, Zone::Battlefield);

    kill(&mut runner, ally);
    let in_graveyard = runner
        .state()
        .graveyard_of(P0)
        .iter()
        .copied()
        .find(|id| runner.state().objects[id].name == "Grizzly Bears")
        .expect("the bear is in the graveyard");

    to_end_step(&mut runner);
    resolve_stack(&mut runner, None, None);
    let returned = runner
        .state()
        .battlefield
        .iter()
        .copied()
        .find(|id| {
            let object = &runner.state().objects[id];
            object.name == "Grizzly Bears" && object.owner == P0
        })
        .expect("the bear came back");
    assert_eq!(runner.state().objects[&returned].controller, P0);
    assert_eq!(
        runner.state().objects[&returned]
            .counters
            .get(&CounterType::Plus1Plus1)
            .copied(),
        Some(1)
    );
    assert_ne!(runner.state().objects[&in_graveyard].zone, Zone::Graveyard);
}

/// An opponent's creature returns under its owner's control.
#[test]
fn mccoy_returns_an_opponents_creature_to_its_owner() {
    let (mut runner, mccoy, _, foe) = mccoy_board();
    cast_from_hand(&mut runner, mccoy);
    resolve_stack(&mut runner, Some(1), Some(foe));
    kill(&mut runner, foe);
    to_end_step(&mut runner);
    resolve_stack(&mut runner, None, None);
    let returned = runner
        .state()
        .battlefield
        .iter()
        .copied()
        .find(|id| {
            let object = &runner.state().objects[id];
            object.name == "Grizzly Bears" && object.owner == P1
        })
        .expect("the opponent's bear came back");
    assert_eq!(runner.state().objects[&returned].controller, P1);
    assert_eq!(
        runner.state().objects[&returned]
            .counters
            .get(&CounterType::Plus1Plus1)
            .copied(),
        Some(1)
    );
}

/// A creature that does not die this turn is not returned, and nothing comes
/// back when the watched creature was never put into a graveyard.
#[test]
fn mccoy_without_a_death_returns_nothing() {
    let (mut runner, mccoy, ally, _) = mccoy_board();
    cast_from_hand(&mut runner, mccoy);
    resolve_stack(&mut runner, Some(1), Some(ally));
    to_end_step(&mut runner);
    resolve_stack(&mut runner, None, None);
    assert_eq!(runner.state().objects[&ally].zone, Zone::Battlefield);
    assert!(runner.state().objects[&ally]
        .counters
        .get(&CounterType::Plus1Plus1)
        .is_none());
}

/// Only the protected creature is watched: another creature dying returns
/// nothing.
#[test]
fn mccoy_ignores_other_deaths() {
    let (mut runner, mccoy, ally, foe) = mccoy_board();
    cast_from_hand(&mut runner, mccoy);
    resolve_stack(&mut runner, Some(1), Some(ally));
    kill(&mut runner, foe);
    to_end_step(&mut runner);
    resolve_stack(&mut runner, None, None);
    assert_eq!(runner.state().objects[&ally].zone, Zone::Battlefield);
    assert!(!runner
        .state()
        .battlefield
        .iter()
        .any(|id| runner.state().objects[id].owner == P1));
}

// ---------------------------------------------------------------------------
// Dragonhawk, Fate's Tempest
// ---------------------------------------------------------------------------

/// Cast Dragonhawk with `big` other 4-power creatures already out, so the
/// enter trigger exiles `big + 1` cards. Returns the exiled cards.
fn dragonhawk_enters(big: usize) -> (GameRunner, Vec<ObjectId>) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let hawk = scenario.add_real_card(P0, "Dragonhawk, Fate's Tempest", Zone::Hand, db);
    for i in 0..big {
        scenario.add_creature(P0, &format!("Brute {i}"), 4, 4);
    }
    let library: Vec<ObjectId> = (0..5)
        .map(|_| scenario.add_real_card(P0, "Mountain", Zone::Library, db))
        .collect();
    let mut runner = scenario.build();
    add_mana(
        &mut runner,
        &[
            ManaType::Red,
            ManaType::Red,
            ManaType::Colorless,
            ManaType::Colorless,
            ManaType::Colorless,
        ],
    );
    cast_from_hand(&mut runner, hawk);
    resolve_stack(&mut runner, None, None);
    let exiled: Vec<ObjectId> = library
        .into_iter()
        .filter(|id| runner.state().objects[id].zone == Zone::Exile)
        .collect();
    assert_eq!(exiled.len(), big + 1, "X counts Dragonhawk and the brutes");
    (runner, exiled)
}

fn opponent_life_after_end_step(runner: &mut GameRunner) -> i32 {
    to_end_step(runner);
    resolve_stack(runner, None, None);
    runner.life(P1)
}

/// Two exiled cards still exiled deal 4; playing one of them leaves 2.
#[test]
fn dragonhawk_counts_cards_still_exiled() {
    let (mut runner, exiled) = dragonhawk_enters(1);
    let start = runner.life(P1);
    assert_eq!(opponent_life_after_end_step(&mut runner), start - 4);

    let (mut runner, exiled_two) = dragonhawk_enters(1);
    let land = exiled_two[0];
    let card_id = runner.state().objects[&land].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: land,
            card_id,
        })
        .expect("an exiled land can be played");
    assert_eq!(runner.state().objects[&land].zone, Zone::Battlefield);
    assert_eq!(opponent_life_after_end_step(&mut runner), start - 2);
    let _ = exiled;
}

/// One exiled card deals 2; none left deals 0.
#[test]
fn dragonhawk_with_one_card_and_with_none_left() {
    let (mut runner, _) = dragonhawk_enters(0);
    let start = runner.life(P1);
    assert_eq!(opponent_life_after_end_step(&mut runner), start - 2);

    let (mut runner, exiled) = dragonhawk_enters(0);
    let land = exiled[0];
    let card_id = runner.state().objects[&land].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: land,
            card_id,
        })
        .expect("an exiled land can be played");
    assert_eq!(opponent_life_after_end_step(&mut runner), start);
}

// ---------------------------------------------------------------------------
// Overlord of the Hauntwoods
// ---------------------------------------------------------------------------

/// Everywhere is a tapped colorless land token with all five basic land types.
#[test]
fn overlord_makes_everywhere_with_every_basic_land_type() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let overlord = scenario.add_real_card(P0, "Overlord of the Hauntwoods", Zone::Hand, db);
    let mut runner = scenario.build();
    add_mana(
        &mut runner,
        &[
            ManaType::Green,
            ManaType::Green,
            ManaType::Colorless,
            ManaType::Colorless,
            ManaType::Colorless,
        ],
    );
    cast_from_hand(&mut runner, overlord);
    for _ in 0..10 {
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => break,
            WaitingFor::Priority { .. } => {
                runner.act(GameAction::PassPriority).expect("pass");
            }
            // Cast it for its mana cost, not impending.
            WaitingFor::AlternativeCastChoice { .. } => {
                runner
                    .act(GameAction::ChooseAlternativeCast {
                        choice: AlternativeCastDecision::Normal,
                    })
                    .expect("decline impending");
            }
            other => panic!("unexpected prompt {other:?}"),
        }
    }
    let everywhere = runner
        .state()
        .battlefield
        .iter()
        .copied()
        .find(|id| runner.state().objects[id].name == "Everywhere")
        .expect("Everywhere was created");
    let token = &runner.state().objects[&everywhere];
    assert!(token.is_token && token.tapped);
    for basic in ["Plains", "Island", "Swamp", "Mountain", "Forest"] {
        assert!(
            token.card_types.subtypes.iter().any(|s| s == basic),
            "Everywhere is a {basic}: {:?}",
            token.card_types.subtypes
        );
    }
}

// ---------------------------------------------------------------------------
// Oscorp Industries
// ---------------------------------------------------------------------------

/// Oscorp Industries in P0's graveyard; `discarded` marks it discarded this
/// turn.
fn oscorp_in_graveyard(discarded: bool) -> (GameRunner, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let oscorp = scenario.add_real_card(P0, "Oscorp Industries", Zone::Graveyard, db);
    let mut runner = scenario.build();
    if discarded {
        let turn = runner.state().turn_number;
        runner
            .state_mut()
            .objects
            .get_mut(&oscorp)
            .unwrap()
            .discarded_turn = Some(turn);
    }
    (runner, oscorp)
}

fn play_land(runner: &mut GameRunner, land: ObjectId) -> bool {
    let card_id = runner.state().objects[&land].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: land,
            card_id,
        })
        .is_ok()
}

/// CR 702.187c: discarded this turn, it can be played from the graveyard. It
/// enters tapped and its controller loses 2 life.
#[test]
fn oscorp_plays_from_graveyard_after_a_discard() {
    let (mut runner, oscorp) = oscorp_in_graveyard(true);
    let life = runner.life(P0);
    assert!(
        play_land(&mut runner, oscorp),
        "the discarded land is playable"
    );
    resolve_stack(&mut runner, None, None);
    let land = &runner.state().objects[&oscorp];
    assert_eq!(land.zone, Zone::Battlefield);
    assert!(land.tapped);
    assert_eq!(runner.life(P0), life - 2);
    assert_eq!(runner.state().players[0].lands_played_this_turn, 1);
}

/// Not discarded this turn (milled, or discarded earlier): no play.
#[test]
fn oscorp_without_a_discard_this_turn_stays_in_the_graveyard() {
    let (mut runner, oscorp) = oscorp_in_graveyard(false);
    assert!(!play_land(&mut runner, oscorp));
    assert_eq!(runner.state().objects[&oscorp].zone, Zone::Graveyard);

    let (mut runner, oscorp) = oscorp_in_graveyard(false);
    let last_turn = runner.state().turn_number.saturating_sub(1);
    runner
        .state_mut()
        .objects
        .get_mut(&oscorp)
        .unwrap()
        .discarded_turn = Some(last_turn);
    assert!(!play_land(&mut runner, oscorp));
}

/// The land drop still applies.
#[test]
fn oscorp_needs_an_unused_land_drop() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let oscorp = scenario.add_real_card(P0, "Oscorp Industries", Zone::Graveyard, db);
    let mountain = scenario.add_real_card(P0, "Mountain", Zone::Hand, db);
    let mut runner = scenario.build();
    let turn = runner.state().turn_number;
    runner
        .state_mut()
        .objects
        .get_mut(&oscorp)
        .unwrap()
        .discarded_turn = Some(turn);
    assert!(play_land(&mut runner, mountain), "the land drop is used");
    assert!(!play_land(&mut runner, oscorp));
    assert_eq!(runner.state().objects[&oscorp].zone, Zone::Graveyard);
}

/// Played from hand it costs no life.
#[test]
fn oscorp_from_hand_costs_no_life() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let oscorp = scenario.add_real_card(P0, "Oscorp Industries", Zone::Hand, db);
    let mut runner = scenario.build();
    let life = runner.life(P0);
    assert!(play_land(&mut runner, oscorp));
    resolve_stack(&mut runner, None, None);
    assert_eq!(runner.state().objects[&oscorp].zone, Zone::Battlefield);
    assert_eq!(runner.life(P0), life);
}
