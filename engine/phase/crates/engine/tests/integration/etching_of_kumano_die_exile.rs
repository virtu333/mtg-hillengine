//! Etching of Kumano exiles creatures dealt damage by a source it controls.

use engine::game::combat::AttackTarget;
use engine::game::sba::check_state_based_actions;
use engine::game::scenario::{GameScenario, P0, P1};
use engine::parser::oracle::parse_oracle_text;
use engine::types::ability::{
    AbilityDefinition, AbilityKind, Effect, FilterProp, ReplacementCondition,
    ReplacementDefinition, TargetFilter, TargetRef,
};
use engine::types::actions::GameAction;
use engine::types::card_type::CoreType;
use engine::types::events::GameEvent;
use engine::types::game_state::{DamageRecord, WaitingFor};
use engine::types::phase::Phase;
use engine::types::replacements::ReplacementEvent;
use engine::types::zones::{EtbTapState, Zone};

const ETCHING: &str =
    "Haste\nIf a creature dealt damage this turn by a source you controlled would die, exile it instead.";

#[test]
fn etching_of_kumano_parses_a_graveyard_move_replacement() {
    let parsed = parse_oracle_text(
        ETCHING,
        "Etching of Kumano",
        &["Haste".into()],
        &["Enchantment".into(), "Creature".into()],
        &["Human".into(), "Shaman".into()],
    );
    assert_eq!(parsed.replacements.len(), 1);
    let replacement = &parsed.replacements[0];
    assert_eq!(replacement.event, ReplacementEvent::Moved);
    assert_eq!(replacement.destination_zone, Some(Zone::Graveyard));
    assert!(matches!(
        replacement.condition,
        Some(ReplacementCondition::DealtDamageThisTurnBySource { .. })
    ));
    assert!(matches!(
        &replacement.valid_card,
        Some(TargetFilter::Typed(filter)) if filter.properties.contains(&FilterProp::InZone {
            zone: Zone::Battlefield,
        })
    ));
    assert!(matches!(
        replacement.execute.as_ref().map(|execute| &*execute.effect),
        Some(Effect::ChangeZone {
            destination: Zone::Exile,
            ..
        })
    ));
}

#[test]
fn literal_self_destroy_replacement_remains_a_destroy_replacement() {
    let parsed = parse_oracle_text(
        "If Destroy Guard would be destroyed, exile it instead.",
        "Destroy Guard",
        &[],
        &["Creature".into()],
        &[],
    );
    assert_eq!(parsed.replacements.len(), 1);
    let replacement = &parsed.replacements[0];
    assert_eq!(replacement.event, ReplacementEvent::Destroy);
    assert_eq!(replacement.destination_zone, None);
    assert!(matches!(
        replacement.execute.as_ref().map(|execute| &*execute.effect),
        Some(Effect::ChangeZone {
            destination: Zone::Exile,
            ..
        })
    ));
}

#[test]
fn etching_of_kumano_exiles_a_creature_it_kills_in_combat() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let attacker = scenario.add_creature(P0, "Target Attacker", 1, 2).id();
    let etching = scenario
        .add_creature_from_oracle(P1, "Etching of Kumano", 2, 2, ETCHING)
        .id();
    let mut runner = scenario.build();

    runner.advance_to_combat();
    runner
        .declare_attackers(&[(attacker, AttackTarget::Player(P1))])
        .expect("the target must be able to attack");
    if matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
        runner.pass_both_players();
    }
    runner
        .declare_blockers(&[(etching, attacker)])
        .expect("Etching must be able to block the target");
    runner.combat_damage();

    assert_eq!(
        runner.state().objects[&attacker].zone,
        Zone::Exile,
        "a creature killed by Etching's combat damage must be exiled"
    );
}

