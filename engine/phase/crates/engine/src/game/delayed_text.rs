//! Player-facing text for delayed triggered abilities (CR 603.7).
//!
//! A delayed trigger created by a resolving spell or ability (warp's end-step
//! exile, Flickerwisp's return, Goryo's Vengeance's exile, a Pact's upkeep
//! payment, earthbend's return) carries no printed trigger text of its own, so
//! the stack row and the board had nothing to say about it. Both players know
//! these at a paper table: the instruction was read aloud when it was created.
//! This module renders a plain sentence for one from its typed condition and
//! effect, and lists the objects it will act on, for display only.

use serde::{Deserialize, Serialize};

use crate::types::ability::{
    AbilityCost, CastingPermission, DelayedTriggerCondition, Effect, ResolvedAbility, TargetFilter,
    TargetRef,
};
use crate::types::game_state::{DelayedTrigger, GameState};
use crate::types::identifiers::ObjectId;
use crate::types::mana::{ManaCost, ManaCostShard};
use crate::types::phase::Phase;
use crate::types::player::PlayerId;
use crate::types::zones::Zone;

/// CR 603.7: one pending delayed triggered ability, as both players know it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelayedTriggerView {
    /// The card that created it (warp's creature, Flickerwisp, Summoner's Pact).
    pub source_name: String,
    pub controller: PlayerId,
    /// The objects it will act on or is waiting on, when it names any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<ObjectId>,
    /// "At the beginning of the next end step, exile Quantum Riddler."
    pub text: String,
    /// A few words for a mark on the card or plate: "Exile at end step".
    pub label: String,
}

/// Every pending delayed trigger in `state`, in creation order.
pub fn delayed_trigger_views(state: &GameState) -> Vec<DelayedTriggerView> {
    state
        .delayed_triggers
        .iter()
        .map(|trigger| delayed_trigger_view(state, trigger))
        .collect()
}

fn delayed_trigger_view(state: &GameState, trigger: &DelayedTrigger) -> DelayedTriggerView {
    let source_name = source_name(state, trigger.source_id, &trigger.ability);
    DelayedTriggerView {
        objects: watched_objects(&trigger.condition, &trigger.ability),
        text: delayed_trigger_text(state, &trigger.condition, &trigger.ability),
        label: delayed_trigger_label(&trigger.condition, &trigger.ability),
        source_name,
        controller: trigger.controller,
    }
}

/// The sentence for a delayed trigger with `condition` that will run `ability`.
pub fn delayed_trigger_text(
    state: &GameState,
    condition: &DelayedTriggerCondition,
    ability: &ResolvedAbility,
) -> String {
    let objects = watched_objects(condition, ability);
    let subject = subject_phrase(state, &objects);
    let when = condition_phrase(state, condition, &subject);
    let what = effect_phrase(state, ability, &subject);
    format!("{when}, {what}.")
}

/// A short mark for a delayed trigger: what it does and when.
pub fn delayed_trigger_label(
    condition: &DelayedTriggerCondition,
    ability: &ResolvedAbility,
) -> String {
    let verb = match &ability.effect {
        Effect::ChangeZone { destination, .. } => match destination {
            Zone::Exile => "Exile".to_string(),
            Zone::Battlefield => "Return".to_string(),
            Zone::Hand => "Return to hand".to_string(),
            Zone::Graveyard => "To graveyard".to_string(),
            Zone::Library => "To library".to_string(),
            _ => "Moves".to_string(),
        },
        Effect::Sacrifice { .. } => "Sacrifice".to_string(),
        Effect::PayCost { cost, .. } => match cost_text(cost) {
            Some(cost) => format!("Pay {cost}"),
            None => "Pay".to_string(),
        },
        _ => "Triggers".to_string(),
    };
    let when = match condition {
        DelayedTriggerCondition::AtNextPhase { phase }
        | DelayedTriggerCondition::AtNextPhaseForPlayer { phase, .. }
        | DelayedTriggerCondition::AtBeginningOfAddedPhase { phase, .. }
        | DelayedTriggerCondition::AtBeginningOfGrantedTurn { phase, .. } => {
            format!("at {}", phase_name(*phase))
        }
        DelayedTriggerCondition::WhenLeavesPlay { .. }
        | DelayedTriggerCondition::WhenLeavesPlayFiltered { .. } => "when it leaves".to_string(),
        DelayedTriggerCondition::WhenDies { .. } => "when it dies".to_string(),
        DelayedTriggerCondition::WhenDiesOrExiled { .. } => "when it dies or is exiled".to_string(),
        DelayedTriggerCondition::WhenEntersBattlefield { .. } => "when it enters".to_string(),
        DelayedTriggerCondition::WheneverEvent { .. }
        | DelayedTriggerCondition::WhenNextEvent { .. } => "this turn".to_string(),
    };
    format!("{verb} {when}")
}

