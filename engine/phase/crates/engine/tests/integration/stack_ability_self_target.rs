//! CR 115.5: "A spell or ability on the stack is an illegal target for itself."
//!
//! A triggered ability is put on the stack before its targets are chosen
//! (CR 603.3d), so its own stack entry exists while its target slots are
//! built. These tests show that no trigger that targets an ability on the
//! stack is offered itself, on the plain and the modal construction paths, and
//! that activated abilities and spells that target abilities are offered the
//! other abilities only.
//!
//! Real cards with these texts: Tishana's Tidebinder, Green Slime, Overcharged
//! Amalgam, Ertai Resurrected (triggers); Azorius Guildmage, Strionic Resonator
//! (activated); Stifle (spell).

use engine::game::scenario::{GameRunner, GameScenario, P0};
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;

const TIDEBINDER: &str = "Flash\nWhen this creature enters, counter up to one target activated or triggered ability. If an ability of an artifact, creature, or planeswalker is countered this way, that permanent loses all abilities for as long as this creature remains on the battlefield. (Mana abilities can't be targeted.)";
const COUNTER_ABILITY_ETB: &str =
    "Flash\nWhen this creature enters, counter target activated or triggered ability.";
const COUNTER_ANY_ETB: &str =
    "Flash\nWhen this creature enters, counter target spell, activated ability, or triggered ability.";
const COPY_TRIGGER_ETB: &str =
    "Flash\nWhen this creature enters, copy target triggered ability you control. You may choose new targets for the copy.";
const MODAL_ETB: &str = "Flash\nWhen this creature enters, choose up to one —\n• Counter target spell, activated ability, or triggered ability.\n• Destroy another target creature or planeswalker.";
const GAIN_LIFE_ETB: &str = "Flash\nWhen this creature enters, you gain 1 life.";
const TAP_GAIN_LIFE: &str = "{T}: You gain 1 life.";
const COUNTER_ACTIVATED: &str = "{0}: Counter target activated ability.";
const COPY_TRIGGER: &str =
    "{T}: Copy target triggered ability you control. You may choose new targets for the copy.";
const STIFLE: &str = "Counter target activated or triggered ability.";

fn scenario() -> GameScenario {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    scenario
}