#[test]
fn etching_of_kumano_exiles_a_trading_creature_in_either_battlefield_order() {
    for etching_first in [true, false] {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        let (etching, other) = if etching_first {
            let etching = scenario
                .add_creature_from_oracle(P0, "Etching of Kumano", 2, 2, ETCHING)
                .id();
            let other = scenario.add_creature(P1, "Trading Creature", 2, 2).id();
            (etching, other)
        } else {
            let other = scenario.add_creature(P1, "Trading Creature", 2, 2).id();
            let etching = scenario
                .add_creature_from_oracle(P0, "Etching of Kumano", 2, 2, ETCHING)
                .id();
            (etching, other)
        };
        let mut runner = scenario.build();

        runner.advance_to_combat();
        runner
            .declare_attackers(&[(etching, AttackTarget::Player(P1))])
            .expect("Etching must be able to attack");
        if matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
            runner.pass_both_players();
        }
        runner
            .declare_blockers(&[(other, etching)])
            .expect("the other creature must be able to block Etching");
        runner.combat_damage();

        assert_eq!(
            runner.state().objects[&other].zone,
            Zone::Exile,
            "a creature trading with Etching must be exiled (etching_first={etching_first})"
        );
    }
}

#[test]
fn opposing_etchings_that_trade_exile_each_other() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let p0_etching = scenario
        .add_creature_from_oracle(P0, "Etching of Kumano A", 2, 2, ETCHING)
        .id();
    let p1_etching = scenario
        .add_creature_from_oracle(P1, "Etching of Kumano B", 2, 2, ETCHING)
        .id();
    let mut runner = scenario.build();

    runner.advance_to_combat();
    runner
        .declare_attackers(&[(p0_etching, AttackTarget::Player(P1))])
        .expect("the first Etching must be able to attack");
    if matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
        runner.pass_both_players();
    }
    runner
        .declare_blockers(&[(p1_etching, p0_etching)])
        .expect("the second Etching must be able to block");
    runner.combat_damage();

    assert_eq!(runner.state().objects[&p0_etching].zone, Zone::Exile);
    assert_eq!(runner.state().objects[&p1_etching].zone, Zone::Exile);
}

#[test]
fn zero_toughness_etching_exiles_a_simultaneously_lethal_creature() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let etching = scenario
        .add_creature_from_oracle(P0, "Etching of Kumano", 2, 0, ETCHING)
        .id();
    let victim = scenario
        .add_creature(P1, "Lethally Damaged Creature", 2, 2)
        .with_damage_marked(2)
        .id();
    let mut runner = scenario.build();
    runner
        .state_mut()
        .damage_dealt_this_turn
        .push_back(DamageRecord {
            source_id: etching,
            source_controller: P0,
            target: TargetRef::Object(victim),
            target_controller: P1,
            amount: 2,
            source_controller_snapshot: P0,
            source_owner: P0,
            ..Default::default()
        });
    let mut events = Vec::new();

    check_state_based_actions(runner.state_mut(), &mut events);

    assert_eq!(runner.state().objects[&etching].zone, Zone::Graveyard);
    assert_eq!(
        runner.state().objects[&victim].zone,
        Zone::Exile,
        "CR 704.3 keeps a zero-toughness Etching present while the simultaneous lethal death consults replacements"
    );
    assert!(events.iter().any(
        |event| matches!(event, GameEvent::CreatureDestroyed { object_id, .. } if *object_id == victim)
    ));
    assert!(!events.iter().any(
        |event| matches!(event, GameEvent::CreatureDestroyed { object_id, .. } if *object_id == etching)
    ));
}

fn graveyard_exile_replacement(description: &str, consume_on_apply: bool) -> ReplacementDefinition {
    let mut replacement = ReplacementDefinition::new(ReplacementEvent::Moved)
        .destination_zone(Zone::Graveyard)
        .valid_card(TargetFilter::SelfRef)
        .execute(AbilityDefinition::new(
            AbilityKind::Spell,
            Effect::ChangeZone {
                actor: engine::types::ability::LibraryInstructionActor::Controller,
                library_shuffle: Default::default(),
                destination: Zone::Exile,
                origin: None,
                target: TargetFilter::SelfRef,
                owner_library: false,
                enter_transformed: false,
                enters_under: None,
                enter_tapped: EtbTapState::Unspecified,
                enters_attacking: false,
                up_to: false,
                enter_with_counters: vec![],
                conditional_enter_with_counters: vec![],
                face_down_profile: None,
                enters_modified_if: None,
            },
        ))
        .description(description.to_string());
    replacement.consume_on_apply = consume_on_apply;
    replacement
}

