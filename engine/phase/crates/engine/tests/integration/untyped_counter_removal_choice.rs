//! Audit B-09: "remove a counter from [object]" names no kind, so the
//! controller chooses which kind to remove when the object has more than one
//! (Leatherhead, Swamp Stalker: "you may remove a counter from her. When you
//! do, …" with a +1/+1 and a hexproof counter on her). CR 608.2d.

use engine::game::scenario::{GameScenario, P0};
use engine::types::actions::GameAction;
use engine::types::counter::CounterType;
use engine::types::game_state::{CounterRemoveChoice, WaitingFor};
use engine::types::mana::ManaCost;
use engine::types::phase::Phase;

fn charge() -> CounterType {
    CounterType::Generic("charge".to_string())
}

fn count(
    runner: &engine::game::scenario::GameRunner,
    id: engine::types::identifiers::ObjectId,
    ct: &CounterType,
) -> u32 {
    runner.state().objects[&id]
        .counters
        .get(ct)
        .copied()
        .unwrap_or(0)
}

#[test]
fn remove_a_counter_asks_which_kind_when_there_are_two() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let bear = scenario.add_creature(P0, "Bear", 2, 2).id();
    scenario.with_counter(bear, CounterType::Plus1Plus1, 1);
    scenario.with_counter(bear, charge(), 1);
    let spell = scenario
        .add_spell_to_hand_from_oracle(
            P0,
            "Shed",
            false,
            "Remove a counter from target creature you control.",
        )
        .with_mana_cost(ManaCost::zero())
        .id();
    let mut runner = scenario.build();

    let outcome = runner.cast(spell).target_object(bear).resolve();
    let WaitingFor::RemoveCountersChoice {
        player,
        source_id,
        available,
        max_total,
        exact,
        ..
    } = outcome.final_waiting_for().clone()
    else {
        panic!(
            "expected a kind choice, got {:?}",
            outcome.final_waiting_for()
        );
    };
    assert_eq!((player, source_id), (P0, bear));
    assert_eq!(available.len(), 2);
    assert_eq!(max_total, Some(1));
    assert!(exact);

    // Removing none, or two, is not "remove a counter".
    assert!(runner
        .act(GameAction::ChooseCountersToRemove { selections: vec![] })
        .is_err());
    runner
        .act(GameAction::ChooseCountersToRemove {
            selections: vec![CounterRemoveChoice {
                counter_type: CounterType::Plus1Plus1,
                count: 1,
            }],
        })
        .expect("remove the +1/+1 counter");
    runner.advance_until_stack_empty();

    assert_eq!(count(&runner, bear, &CounterType::Plus1Plus1), 0);
    assert_eq!(
        count(&runner, bear, &charge()),
        1,
        "the charge counter stays"
    );
}

#[test]
fn remove_a_counter_with_one_kind_does_not_ask() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let bear = scenario.add_creature(P0, "Bear", 2, 2).id();
    scenario.with_counter(bear, charge(), 2);
    let spell = scenario
        .add_spell_to_hand_from_oracle(
            P0,
            "Shed",
            false,
            "Remove a counter from target creature you control.",
        )
        .with_mana_cost(ManaCost::zero())
        .id();
    let mut runner = scenario.build();

    runner.cast(spell).target_object(bear).resolve();
    assert_eq!(count(&runner, bear, &charge()), 1);
}

#[test]
fn optional_removal_with_a_reflexive_rider_fires_after_the_choice() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let bear = scenario.add_creature(P0, "Bear", 2, 2).id();
    scenario.with_counter(bear, CounterType::Plus1Plus1, 1);
    scenario.with_counter(bear, charge(), 1);
    let spell = scenario
        .add_spell_to_hand_from_oracle(
            P0,
            "Shed for Life",
            false,
            "You may remove a counter from target creature you control. When you do, you gain 3 life.",
        )
        .with_mana_cost(ManaCost::zero())
        .id();
    let mut runner = scenario.build();
    let life_before = runner.state().players[0].life;

    let outcome = runner
        .cast(spell)
        .target_object(bear)
        .accept_optional()
        .resolve();
    assert!(
        matches!(
            outcome.final_waiting_for(),
            WaitingFor::RemoveCountersChoice { exact: true, .. }
        ),
        "expected the kind choice, got {:?}",
        outcome.final_waiting_for()
    );
    runner
        .act(GameAction::ChooseCountersToRemove {
            selections: vec![CounterRemoveChoice {
                counter_type: charge(),
                count: 1,
            }],
        })
        .expect("remove the charge counter");
    runner.advance_until_stack_empty();

    assert_eq!(count(&runner, bear, &charge()), 0);
    assert_eq!(count(&runner, bear, &CounterType::Plus1Plus1), 1);
    assert_eq!(
        runner.state().players[0].life,
        life_before + 3,
        "the reflexive rider fired"
    );
}
