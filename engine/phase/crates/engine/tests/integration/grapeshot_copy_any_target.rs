//! CR 115.4 + CR 707.10c: the new target chosen for a copy of a damage spell with
//! "any target" comes from the same creature/player/planeswalker/battle domain
//! the spell itself was aimed with, never a land or a noncreature artifact.

use engine::game::scenario::{GameScenario, P0, P1};
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::game_state::WaitingFor;
use engine::types::mana::ManaColor;
use engine::types::phase::Phase;

const GRAPESHOT: &str = "Grapeshot deals 1 damage to any target.\nStorm (When you cast this spell, copy it for each spell cast before it this turn. You may choose new targets for the copies.)";

#[test]
fn a_storm_copy_of_grapeshot_is_offered_only_what_damage_can_target() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let land = scenario.add_basic_land(P0, ManaColor::Red);
    let artifact = scenario.add_artifact_from_oracle(P1, "Relic", "").id();
    let creature = scenario.add_creature(P1, "Grizzly Bears", 2, 2).id();
    let bolt = scenario.add_bolt_to_hand(P0);
    let grapeshot = scenario
        .add_spell_to_hand(P0, "Grapeshot", false)
        .from_oracle_text_with_keywords(&["Storm"], GRAPESHOT)
        .id();
    let mut runner = scenario.build();

    runner.cast(bolt).target_player(P1).resolve();
    runner.cast(grapeshot).target_player(P1).commit();
    for _ in 0..4 {
        if matches!(runner.state().waiting_for, WaitingFor::CopyRetarget { .. }) {
            break;
        }
        runner.act(GameAction::PassPriority).expect("resolve storm");
    }

    let WaitingFor::CopyRetarget { target_slots, .. } = &runner.state().waiting_for else {
        panic!(
            "storm's copy asks for its target: {:?}",
            runner.state().waiting_for
        );
    };
    let offered = &target_slots[0].legal_alternatives;
    assert!(offered.contains(&TargetRef::Object(creature)));
    assert!(offered.contains(&TargetRef::Player(P0)));
    for refused in [land, artifact] {
        assert!(
            !offered.contains(&TargetRef::Object(refused)),
            "damage can't target {}",
            runner.state().objects[&refused].name
        );
    }

    // The engine refuses the land too, and takes the creature.
    assert!(runner
        .act(GameAction::ChooseTarget {
            target: Some(TargetRef::Object(land)),
        })
        .is_err());
    runner
        .act(GameAction::ChooseTarget {
            target: Some(TargetRef::Object(creature)),
        })
        .expect("aim the copy at the creature");
    runner.advance_until_stack_empty();
    assert_eq!(runner.state().objects[&creature].damage_marked, 1);
    assert_eq!(runner.life(P1), 20 - 3 - 1);
}