/// The stack text for a triggered ability that came from a delayed trigger, if
/// it is one. Read when the entry carries no printed description.
pub fn delayed_stack_description(state: &GameState, ability: &ResolvedAbility) -> Option<String> {
    let origin = ability.delayed_origin.as_ref()?;
    // Once it has triggered, the moment has come: describe only the effect.
    let objects = watched_objects(&origin.condition, ability);
    let subject = subject_phrase(state, &objects);
    let what = effect_phrase(state, ability, &subject);
    Some(capitalize(&format!("{what}.")))
}

/// Objects the trigger acts on (its targets, or its source for "this") or waits
/// on (a specific object in its condition).
fn watched_objects(
    condition: &DelayedTriggerCondition,
    ability: &ResolvedAbility,
) -> Vec<ObjectId> {
    fn push(ids: &mut Vec<ObjectId>, id: ObjectId) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let mut ids: Vec<ObjectId> = Vec::new();
    match condition {
        DelayedTriggerCondition::WhenLeavesPlay { object_id } => push(&mut ids, *object_id),
        DelayedTriggerCondition::WhenDies { filter, .. }
        | DelayedTriggerCondition::WhenLeavesPlayFiltered { filter, .. }
        | DelayedTriggerCondition::WhenEntersBattlefield { filter, .. }
        | DelayedTriggerCondition::WhenDiesOrExiled { filter, .. } => {
            if let TargetFilter::SpecificObject { id } = filter {
                push(&mut ids, *id);
            }
        }
        DelayedTriggerCondition::AtNextPhase { .. }
        | DelayedTriggerCondition::AtNextPhaseForPlayer { .. }
        | DelayedTriggerCondition::AtBeginningOfAddedPhase { .. }
        | DelayedTriggerCondition::AtBeginningOfGrantedTurn { .. }
        | DelayedTriggerCondition::WheneverEvent { .. }
        | DelayedTriggerCondition::WhenNextEvent { .. } => {}
    }
    for target in &ability.targets {
        if let TargetRef::Object(id) = target {
            push(&mut ids, *id);
        }
    }
    if ids.is_empty() && effect_target(&ability.effect).is_some_and(is_self_ref) {
        push(&mut ids, ability.source_id);
    }
    ids
}

fn is_self_ref(filter: &TargetFilter) -> bool {
    matches!(filter, TargetFilter::SelfRef)
}

fn effect_target(effect: &Effect) -> Option<&TargetFilter> {
    match effect {
        Effect::ChangeZone { target, .. } => Some(target),
        _ => None,
    }
}

fn source_name(state: &GameState, source_id: ObjectId, ability: &ResolvedAbility) -> String {
    ability
        .delayed_origin
        .as_ref()
        .map(|origin| origin.creator.face_name.clone())
        .filter(|name| !name.is_empty())
        .or_else(|| object_name(state, source_id))
        .unwrap_or_else(|| "A card".to_string())
}

fn object_name(state: &GameState, id: ObjectId) -> Option<String> {
    state
        .objects
        .get(&id)
        .map(|obj| obj.name.clone())
        .filter(|name| !name.is_empty())
}

