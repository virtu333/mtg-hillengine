//! Modern gauntlet cards that run through engine rules changed for Standard:
//! warp exile and cast permission (Pinnacle Emissary), delayed end-step
//! triggers (Teferi, Hero of Dominaria; Voice of Victory's mobilize), exact
//! counter removal (Moonshadow; The Filigree Sylex's oil counters from among
//! permanents) and a revealed-keep dig (Monumental Henge).

use engine::ai_support::legal_actions;
use engine::game::combat::AttackTarget;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::{CastingPermission, TargetRef};
use engine::types::actions::{AlternativeCastDecision, GameAction};
use engine::types::counter::CounterType;
use engine::types::game_state::{CastPaymentMode, CounterCostChoice, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

/// How `drive` answers the prompts a cast or activation raises.
#[derive(Default)]
struct Answers {
    targets: Vec<TargetRef>,
    picks: Vec<ObjectId>,
}

/// Answer prompts until the stack is empty with P0 holding priority.
fn drive(runner: &mut GameRunner, answers: &Answers) {
    for _ in 0..80 {
        let action = match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return,
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::ManaPayment { .. } => GameAction::PassPriority,
            WaitingFor::TargetSelection { .. } | WaitingFor::TriggerTargetSelection { .. } => {
                GameAction::SelectTargets {
                    targets: answers.targets.clone(),
                }
            }
            WaitingFor::AlternativeCastChoice { .. } => GameAction::ChooseAlternativeCast {
                choice: AlternativeCastDecision::Alternative,
            },
            WaitingFor::DigChoice { .. } => GameAction::SelectCards {
                cards: answers.picks.clone(),
            },
            WaitingFor::PayCost { choices, count, .. } => GameAction::SelectCards {
                cards: choices.into_iter().take(count).collect(),
            },
            WaitingFor::DeclareAttackers { .. } => GameAction::DeclareAttackers {
                attacks: vec![],
                bands: vec![],
            },
            other => panic!("unexpected prompt {other:?}"),
        };
        runner
            .act(action.clone())
            .unwrap_or_else(|error| panic!("{action:?} refused: {error:?}"));
    }
    panic!("the stack never emptied");
}

fn cast(runner: &mut GameRunner, spell: ObjectId) {
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("castable");
}