#[test]
fn earlier_one_shot_death_redirect_survives_a_later_replacement_choice_and_resume() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let earlier = scenario
        .add_creature(P0, "Earlier One-Shot", 2, 2)
        .with_damage_marked(2)
        .with_replacement_definition(graveyard_exile_replacement("one-shot", true))
        .id();
    let later = scenario
        .add_creature(P1, "Later Choice", 2, 2)
        .with_damage_marked(2)
        .with_replacement_definition(graveyard_exile_replacement("redirect A", false))
        .with_replacement_definition(graveyard_exile_replacement("redirect B", false))
        .id();
    let mut runner = scenario.build();
    let mut events = Vec::new();

    check_state_based_actions(runner.state_mut(), &mut events);

    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::ReplacementChoice { .. }
    ));
    assert!(
        runner.state().objects[&earlier]
            .replacement_definitions
            .as_slice()
            .iter()
            .any(|replacement| replacement.consume_on_apply && replacement.is_consumed),
        "reach: the earlier approved event spent its one-shot redirect"
    );
    assert_eq!(
        runner.state().objects[&earlier].zone,
        Zone::Battlefield,
        "CR 704.3 + CR 614.4: the approved redirect waits for the whole population"
    );
    runner
        .act(GameAction::ChooseReplacement { index: 0 })
        .expect("answer the later CR 616.1 ordering choice");

    assert_eq!(runner.state().objects[&earlier].zone, Zone::Exile);
    assert_eq!(runner.state().objects[&later].zone, Zone::Exile);
    assert!(runner.state().pending_replacement.is_none());
}

#[test]
fn unconditional_die_exile_replacement_exiles_a_sacrificed_creature() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let victim = scenario.add_creature(P0, "Target Creature", 1, 1).id();
    scenario.add_creature_from_oracle(
        P1,
        "Die-Exile Watcher",
        2,
        2,
        "If a nontoken creature an opponent controls would die, exile it instead.",
    );
    let sacrifice = scenario
        .add_spell_to_hand_from_oracle(P0, "Synthetic Sacrifice", true, "Sacrifice a creature.")
        .id();
    let mut runner = scenario.build();

    runner.cast(sacrifice).resolve();

    assert_eq!(
        runner.state().objects[&victim].zone,
        Zone::Exile,
        "would-die replacement must intercept sacrifice, not only destruction"
    );
}

#[test]
fn unconditional_die_exile_replacement_exiles_a_lethally_damaged_creature() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let attacker = scenario.add_creature(P0, "Target Attacker", 1, 2).id();
    let blocker = scenario.add_creature(P1, "Blocking Creature", 2, 2).id();
    scenario.add_creature_from_oracle(
        P1,
        "Die-Exile Watcher",
        2,
        2,
        "If a nontoken creature an opponent controls would die, exile it instead.",
    );
    let mut runner = scenario.build();

    runner.advance_to_combat();
    runner
        .declare_attackers(&[(attacker, AttackTarget::Player(P1))])
        .expect("the target must be able to attack");
    if matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
        runner.pass_both_players();
    }
    runner
        .declare_blockers(&[(blocker, attacker)])
        .expect("the blocker must be able to block the target");
    runner.combat_damage();

    assert_eq!(
        runner.state().objects[&attacker].zone,
        Zone::Exile,
        "would-die replacement must intercept lethal-damage SBA"
    );
}

#[test]
fn self_die_exile_replacement_exiles_a_sacrificed_creature() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let victim = scenario
        .add_creature_from_oracle(
            P0,
            "Self-Exile Creature",
            1,
            1,
            "If Self-Exile Creature would die, exile it instead.",
        )
        .id();
    let sacrifice = scenario
        .add_spell_to_hand_from_oracle(P0, "Synthetic Sacrifice", true, "Sacrifice a creature.")
        .id();
    let mut runner = scenario.build();

    runner.cast(sacrifice).resolve();

    assert_eq!(
        runner.state().objects[&victim].zone,
        Zone::Exile,
        "self would-die replacement must intercept sacrifice"
    );
}