fn subject_phrase(state: &GameState, objects: &[ObjectId]) -> String {
    let names: Vec<String> = objects
        .iter()
        .filter_map(|id| object_name(state, *id))
        .collect();
    match names.as_slice() {
        [] => "it".to_string(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

fn player_name(state: &GameState, player: PlayerId) -> String {
    state
        .log_player_names
        .get(player.0 as usize)
        .filter(|name| !name.is_empty())
        .cloned()
        .unwrap_or_else(|| format!("Player {}", player.0 + 1))
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Untap => "untap step",
        Phase::Upkeep => "upkeep",
        Phase::Draw => "draw step",
        Phase::PreCombatMain => "first main phase",
        Phase::BeginCombat => "combat",
        Phase::DeclareAttackers => "declare attackers step",
        Phase::DeclareBlockers => "declare blockers step",
        Phase::CombatDamage => "combat damage step",
        Phase::EndCombat => "end of combat step",
        Phase::PostCombatMain => "second main phase",
        Phase::End => "end step",
        Phase::Cleanup => "cleanup step",
    }
}

/// CR 603.7: when the trigger fires, worded as its creating instruction says it.
fn condition_phrase(
    state: &GameState,
    condition: &DelayedTriggerCondition,
    subject: &str,
) -> String {
    match condition {
        DelayedTriggerCondition::AtNextPhase { phase } => {
            format!("At the beginning of the next {}", phase_name(*phase))
        }
        DelayedTriggerCondition::AtNextPhaseForPlayer { phase, player, .. } => format!(
            "At the beginning of {}'s next {}",
            player_name(state, *player),
            phase_name(*phase)
        ),
        DelayedTriggerCondition::AtBeginningOfAddedPhase { phase, .. } => {
            format!("At the beginning of that added {}", phase_name(*phase))
        }
        DelayedTriggerCondition::AtBeginningOfGrantedTurn { phase, .. } => {
            format!(
                "At the beginning of that extra turn's {}",
                phase_name(*phase)
            )
        }
        DelayedTriggerCondition::WhenLeavesPlay { .. }
        | DelayedTriggerCondition::WhenLeavesPlayFiltered { .. } => {
            format!("When {subject} leaves the battlefield")
        }
        DelayedTriggerCondition::WhenDies { .. } => format!("When {subject} dies"),
        DelayedTriggerCondition::WhenDiesOrExiled { .. } => {
            format!("When {subject} dies or is exiled")
        }
        DelayedTriggerCondition::WhenEntersBattlefield { .. } => {
            format!("When {subject} enters")
        }
        DelayedTriggerCondition::WheneverEvent { trigger, .. } => trigger
            .description
            .clone()
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| "Whenever it happens this turn".to_string()),
        DelayedTriggerCondition::WhenNextEvent { trigger, .. } => trigger
            .description
            .clone()
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| "The next time it happens".to_string()),
    }
}

/// What the trigger does, for the common delayed instructions; anything else
/// reads as its source's ability.
fn effect_phrase(state: &GameState, ability: &ResolvedAbility, subject: &str) -> String {
    let base = match &ability.effect {
        Effect::ChangeZone { destination, .. } => match destination {
            Zone::Exile => format!("exile {subject}"),
            Zone::Battlefield => format!("return {subject} to the battlefield"),
            Zone::Hand => format!("return {subject} to its owner's hand"),
            Zone::Graveyard => format!("put {subject} into its owner's graveyard"),
            Zone::Library => format!("put {subject} into its owner's library"),
            _ => format!("move {subject}"),
        },
        // CR 701.21a: sacrifice.
        Effect::Sacrifice { .. } => format!("sacrifice {subject}"),
        // A payment instruction (a Pact's upkeep cost).
        Effect::PayCost { cost, .. } => match cost_text(cost) {
            Some(cost) => format!("pay {cost}"),
            None => "pay a cost".to_string(),
        },
        _ => {
            let source = ability
                .delayed_origin
                .as_ref()
                .map(|origin| origin.creator.face_name.clone())
                .filter(|name| !name.is_empty())
                .or_else(|| object_name(state, ability.source_id))
                .unwrap_or_else(|| "its source".to_string());
            format!("{source}'s delayed ability resolves")
        }
    };
    let mut text = base;
    if let Some(rider) = ability.sub_ability.as_deref().and_then(rider_phrase) {
        text.push_str(rider);
    }
    text
}

/// Short riders worth stating after the main instruction.
fn rider_phrase(sub: &ResolvedAbility) -> Option<&'static str> {
    match &sub.effect {
        // CR 104.3e: "If you don't, you lose the game." (Pacts)
        Effect::LoseTheGame { .. } => Some(", or lose the game"),
        // CR 702.185a: warp lets its owner cast the card from exile later.
        Effect::GrantCastingPermission {
            permission: CastingPermission::WarpExile { .. },
            ..
        } => Some(" (warp: it can be cast from exile on a later turn)"),
        _ => None,
    }
}

fn cost_text(cost: &AbilityCost) -> Option<String> {
    match cost {
        AbilityCost::Mana { cost } => mana_text(cost),
        _ => None,
    }
}

fn mana_text(cost: &ManaCost) -> Option<String> {
    let ManaCost::Cost { shards, generic } = cost else {
        return None;
    };
    let mut text = String::new();
    if *generic > 0 || shards.is_empty() {
        text.push_str(&format!("{{{generic}}}"));
    }
    for shard in shards {
        let symbol = match shard {
            ManaCostShard::White => "{W}",
            ManaCostShard::Blue => "{U}",
            ManaCostShard::Black => "{B}",
            ManaCostShard::Red => "{R}",
            ManaCostShard::Green => "{G}",
            ManaCostShard::Colorless => "{C}",
            ManaCostShard::Snow => "{S}",
            ManaCostShard::X => "{X}",
            _ => return None,
        };
        text.push_str(symbol);
    }
    Some(text)
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