fn activate(runner: &mut GameRunner, source: ObjectId, ability_index: usize) {
    runner
        .act(GameAction::ActivateAbility {
            source_id: source,
            ability_index,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("activatable");
}

/// Advance to P0's end step and resolve its triggers.
fn through_end_step(runner: &mut GameRunner, answers: &Answers) {
    // From combat, pass through blocks and damage first.
    for _ in 0..30 {
        if !matches!(
            runner.state().phase,
            Phase::DeclareAttackers | Phase::DeclareBlockers | Phase::CombatDamage | Phase::EndCombat
        ) {
            break;
        }
        let action = match runner.state().waiting_for {
            WaitingFor::DeclareBlockers { .. } => GameAction::DeclareBlockers {
                assignments: vec![],
            },
            _ => GameAction::PassPriority,
        };
        runner.act(action).expect("combat passes");
    }
    for _ in 0..8 {
        runner.advance_to_end_step();
        if runner.state().phase == Phase::End {
            break;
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
    assert_eq!(runner.state().phase, Phase::End);
    drive(runner, answers);
}

fn counters(runner: &GameRunner, object: ObjectId, kind: CounterType) -> u32 {
    runner.state().objects[&object]
        .counters
        .get(&kind)
        .copied()
        .unwrap_or(0)
}

/// Warp from the hand for {U/R}: exiled at the next end step with a
/// later-turn cast permission (CR 702.185).
#[test]
fn pinnacle_emissary_warps_and_is_exiled_at_end_step() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let emissary = scenario.add_real_card(P0, "Pinnacle Emissary", Zone::Hand, db);
    scenario.add_real_card(P0, "Island", Zone::Battlefield, db);
    let mut runner = scenario.build();
    cast(&mut runner, emissary);
    drive(&mut runner, &Answers::default());
    assert_eq!(runner.state().objects[&emissary].zone, Zone::Battlefield);

    through_end_step(&mut runner, &Answers::default());
    assert_eq!(runner.state().objects[&emissary].zone, Zone::Exile);
    assert!(
        runner.state().objects[&emissary]
            .casting_permissions
            .iter()
            .any(|p| matches!(p, CastingPermission::WarpExile { .. })),
        "a warped card may be cast from exile on a later turn"
    );
}

/// Teferi's +1 draws now and untaps two lands at the next end step.
#[test]
fn teferi_plus_one_untaps_two_lands_at_end_step() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let teferi = scenario.add_real_card(P0, "Teferi, Hero of Dominaria", Zone::Battlefield, db);
    let lands: Vec<ObjectId> = (0..3)
        .map(|_| scenario.add_real_card(P0, "Island", Zone::Battlefield, db))
        .collect();
    scenario.add_real_card(P0, "Plains", Zone::Library, db);
    let mut runner = scenario.build();
    runner
        .state_mut()
        .objects
        .get_mut(&teferi)
        .unwrap()
        .counters
        .insert(CounterType::Loyalty, 4);
    for land in &lands {
        runner.state_mut().objects.get_mut(land).unwrap().tapped = true;
    }
    let hand_before = runner.state().players[0].hand.len();
    activate(&mut runner, teferi, 0);
    drive(&mut runner, &Answers::default());
    assert_eq!(runner.state().players[0].hand.len(), hand_before + 1, "drew a card");
    assert_eq!(counters(&runner, teferi, CounterType::Loyalty), 5);
    assert!(lands.iter().all(|land| runner.state().objects[land].tapped));

    let untap = Answers {
        targets: lands[..2].iter().map(|id| TargetRef::Object(*id)).collect(),
        ..Answers::default()
    };
    through_end_step(&mut runner, &untap);
    assert!(!runner.state().objects[&lands[0]].tapped);
    assert!(!runner.state().objects[&lands[1]].tapped);
    assert!(runner.state().objects[&lands[2]].tapped, "only two lands untap");
}

/// Mobilize 2: two tapped, attacking Warriors, sacrificed at the next end step.
#[test]
fn voice_of_victory_mobilize_tokens_are_sacrificed_at_end_step() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let voice = scenario.add_real_card(P0, "Voice of Victory", Zone::Battlefield, db);
    let mut runner = scenario.build();
    runner
        .state_mut()
        .objects
        .get_mut(&voice)
        .unwrap()
        .summoning_sick = false;
    runner.advance_to_combat();
    runner
        .declare_attackers(&[(voice, AttackTarget::Player(P1))])
        .expect("Voice attacks");
    drive(&mut runner, &Answers::default());
    let warriors = |runner: &GameRunner| -> Vec<ObjectId> {
        runner
            .state()
            .battlefield
            .iter()
            .copied()
            .filter(|id| runner.state().objects[id].name.contains("Warrior"))
            .collect()
    };
    let tokens = warriors(&runner);
    assert_eq!(tokens.len(), 2, "mobilize 2");
    assert!(tokens.iter().all(|id| runner.state().objects[id].tapped));

    through_end_step(&mut runner, &Answers::default());
    assert!(warriors(&runner).is_empty(), "sacrificed at the end step");
    assert_eq!(runner.state().objects[&voice].zone, Zone::Battlefield);
}

/// Moonshadow loses exactly one -1/-1 counter when a permanent card reaches
/// the graveyard; the Bolt, not a permanent card, removes none.
#[test]
fn moonshadow_removes_one_counter_per_event() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let moonshadow = scenario.add_real_card(P0, "Moonshadow", Zone::Hand, db);
    scenario.add_real_card(P0, "Swamp", Zone::Battlefield, db);
    let bolt = scenario.add_real_card(P0, "Lightning Bolt", Zone::Hand, db);
    scenario.add_real_card(P0, "Mountain", Zone::Battlefield, db);
    let bears = scenario.add_real_card(P0, "Grizzly Bears", Zone::Battlefield, db);
    let mut runner = scenario.build();
    cast(&mut runner, moonshadow);
    drive(&mut runner, &Answers::default());
    assert_eq!(counters(&runner, moonshadow, CounterType::Minus1Minus1), 6);

    cast(&mut runner, bolt);
    drive(
        &mut runner,
        &Answers {
            targets: vec![TargetRef::Object(bears)],
            ..Answers::default()
        },
    );
    assert_eq!(runner.state().objects[&bears].zone, Zone::Graveyard);
    assert_eq!(
        counters(&runner, moonshadow, CounterType::Minus1Minus1),
        5,
        "one permanent card (the Bears) removes one counter; the Bolt is not a permanent card"
    );
}