#[test]
fn self_die_exile_replacement_exiles_a_lethally_damaged_creature() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let attacker = scenario
        .add_creature_from_oracle(
            P0,
            "Self-Exile Creature",
            1,
            2,
            "If Self-Exile Creature would die, exile it instead.",
        )
        .id();
    let blocker = scenario.add_creature(P1, "Blocking Creature", 2, 2).id();
    let mut runner = scenario.build();

    runner.advance_to_combat();
    runner
        .declare_attackers(&[(attacker, AttackTarget::Player(P1))])
        .expect("the target must be able to attack");
    if matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
        runner.pass_both_players();
    }
    runner
        .declare_blockers(&[(blocker, attacker)])
        .expect("the blocker must be able to block the target");
    runner.combat_damage();

    assert_eq!(
        runner.state().objects[&attacker].zone,
        Zone::Exile,
        "self would-die replacement must intercept lethal-damage SBA"
    );
}

#[test]
fn unconditional_die_exile_replacement_does_not_exile_a_milled_creature_card() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let victim = scenario.add_card_to_library_top(P0, "Milled Creature");
    scenario.add_card_to_library_top(P1, "Milled Noncreature");
    scenario.add_creature_from_oracle(
        P1,
        "Die-Exile Watcher",
        2,
        2,
        "If a nontoken creature an opponent controls would die, exile it instead.",
    );
    let mill = scenario
        .add_spell_to_hand_from_oracle(P0, "Synthetic Mill", true, "Each player mills a card.")
        .id();
    let mut runner = scenario.build();
    let victim_object = runner.state_mut().objects.get_mut(&victim).unwrap();
    victim_object.card_types.core_types.push(CoreType::Creature);
    victim_object.base_card_types = victim_object.card_types.clone();

    runner.cast(mill).resolve();

    assert_eq!(
        runner.state().objects[&victim].zone,
        Zone::Graveyard,
        "a creature card milled from a library did not die and must not be exiled"
    );
}

#[test]
fn unconditional_die_exile_replacement_does_not_exile_a_discarded_creature_card() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let victim = scenario
        .add_creature_to_hand(P1, "Discarded Creature", 1, 1)
        .id();
    scenario.add_creature_from_oracle(
        P0,
        "Die-Exile Watcher",
        2,
        2,
        "If a nontoken creature an opponent controls would die, exile it instead.",
    );
    let discard = scenario
        .add_spell_to_hand_from_oracle(
            P0,
            "Synthetic Discard",
            true,
            "Each opponent discards a card.",
        )
        .id();
    let mut runner = scenario.build();

    runner.cast(discard).resolve();

    assert_eq!(
        runner.state().objects[&victim].zone,
        Zone::Graveyard,
        "a creature card discarded from a hand did not die and must not be exiled"
    );
}