fn activate(runner: &mut GameRunner, source: ObjectId) -> Result<(), String> {
    runner
        .act(GameAction::ActivateAbility {
            source_id: source,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        })
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

fn stack_ids(runner: &GameRunner) -> Vec<ObjectId> {
    runner.state().stack.iter().map(|e| e.id).collect()
}

/// The targets offered by the open target prompt, if one is open.
fn offered(runner: &GameRunner) -> Option<Vec<TargetRef>> {
    match &runner.state().waiting_for {
        WaitingFor::TriggerTargetSelection {
            target_slots,
            selection,
            ..
        }
        | WaitingFor::TargetSelection {
            target_slots,
            selection,
            ..
        } => Some(target_slots[selection.current_slot].legal_targets.clone()),
        _ => None,
    }
}

/// Pass priority until a target prompt opens (returns its offer) or the stack
/// is empty (returns `None`). A mode prompt is answered with mode 0.
fn pass_until_offer(runner: &mut GameRunner) -> Option<Vec<TargetRef>> {
    for _ in 0..40 {
        if let Some(offer) = offered(runner) {
            return Some(offer);
        }
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return None,
            WaitingFor::Priority { .. } => {
                runner.act(GameAction::PassPriority).expect("pass");
            }
            WaitingFor::AbilityModeChoice { .. } => {
                runner
                    .act(GameAction::SelectModes { indices: vec![0] })
                    .expect("choose the first mode");
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    panic!("no prompt and the stack never emptied");
}

fn choose(runner: &mut GameRunner, target: ObjectId) {
    runner
        .act(GameAction::ChooseTarget {
            target: Some(TargetRef::Object(target)),
        })
        .expect("target accepted");
}

/// Whether a stack entry names itself among its declared targets.
fn any_entry_targets_itself(runner: &GameRunner) -> bool {
    runner.state().stack.iter().any(|entry| {
        entry.ability().is_some_and(|ability| {
            engine::game::ability_utils::flatten_targets_in_chain(ability)
                .contains(&TargetRef::Object(entry.id))
        })
    })
}

/// What happened while a creature's enters trigger was handled with nothing
/// else on the stack.
struct Alone {
    runner: GameRunner,
    creature: ObjectId,
    /// A target prompt opened with at least one legal target.
    prompted: bool,
    /// At some point a stack entry had itself as a target.
    self_targeted: bool,
    /// The trigger was on the stack when a player had priority.
    trigger_waited_on_stack: bool,
}

/// Cast `text` as a flash creature with nothing else on the stack and pass
/// until the stack is empty, declining any target prompt.
fn enters_alone(text: &str) -> Alone {
    let mut scenario = scenario();
    let creature = scenario
        .add_creature_to_hand_from_oracle(P0, "Lone Entrant", 2, 2, text)
        .id();
    let mut runner = scenario.build();
    drop(runner.cast(creature).commit());
    let (mut prompted, mut self_targeted, mut trigger_waited_on_stack) = (false, false, false);
    for _ in 0..40 {
        self_targeted |= any_entry_targets_itself(&runner);
        if let Some(offer) = offered(&runner) {
            prompted |= !offer.is_empty();
            runner
                .act(GameAction::ChooseTarget {
                    target: offer.first().cloned(),
                })
                .expect("answer the prompt");
            continue;
        }
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => {
                return Alone {
                    runner,
                    creature,
                    prompted,
                    self_targeted,
                    trigger_waited_on_stack,
                };
            }
            WaitingFor::Priority { .. } => {
                trigger_waited_on_stack |= runner
                    .state()
                    .stack
                    .iter()
                    .any(|e| e.source_id == creature && e.id != creature);
                runner.act(GameAction::PassPriority).expect("pass");
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    panic!("the stack never emptied");
}

/// A required "counter target activated or triggered ability" trigger with no
/// other ability on the stack has no legal target and is removed (CR 603.3d);
/// it does not target itself (CR 115.5).
#[test]
fn required_counter_ability_trigger_alone_has_no_target() {
    let alone = enters_alone(COUNTER_ABILITY_ETB);
    assert!(!alone.prompted, "no target is offered");
    assert!(!alone.self_targeted, "the trigger never targets itself");
    assert!(
        !alone.trigger_waited_on_stack,
        "CR 603.3d: the trigger is removed, not left on the stack"
    );
    assert!(alone.runner.state().battlefield.contains(&alone.creature));
}

/// The same for "counter target spell, activated ability, or triggered
/// ability" (Overcharged Amalgam's wording): the creature spell has resolved
/// and the trigger is not a target for itself.
#[test]
fn required_counter_spell_or_ability_trigger_alone_has_no_target() {
    let alone = enters_alone(COUNTER_ANY_ETB);
    assert!(!alone.prompted, "no target is offered");
    assert!(!alone.self_targeted, "the trigger never targets itself");
    assert!(
        !alone.trigger_waited_on_stack,
        "CR 603.3d: the trigger is removed, not left on the stack"
    );
    assert!(alone.runner.state().battlefield.contains(&alone.creature));
}

/// "Copy target triggered ability you control" as a trigger: alone on the
/// stack it has no legal target and is removed; it does not copy itself.
#[test]
fn copy_triggered_ability_trigger_alone_has_no_target() {
    let alone = enters_alone(COPY_TRIGGER_ETB);
    assert!(!alone.prompted, "no target is offered");
    assert!(!alone.self_targeted, "the trigger never targets itself");
    assert!(
        !alone.trigger_waited_on_stack,
        "CR 603.3d: the trigger is removed, not left on the stack"
    );
    assert!(alone.runner.state().battlefield.contains(&alone.creature));
}

/// Tishana's Tidebinder's "up to one" trigger alone on the stack: the slot has
/// no legal target, so nothing is offered and the trigger resolves with no
/// target.
#[test]
fn up_to_one_trigger_alone_is_not_offered_itself() {
    let alone = enters_alone(TIDEBINDER);
    assert!(!alone.prompted, "no target is offered");
    assert!(!alone.self_targeted, "the trigger never targets itself");
    assert!(
        alone.trigger_waited_on_stack,
        "an \"up to one\" trigger goes on the stack with no target"
    );
    assert!(alone.runner.state().battlefield.contains(&alone.creature));
}

/// With an activated ability on the stack, a required counter trigger is
/// offered exactly that ability, and countering it stops its effect.
#[test]
fn counter_ability_trigger_is_offered_only_the_other_ability() {
    for text in [COUNTER_ABILITY_ETB, COUNTER_ANY_ETB, TIDEBINDER] {
        let mut scenario = scenario();
        let creature = scenario
            .add_creature_to_hand_from_oracle(P0, "Entrant", 2, 2, text)
            .id();
        let land = scenario
            .add_land_from_oracle(P0, "Life Spring", TAP_GAIN_LIFE)
            .id();
        let mut runner = scenario.build();
        let life = runner.state().players[0].life;
        activate(&mut runner, land).expect("activate the land");
        let ability = runner.state().stack.back().expect("ability").id;
        drop(runner.cast(creature).commit());
        // A required slot with one legal target may be filled without a prompt.
        if let Some(offer) = pass_until_offer(&mut runner) {
            assert_eq!(
                offer,
                vec![TargetRef::Object(ability)],
                "only the land's ability is offered ({text})"
            );
            choose(&mut runner, ability);
        }
        assert_eq!(pass_until_offer(&mut runner), None);
        assert_eq!(
            runner.state().players[0].life,
            life,
            "the land's ability was countered ({text})"
        );
    }
}

/// A required counter trigger with two abilities on the stack opens a prompt
/// (two legal targets) after it is on the stack: it is offered those two and
/// not itself, for both wordings.
#[test]
fn required_counter_trigger_with_two_abilities_is_offered_those_two() {
    for text in [COUNTER_ABILITY_ETB, COUNTER_ANY_ETB] {
        let mut scenario = scenario();
        let creature = scenario
            .add_creature_to_hand_from_oracle(P0, "Entrant", 2, 2, text)
            .id();
        let spring = scenario
            .add_land_from_oracle(P0, "Life Spring", TAP_GAIN_LIFE)
            .id();
        let well = scenario
            .add_land_from_oracle(P0, "Life Well", TAP_GAIN_LIFE)
            .id();
        let mut runner = scenario.build();
        let life = runner.state().players[0].life;
        activate(&mut runner, spring).expect("activate the first land");
        activate(&mut runner, well).expect("activate the second land");
        let abilities = stack_ids(&runner);
        assert_eq!(abilities.len(), 2);
        drop(runner.cast(creature).commit());
        let offer = pass_until_offer(&mut runner).expect("two legal targets: a prompt");
        let offered_ids: Vec<ObjectId> = offer
            .iter()
            .filter_map(|t| match t {
                TargetRef::Object(id) => Some(*id),
                TargetRef::Player(_) => None,
            })
            .collect();
        assert_eq!(offer.len(), 2, "two targets ({text}): {offer:?}");
        assert!(
            abilities.iter().all(|id| offered_ids.contains(id)),
            "the two land abilities ({text}): {offer:?}"
        );
        choose(&mut runner, abilities[0]);
        assert_eq!(pass_until_offer(&mut runner), None);
        assert_eq!(
            runner.state().players[0].life,
            life + 1,
            "one was countered"
        );
    }
}

/// Modal trigger (Ertai Resurrected's wording without the card draw): after
/// the counter mode is chosen, its slot holds the other ability and not the
/// modal trigger, and that ability is countered.
#[test]
fn modal_counter_trigger_is_offered_only_the_other_ability() {
    let mut scenario = scenario();
    let creature = scenario
        .add_creature_to_hand_from_oracle(P0, "Modal Entrant", 3, 2, MODAL_ETB)
        .id();
    let land = scenario
        .add_land_from_oracle(P0, "Life Spring", TAP_GAIN_LIFE)
        .id();
    let mut runner = scenario.build();
    let life = runner.state().players[0].life;
    activate(&mut runner, land).expect("activate the land");
    let ability = runner.state().stack.back().expect("ability").id;
    drop(runner.cast(creature).commit());
    if let Some(offer) = pass_until_offer(&mut runner) {
        assert_eq!(offer, vec![TargetRef::Object(ability)]);
        choose(&mut runner, ability);
    }
    assert_eq!(pass_until_offer(&mut runner), None);
    assert_eq!(runner.state().players[0].life, life, "countered");
}

/// A trigger from another source that is already on the stack is a legal
/// target; only the trigger being built is excluded. Strionic Resonator's
/// wording as an activated ability: it is offered the one trigger, and the
/// copy resolves (two life gained).
#[test]
fn copy_triggered_ability_activation_is_offered_the_trigger() {
    let mut scenario = scenario();
    let creature = scenario
        .add_creature_to_hand_from_oracle(P0, "Healer", 1, 1, GAIN_LIFE_ETB)
        .id();
    let resonator = scenario
        .add_artifact_from_oracle(P0, "Resonator", COPY_TRIGGER)
        .id();
    let mut runner = scenario.build();
    let life = runner.state().players[0].life;
    drop(runner.cast(creature).commit());
    for _ in 0..10 {
        let top_is_trigger = runner
            .state()
            .stack
            .back()
            .is_some_and(|e| e.source_id == creature && e.id != creature);
        if top_is_trigger && matches!(runner.state().waiting_for, WaitingFor::Priority { .. }) {
            break;
        }
        runner.act(GameAction::PassPriority).expect("pass");
    }
    let trigger = runner.state().stack.back().expect("trigger").id;
    assert_eq!(stack_ids(&runner), vec![trigger]);
    activate(&mut runner, resonator).expect("activate the Resonator");
    let offer = offered(&runner).unwrap_or_else(|| {
        // One legal target: the engine may have chosen it without a prompt.
        vec![TargetRef::Object(trigger)]
    });
    assert_eq!(offer, vec![TargetRef::Object(trigger)]);
    if offered(&runner).is_some() {
        choose(&mut runner, trigger);
    }
    assert_eq!(pass_until_offer(&mut runner), None);
    assert_eq!(runner.state().players[0].life, life + 2, "trigger and copy");
}

/// Activated "counter target activated ability" (Azorius Guildmage's wording).
/// Alone it cannot be activated: its targets are chosen before it is on the
/// stack and there is no other ability. With abilities on the stack it is
/// offered those and never itself; the countered ability does not resolve
/// (CR 608.2b recheck passes for the stack-ability target).
#[test]
fn counter_activated_ability_activation_is_offered_other_abilities_only() {
    let mut scenario = scenario();
    let first = scenario
        .add_artifact_from_oracle(P0, "Silencer One", COUNTER_ACTIVATED)
        .id();
    let second = scenario
        .add_artifact_from_oracle(P0, "Silencer Two", COUNTER_ACTIVATED)
        .id();
    let land = scenario
        .add_land_from_oracle(P0, "Life Spring", TAP_GAIN_LIFE)
        .id();
    let mut runner = scenario.build();
    let life = runner.state().players[0].life;

    let alone = activate(&mut runner, first);
    assert!(
        alone.is_err() || (offered(&runner).is_none() && runner.state().stack.is_empty()),
        "no legal target with an empty stack: {alone:?}"
    );

    activate(&mut runner, land).expect("activate the land");
    let land_ability = runner.state().stack.back().expect("ability").id;
    activate(&mut runner, first).expect("activate the first silencer");
    if let Some(offer) = offered(&runner) {
        assert_eq!(offer, vec![TargetRef::Object(land_ability)]);
        choose(&mut runner, land_ability);
    }
    let first_ability = runner.state().stack.back().expect("ability").id;
    assert_eq!(stack_ids(&runner), vec![land_ability, first_ability]);

    activate(&mut runner, second).expect("activate the second silencer");
    let mut offer = offered(&runner).expect("two legal targets: a prompt");
    offer.sort_by_key(|t| match t {
        TargetRef::Object(id) => id.0,
        TargetRef::Player(_) => u64::MAX,
    });
    assert_eq!(
        offer,
        vec![
            TargetRef::Object(land_ability),
            TargetRef::Object(first_ability)
        ]
    );
    choose(&mut runner, first_ability);
    assert_eq!(runner.state().stack.len(), 3);

    // The second silencer counters the first; the land's ability resolves.
    assert_eq!(pass_until_offer(&mut runner), None);
    assert_eq!(runner.state().players[0].life, life + 1);
}

/// Stifle with one ability on the stack is offered that ability only (the
/// spell path; Stifle is a spell, not an ability, and not its own target).
#[test]
fn stifle_is_offered_only_the_ability() {
    let mut scenario = scenario();
    let stifle = scenario
        .add_spell_to_hand_from_oracle(P0, "Stifle", true, STIFLE)
        .id();
    let land = scenario
        .add_land_from_oracle(P0, "Life Spring", TAP_GAIN_LIFE)
        .id();
    let mut runner = scenario.build();
    let life = runner.state().players[0].life;
    activate(&mut runner, land).expect("activate the land");
    let ability = runner.state().stack.back().expect("ability").id;
    let legal = engine::game::ability_utils::build_target_slots(
        runner.state(),
        &engine::game::ability_utils::build_resolved_from_def(
            &runner.state().objects[&stifle].abilities[0],
            stifle,
            P0,
        ),
    )
    .expect("slots");
    assert_eq!(legal.len(), 1);
    assert_eq!(legal[0].legal_targets, vec![TargetRef::Object(ability)]);
    runner.cast(stifle).target_object(ability).resolve();
    assert_eq!(pass_until_offer(&mut runner), None);
    assert_eq!(runner.state().players[0].life, life, "countered");
}