/// The Filigree Sylex's third ability removes exactly ten oil counters from
/// among permanents P0 controls, then deals 10 damage.
#[test]
fn filigree_sylex_removes_ten_oil_counters_from_among_permanents() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let sylex = scenario.add_real_card(P0, "The Filigree Sylex", Zone::Battlefield, db);
    let other = scenario.add_real_card(P0, "The Filigree Sylex", Zone::Battlefield, db);
    let mut runner = scenario.build();
    let oil = CounterType::Generic("oil".to_string());
    for (id, count) in [(sylex, 6), (other, 5)] {
        runner
            .state_mut()
            .objects
            .get_mut(&id)
            .unwrap()
            .counters
            .insert(oil.clone(), count);
    }
    activate(&mut runner, sylex, 2);
    // CR 602.2b + CR 601.2c: the target first, then the costs.
    runner
        .act(GameAction::SelectTargets {
            targets: vec![TargetRef::Player(P1)],
        })
        .expect("target the opponent");
    // CR 118.3: P0 chooses how many counters each permanent gives: 6 + 4.
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::PayCost { .. }),
        "the oil counters are chosen: {:?}",
        runner.state().waiting_for
    );
    runner
        .act(GameAction::ChooseRemoveCounterCostDistribution {
            distribution: vec![
                CounterCostChoice {
                    object_id: sylex,
                    counter_type: oil.clone(),
                    count: 6,
                },
                CounterCostChoice {
                    object_id: other,
                    counter_type: oil.clone(),
                    count: 4,
                },
            ],
        })
        .expect("ten counters from among two permanents");
    drive(
        &mut runner,
        &Answers {
            targets: vec![TargetRef::Player(P1)],
            ..Answers::default()
        },
    );
    assert_eq!(runner.life(P1), 10, "10 damage to the opponent");
    assert_eq!(runner.state().objects[&sylex].zone, Zone::Graveyard);
    let left = if runner.state().objects[&other].zone == Zone::Battlefield {
        counters(&runner, other, oil.clone())
    } else {
        0
    };
    assert_eq!(left, 1, "exactly ten of the eleven oil counters were removed");
}

/// Monumental Henge keeps a historic card, revealed, and bottoms the rest.
#[test]
fn monumental_henge_keeps_a_historic_card() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let henge = scenario.add_real_card(P0, "Monumental Henge", Zone::Battlefield, db);
    for _ in 0..4 {
        scenario.add_real_card(P0, "Plains", Zone::Battlefield, db);
    }
    let top: Vec<ObjectId> = ["Ornithopter", "Grizzly Bears", "Opt", "Island", "Lightning Bolt"]
        .iter()
        .map(|name| scenario.add_real_card(P0, name, Zone::Library, db))
        .collect();
    let deep = scenario.add_real_card(P0, "Swamp", Zone::Library, db);
    let mut runner = scenario.build();
    let mut library = top.clone();
    library.push(deep);
    runner.state_mut().players[0].library = library.into();
    runner
        .state_mut()
        .objects
        .get_mut(&henge)
        .unwrap()
        .tapped = false;

    activate(&mut runner, henge, 1);
    for _ in 0..4 {
        if matches!(runner.state().waiting_for, WaitingFor::DigChoice { .. }) {
            break;
        }
        runner.act(GameAction::PassPriority).expect("pass");
    }
    let WaitingFor::DigChoice { selectable_cards, .. } = &runner.state().waiting_for else {
        panic!("the Henge looks at five: {:?}", runner.state().waiting_for);
    };
    assert_eq!(selectable_cards, &vec![top[0]], "only the artifact is historic");
    drive(
        &mut runner,
        &Answers {
            picks: vec![top[0]],
            ..Answers::default()
        },
    );
    assert_eq!(runner.state().objects[&top[0]].zone, Zone::Hand);
    let library: Vec<ObjectId> = runner.state().players[0].library.iter().copied().collect();
    assert_eq!(library[0], deep);
    let mut bottom = library[1..].to_vec();
    bottom.sort();
    let mut rest = top[1..].to_vec();
    rest.sort();
    assert_eq!(bottom, rest);
}

/// Voice of Victory: P1 can't cast spells during P0's turn, even with
/// priority over P0's spell.
#[test]
fn voice_of_victory_stops_opponent_spells_on_your_turn() {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_real_card(P0, "Voice of Victory", Zone::Battlefield, db);
    let opt = scenario.add_real_card(P0, "Opt", Zone::Hand, db);
    scenario.add_real_card(P0, "Island", Zone::Battlefield, db);
    scenario.add_real_card(P0, "Island", Zone::Library, db);
    let bolt = scenario.add_real_card(P1, "Lightning Bolt", Zone::Hand, db);
    scenario.add_real_card(P1, "Mountain", Zone::Battlefield, db);
    let mut runner = scenario.build();
    cast(&mut runner, opt);
    runner.act(GameAction::PassPriority).expect("P0 passes");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P1),
        "P1 has priority over Opt: {:?}",
        runner.state().waiting_for
    );
    assert!(
        !legal_actions(runner.state()).iter().any(
            |action| matches!(action, GameAction::CastSpell { object_id, .. } if *object_id == bolt)
        ),
        "P1 can't cast spells during P0's turn"
    );
}