/// CR 616.1 + CR 510.2 + CR 704.5g: two Etchings (both controlled by the
/// attacker's controller) apply to the same lethal combat death. The dying
/// creature's controller must be asked which one applies before anyone gets
/// priority again; the bot games that hit the action cap parked this choice
/// behind an ordinary priority window and passed forever (seed 2027,
/// prowess-mirror).
#[test]
fn two_etchings_ask_the_dying_blockers_controller_in_combat() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let attacker = scenario.add_creature(P0, "Soul-Scar Stand-In", 3, 4).id();
    let first = scenario
        .add_creature_from_oracle(P0, "Etching of Kumano A", 2, 2, ETCHING)
        .id();
    let second = scenario
        .add_creature_from_oracle(P0, "Etching of Kumano B", 2, 2, ETCHING)
        .id();
    let blocker = scenario.add_creature(P1, "Emberheart Stand-In", 3, 3).id();
    let mut runner = scenario.build();

    runner.advance_to_combat();
    runner
        .declare_attackers(&[(attacker, AttackTarget::Player(P1))])
        .expect("the attacker must be able to attack");
    if matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
        runner.pass_both_players();
    }
    block_and_pass_into_damage(&mut runner, blocker, attacker);

    match &runner.state().waiting_for {
        WaitingFor::ReplacementChoice { player, .. } => assert_eq!(*player, P1),
        other => panic!(
            "the dying blocker's controller must choose between the Etchings, got {other:?} \
             in {:?} with pending_replacement {}",
            runner.state().phase,
            runner.state().pending_replacement.is_some()
        ),
    }
    runner
        .act(GameAction::ChooseReplacement { index: 0 })
        .expect("either Etching may be chosen");
    assert_eq!(runner.state().objects[&blocker].zone, Zone::Exile);
    assert!(runner.state().pending_replacement.is_none());
    assert_eq!(runner.state().objects[&first].zone, Zone::Battlefield);
    assert_eq!(runner.state().objects[&second].zone, Zone::Battlefield);
}

/// Declare one block and pass until the step after declare blockers begins.
fn block_and_pass_into_damage(
    runner: &mut engine::game::scenario::GameRunner,
    blocker: engine::types::identifiers::ObjectId,
    attacker: engine::types::identifiers::ObjectId,
) {
    runner
        .declare_blockers(&[(blocker, attacker)])
        .expect("the blocker must be able to block");
    for _ in 0..4 {
        if !matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
            || runner.state().phase != Phase::DeclareBlockers
        {
            break;
        }
        runner
            .act(GameAction::PassPriority)
            .expect("passing in declare blockers is legal");
    }
}

/// Two Etchings for P0, an attacker built by `attacker`, and a 3/3 blocker for
/// P1; returns the runner after blockers with (attacker, blocker).
fn two_etchings_combat(
    oracle: Option<&str>,
    first_strike: bool,
) -> (
    engine::game::scenario::GameRunner,
    engine::types::identifiers::ObjectId,
    engine::types::identifiers::ObjectId,
) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let attacker = {
        let mut builder = match oracle {
            Some(text) => scenario.add_creature_from_oracle(P0, "Watching Attacker", 3, 4, text),
            None => scenario.add_creature(P0, "Plain Attacker", 3, 4),
        };
        if first_strike {
            builder.with_keyword(engine::types::keywords::Keyword::FirstStrike);
        }
        builder.id()
    };
    scenario.add_creature_from_oracle(P0, "Etching of Kumano A", 2, 2, ETCHING);
    scenario.add_creature_from_oracle(P0, "Etching of Kumano B", 2, 2, ETCHING);
    let blocker = scenario.add_creature(P1, "Doomed Blocker", 3, 3).id();
    let mut runner = scenario.build();
    runner.advance_to_combat();
    runner
        .declare_attackers(&[(attacker, AttackTarget::Player(P1))])
        .expect("the attacker must be able to attack");
    if matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
        runner.pass_both_players();
    }
    block_and_pass_into_damage(&mut runner, blocker, attacker);
    (runner, attacker, blocker)
}

/// CR 603.3b + CR 616.1: an ability that triggered on the combat damage waits
/// behind the dying creature's replacement choice. It is not put on the stack
/// before the answer, and it is put on the stack exactly once after it.
#[test]
fn combat_damage_trigger_waits_behind_the_etching_choice_and_fires_once() {
    let (mut runner, attacker, blocker) = two_etchings_combat(
        Some("Whenever this creature deals combat damage, you gain 1 life."),
        false,
    );
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ReplacementChoice { player, .. } if player == P1),
        "got {:?}",
        runner.state().waiting_for
    );
    assert!(
        runner.state().stack.is_empty(),
        "CR 603.3b: no ability is put on the stack while the choice is open"
    );
    let life_before = runner.life(P0);

    runner
        .act(GameAction::ChooseReplacement { index: 1 })
        .expect("either Etching may be chosen");
    assert_eq!(runner.state().objects[&blocker].zone, Zone::Exile);
    let on_stack = runner
        .state()
        .stack
        .iter()
        .filter(|entry| entry.source_id == attacker)
        .count();
    assert_eq!(on_stack, 1, "the damage trigger is put on the stack once");
    runner.pass_both_players();
    assert_eq!(runner.life(P0), life_before + 1);
    assert!(runner.state().stack.is_empty());
}

