//! CR 614.12: whether a permanent's own "enters tapped", "as this enters" and "enters
//! with" abilities apply is judged on the permanent as it would exist on the battlefield,
//! with the continuous effects that already exist. Blood Moon (CR 305.7) and Humility
//! (CR 613.1f) take those abilities away, so the permanent enters without them.

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::card_type::CoreType;
use engine::types::counter::CounterType;
use engine::types::game_state::WaitingFor;
use engine::types::identifiers::ObjectId;
use engine::types::mana::ManaCost;
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const BLOOD_MOON: &str = "Nonbasic lands are Mountains.";
const HARBINGER_OF_THE_SEAS: &str = "Nonbasic lands are Islands.";
const HUMILITY: &str = "All creatures lose all abilities and have base power and toughness 1/1.";
const ROOT_MAZE: &str = "Artifacts and lands enter tapped.";
const BOJUKA_BOG: &str =
    "This land enters tapped.\nWhen this land enters, exile target player's graveyard.\n{T}: Add {B}.";
const STEAM_VENTS: &str =
    "({T}: Add {U} or {R}.)\nAs this land enters, you may pay 2 life. If you don't, it enters tapped.";
const BLACKCLEAVE_CLIFFS: &str =
    "This land enters tapped unless you control two or fewer other lands.\n{T}: Add {B} or {R}.";

/// P0 plays a land with `text` while P1 controls enchantments with `resident` texts.
/// P0 already has three other lands, so a "two or fewer" land would enter tapped.
fn play_land(text: &str, resident: &[&str]) -> (GameRunner, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    for (index, oracle) in resident.iter().enumerate() {
        scenario.add_enchantment_from_oracle(P1, &format!("Resident {index}"), oracle);
    }
    for _ in 0..3 {
        scenario.add_basic_land(P0, engine::types::mana::ManaColor::Green);
    }
    let land = scenario
        .add_land_to_hand(P0, "Test Land")
        .from_oracle_text(text)
        .id();
    let mut runner = scenario.build();
    let card_id = runner.state().objects[&land].card_id;
    runner
        .act(GameAction::PlayLand {
            object_id: land,
            card_id,
        })
        .expect("P0 plays the land");
    (runner, land)
}

fn at_priority(runner: &GameRunner) -> bool {
    matches!(runner.state().waiting_for, WaitingFor::Priority { player } if player == P0)
        && runner.state().stack.is_empty()
}

#[test]
fn nonbasic_land_under_a_land_type_effect_enters_untapped_without_a_prompt() {
    for text in [BOJUKA_BOG, STEAM_VENTS, BLACKCLEAVE_CLIFFS] {
        for (moon, subtype) in [(BLOOD_MOON, "Mountain"), (HARBINGER_OF_THE_SEAS, "Island")] {
            let (runner, land) = play_land(text, &[moon]);
            let object = &runner.state().objects[&land];
            assert_eq!(object.zone, Zone::Battlefield, "{text}");
            assert_eq!(object.card_types.subtypes, vec![subtype.to_string()]);
            assert!(!object.tapped, "enters untapped under {moon}: {text}");
            assert!(
                at_priority(&runner),
                "no choice and no trigger: {:?}",
                runner.state().waiting_for
            );
            assert_eq!(runner.life(P0), 20);
        }

        // Reach guard: the same land without the effect uses its own entry ability.
        let (runner, land) = play_land(text, &[]);
        assert!(
            runner.state().objects[&land].zone != Zone::Battlefield
                || runner.state().objects[&land].tapped,
            "its own entry ability applies: {text}"
        );
    }
}

/// CR 614.12: the effect removes only the entrant's own abilities. Another permanent's
/// "enters tapped" still applies to it.
#[test]
fn another_permanents_enters_tapped_still_applies() {
    let (runner, land) = play_land(STEAM_VENTS, &[BLOOD_MOON, ROOT_MAZE]);
    assert!(runner.state().objects[&land].tapped);
    assert!(at_priority(&runner));
}

/// The effect has to reach the entrant: a creature-only one leaves a land's ability alone.
#[test]
fn an_effect_that_does_not_reach_the_entrant_changes_nothing() {
    let (runner, land) = play_land(BOJUKA_BOG, &[HUMILITY]);
    assert!(runner.state().objects[&land].tapped);
}

#[test]
fn creature_under_humility_enters_without_its_counters() {
    for (resident, counters) in [(None, 2), (Some(BLOOD_MOON), 2), (Some(HUMILITY), 0)] {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        if let Some(oracle) = resident {
            scenario.add_enchantment_from_oracle(P1, "Resident", oracle);
        }
        let creature = scenario
            .add_creature_to_hand_from_oracle(
                P0,
                "Test Creature",
                1,
                1,
                "This creature enters with two +1/+1 counters on it.",
            )
            .with_mana_cost(ManaCost::zero())
            .id();
        let mut runner = scenario.build();
        runner.cast(creature).resolve();
        let object = &runner.state().objects[&creature];
        assert_eq!(object.zone, Zone::Battlefield);
        assert_eq!(
            object
                .counters
                .get(&CounterType::Plus1Plus1)
                .copied()
                .unwrap_or(0),
            counters,
            "under {resident:?}"
        );
    }
}

/// CR 707.2 + CR 614.12: a permanent entering as a copy still makes its copy choice; the
/// ability-removing effect on the board does not reach it before it is a creature.
#[test]
fn a_land_type_effect_leaves_an_enter_as_a_copy_choice_alone() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario.add_enchantment_from_oracle(P1, "Blood Moon", BLOOD_MOON);
    scenario.add_creature(P1, "Bear", 2, 2);
    let clone = scenario
        .add_creature_to_hand_from_oracle(
            P0,
            "Clone",
            0,
            0,
            "You may have this creature enter as a copy of any creature on the battlefield.",
        )
        .with_mana_cost(ManaCost::zero())
        .id();
    let mut runner = scenario.build();
    runner.cast(clone).resolve();
    assert!(
        !at_priority(&runner),
        "the copy choice is offered: {:?}",
        runner.state().waiting_for
    );
}

/// CR 714.3a + CR 305.7: a Saga's lore counter comes from an intrinsic ability, not from
/// its rules text, so Urza's Saga still enters with one under Blood Moon. "Lose all
/// abilities" takes an intrinsic ability too.
#[test]
fn urzas_saga_keeps_its_lore_counter_unless_it_loses_all_abilities() {
    let db = shared_card_db().expect("card db");
    for (resident, lore) in [
        (None, 1),
        (Some(BLOOD_MOON), 1),
        (Some("All lands lose all abilities except mana abilities."), 0),
    ] {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        if let Some(oracle) = resident {
            scenario.add_enchantment_from_oracle(P1, "Resident", oracle);
        }
        let saga = scenario.add_real_card(P0, "Urza's Saga", Zone::Hand, db);
        let mut runner = scenario.build();
        let card_id = runner.state().objects[&saga].card_id;
        runner
            .act(GameAction::PlayLand {
                object_id: saga,
                card_id,
            })
            .expect("P0 plays Urza's Saga");
        let object = &runner.state().objects[&saga];
        assert!(object.card_types.core_types.contains(&CoreType::Land));
        assert_eq!(
            object.counters.get(&CounterType::Lore).copied().unwrap_or(0),
            lore,
            "under {resident:?}"
        );
    }
}
