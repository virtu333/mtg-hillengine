//! Dominion Saboteur: "You may have this creature enter as a copy of any
//! artifact or creature on the battlefield, except it isn't legendary. If you
//! do, it enters with additional counters on it equal to the same number and
//! kinds of counters the copied permanent has on it."
//!
//! CR 707.9a + CR 707.9b: the copy uses copiable values with the "isn't
//! legendary" exception. CR 122.6 + CR 614.1c: the counters are placed as it
//! enters, matching the copied permanent's counters kind by kind. Phase used to
//! reject the whole line, so Saboteur was a vanilla 3/3.

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::card_type::Supertype;
use engine::types::counter::CounterType;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

/// P0 holds Dominion Saboteur with {4}{U} floating; P1 controls `model`
/// carrying `counters`.
fn board(model: &str, counters: &[(CounterType, u32)]) -> (GameRunner, ObjectId, ObjectId) {
    let db = shared_card_db().expect("card data");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let saboteur = scenario.add_real_card(P0, "Dominion Saboteur", Zone::Hand, db);
    let model = scenario.add_real_card(P1, model, Zone::Battlefield, db);
    let mut runner = scenario.build();
    for (kind, count) in counters {
        runner
            .state_mut()
            .objects
            .get_mut(&model)
            .unwrap()
            .counters
            .insert(kind.clone(), *count);
    }
    let pool = &mut runner.state_mut().players[0].mana_pool;
    for mana in [
        ManaType::Blue,
        ManaType::Colorless,
        ManaType::Colorless,
        ManaType::Colorless,
        ManaType::Colorless,
    ] {
        pool.add(ManaUnit::new(mana, ObjectId(0), false, vec![]));
    }
    (runner, saboteur, model)
}

/// Cast Saboteur and let it resolve; `copy` picks the copied permanent, or
/// declines the copy when `None`.
fn cast(runner: &mut GameRunner, saboteur: ObjectId, copy: Option<ObjectId>) {
    let card_id = runner.state().objects[&saboteur].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: saboteur,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("the cast is accepted");
    for _ in 0..30 {
        let action = match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                GameAction::PassPriority
            }
            WaitingFor::ReplacementChoice { .. } => GameAction::ChooseReplacement {
                index: if copy.is_some() { 0 } else { 1 },
            },
            WaitingFor::OptionalEffectChoice { .. } => GameAction::DecideOptionalEffect {
                accept: copy.is_some(),
            },
            WaitingFor::CopyTargetChoice { valid_targets, .. } => {
                let target = copy.expect("a copy choice only after accepting");
                assert!(valid_targets.contains(&target), "{valid_targets:?}");
                GameAction::ChooseTarget {
                    target: Some(TargetRef::Object(target)),
                }
            }
            _ => return,
        };
        runner.act(action).expect("the prompt accepts this answer");
    }
    panic!("Saboteur never finished entering");
}

fn counters(runner: &GameRunner, id: ObjectId) -> Vec<(CounterType, u32)> {
    let mut list: Vec<_> = runner.state().objects[&id]
        .counters
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(kind, n)| (kind.clone(), *n))
        .collect();
    list.sort_by_key(|(kind, _)| format!("{kind:?}"));
    list
}

#[test]
fn copy_enters_with_the_copied_permanents_counters() {
    let (mut runner, saboteur, model) = board(
        "Grizzly Bears",
        &[(CounterType::Plus1Plus1, 2), (CounterType::Stun, 1)],
    );
    cast(&mut runner, saboteur, Some(model));

    let obj = &runner.state().objects[&saboteur];
    assert_eq!(obj.zone, Zone::Battlefield);
    assert_eq!(obj.name, "Grizzly Bears", "it entered as a copy");
    assert_eq!(
        counters(&runner, saboteur),
        counters(&runner, model),
        "same number and kinds of counters as the copied permanent"
    );
    assert_eq!((obj.power, obj.toughness), (Some(4), Some(4)));
    assert_eq!(
        counters(&runner, model).len(),
        2,
        "the copied permanent keeps its counters"
    );
}

#[test]
fn copying_a_legend_drops_legendary_and_a_permanent_without_counters_gives_none() {
    let (mut runner, saboteur, model) = board("Sheoldred, the Apocalypse", &[]);
    cast(&mut runner, saboteur, Some(model));

    let obj = &runner.state().objects[&saboteur];
    assert_eq!(obj.zone, Zone::Battlefield);
    assert_eq!(obj.name, "Sheoldred, the Apocalypse");
    assert!(
        !obj.card_types.supertypes.contains(&Supertype::Legendary),
        "except it isn't legendary"
    );
    assert!(counters(&runner, saboteur).is_empty());
    assert_eq!(
        runner.state().objects[&model].zone,
        Zone::Battlefield,
        "no legend rule: the original stays"
    );
}

#[test]
fn declining_the_copy_gives_a_plain_3_3_without_counters() {
    let (mut runner, saboteur, _model) = board("Grizzly Bears", &[(CounterType::Plus1Plus1, 2)]);
    cast(&mut runner, saboteur, None);

    let obj = &runner.state().objects[&saboteur];
    assert_eq!(obj.zone, Zone::Battlefield);
    assert_eq!(obj.name, "Dominion Saboteur");
    assert_eq!((obj.power, obj.toughness), (Some(3), Some(3)));
    assert!(counters(&runner, saboteur).is_empty());
}