/// CR 510.4 + CR 616.1: a first-strike kill asks in the first combat damage
/// step; the regular step still happens after the answer, and combat ends.
#[test]
fn first_strike_kill_asks_before_the_regular_damage_step() {
    let (mut runner, _attacker, blocker) = two_etchings_combat(None, true);
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ReplacementChoice { player, .. } if player == P1),
        "got {:?}",
        runner.state().waiting_for
    );
    runner
        .act(GameAction::ChooseReplacement { index: 0 })
        .expect("either Etching may be chosen");
    assert_eq!(runner.state().objects[&blocker].zone, Zone::Exile);
    assert!(runner.state().pending_replacement.is_none());
    for _ in 0..8 {
        if matches!(
            runner.state().phase,
            Phase::EndCombat | Phase::PostCombatMain
        ) {
            break;
        }
        runner
            .act(GameAction::PassPriority)
            .expect("passing through combat damage is legal");
    }
    assert!(
        matches!(
            runner.state().phase,
            Phase::EndCombat | Phase::PostCombatMain
        ),
        "combat must finish after the answer, stuck in {:?} waiting for {:?}",
        runner.state().phase,
        runner.state().waiting_for
    );
}

/// CR 514.3 + CR 514.3a + CR 616.1: a creature that dies in the cleanup step
/// with two replacements asks its controller there, and after the answer the
/// game reaches the next turn instead of repeating cleanup.
#[test]
fn cleanup_death_with_two_replacements_asks_and_then_ends_the_turn() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    // CR 514.2: its damage stays through cleanup, and the "until end of turn"
    // toughness boost that kept it alive ends there, so it dies in cleanup.
    let victim = scenario
        .add_creature_from_oracle(
            P0,
            "Cleanup Victim",
            2,
            2,
            "Damage isn't removed from this creature during cleanup steps.",
        )
        .with_replacement_definition(graveyard_exile_replacement("redirect A", false))
        .with_replacement_definition(graveyard_exile_replacement("redirect B", false))
        .id();
    let pump = scenario
        .add_spell_to_hand_from_oracle(
            P0,
            "Toughness Pump",
            true,
            "Target creature gets +0/+2 until end of turn.",
        )
        .id();
    let mut runner = scenario.build();
    runner.cast(pump).target_object(victim).resolve();
    runner
        .state_mut()
        .objects
        .get_mut(&victim)
        .expect("the victim exists")
        .damage_marked = 2;
    let turn = runner.state().turn_number;
    runner.advance_to_combat();
    runner
        .declare_attackers(&[])
        .expect("declaring no attackers is legal");
    runner.advance_to_end_step();

    for _ in 0..8 {
        if !matches!(runner.state().waiting_for, WaitingFor::Priority { .. })
            || runner.state().turn_number != turn
        {
            break;
        }
        runner
            .act(GameAction::PassPriority)
            .expect("passing is legal");
    }
    assert_eq!(runner.state().phase, Phase::Cleanup);
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::ReplacementChoice { player, .. } if player == P0),
        "got {:?}",
        runner.state().waiting_for
    );
    runner
        .act(GameAction::ChooseReplacement { index: 0 })
        .expect("either redirect may be chosen");
    assert_eq!(runner.state().objects[&victim].zone, Zone::Exile);
    assert!(runner.state().pending_replacement.is_none());
    for _ in 0..8 {
        if runner.state().turn_number != turn {
            break;
        }
        runner
            .act(GameAction::PassPriority)
            .expect("passing is legal");
    }
    assert_ne!(
        runner.state().turn_number,
        turn,
        "the turn must end after the cleanup choice"
    );
}
