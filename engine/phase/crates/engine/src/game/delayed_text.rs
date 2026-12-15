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

use crate::game::filter::{matches_target_filter, FilterContext};
use crate::game::visibility::HIDDEN_CARD_NAME;
use crate::types::ability::{
    AbilityCost, CastingPermission, DelayedTriggerCondition, DelayedTriggerLifetime, Effect,
    ResolvedAbility, TargetFilter, TargetRef, WheneverEventExpiry,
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
    /// CR 603.7: it fires at a set step and takes the objects it acts on off
    /// the battlefield then (warp's end-step exile, unearth, a "sacrifice it at
    /// the beginning of the next end step"). The table draws such a permanent
    /// as leaving. A trigger waiting on an event ("when it dies") is not one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removes_from_battlefield: bool,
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
        objects: watched_objects(state, &trigger.condition, &trigger.ability),
        text: delayed_trigger_text(state, &trigger.condition, &trigger.ability),
        label: delayed_trigger_label(&trigger.condition, &trigger.ability),
        removes_from_battlefield: removes_from_battlefield(&trigger.condition, &trigger.ability),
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
    let waited_on = condition_objects(condition);
    let acted_on = effect_objects(state, ability, &waited_on);
    let when = condition_phrase(state, condition, &subject_phrase(state, &waited_on));
    match effect_phrase(ability, &subject_phrase(state, &acted_on)) {
        Some(what) => format!("{when}, {what}."),
        None => match printed_description(ability) {
            Some(text) => text,
            None => format!(
                "{when}, {}'s delayed ability resolves.",
                effect_source_name(state, ability)
            ),
        },
    }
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
        Effect::Bounce { .. } => "Return to hand".to_string(),
        Effect::Destroy { .. } => "Destroy".to_string(),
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
        DelayedTriggerCondition::WhenLeavesPlay { .. } => "when it leaves".to_string(),
        DelayedTriggerCondition::WhenLeavesPlayFiltered { lifetime, .. } => {
            format!("when it leaves{}", lifetime_suffix(lifetime))
        }
        DelayedTriggerCondition::WhenDies { lifetime, .. } => {
            format!("when it dies{}", lifetime_suffix(lifetime))
        }
        DelayedTriggerCondition::WhenDiesOrExiled { lifetime, .. } => {
            format!("when it dies or is exiled{}", lifetime_suffix(lifetime))
        }
        DelayedTriggerCondition::WhenEntersBattlefield { lifetime, .. } => {
            format!("when it enters{}", lifetime_suffix(lifetime))
        }
        DelayedTriggerCondition::WheneverEvent { expiry, .. } => expiry_words(expiry).to_string(),
        DelayedTriggerCondition::WhenNextEvent { lifetime, .. } => match lifetime {
            DelayedTriggerLifetime::ThisTurn => "this turn".to_string(),
            DelayedTriggerLifetime::Persistent | DelayedTriggerLifetime::Reflexive => {
                "next time".to_string()
            }
        },
    };
    format!("{verb} {when}")
}

/// Whether a delayed trigger fires at a set step and its effect moves the
/// objects it acts on out of the battlefield.
fn removes_from_battlefield(
    condition: &DelayedTriggerCondition,
    ability: &ResolvedAbility,
) -> bool {
    let at_a_step = match condition {
        DelayedTriggerCondition::AtNextPhase { .. }
        | DelayedTriggerCondition::AtNextPhaseForPlayer { .. }
        | DelayedTriggerCondition::AtBeginningOfAddedPhase { .. }
        | DelayedTriggerCondition::AtBeginningOfGrantedTurn { .. } => true,
        DelayedTriggerCondition::WhenLeavesPlay { .. }
        | DelayedTriggerCondition::WhenLeavesPlayFiltered { .. }
        | DelayedTriggerCondition::WhenDies { .. }
        | DelayedTriggerCondition::WhenDiesOrExiled { .. }
        | DelayedTriggerCondition::WhenEntersBattlefield { .. }
        | DelayedTriggerCondition::WheneverEvent { .. }
        | DelayedTriggerCondition::WhenNextEvent { .. } => false,
    };
    let removes = match &ability.effect {
        Effect::ChangeZone { destination, .. } | Effect::ChangeZoneAll { destination, .. } => {
            *destination != Zone::Battlefield
        }
        Effect::Bounce { .. }
        | Effect::BounceAll { .. }
        | Effect::Destroy { .. }
        | Effect::DestroyAll { .. }
        | Effect::Sacrifice { .. } => true,
        _ => false,
    };
    at_a_step && removes
}

/// " this turn" for a condition bounded to the turn (CR 603.7b), else nothing.
fn lifetime_suffix(lifetime: &DelayedTriggerLifetime) -> &'static str {
    match lifetime {
        DelayedTriggerLifetime::ThisTurn => " this turn",
        DelayedTriggerLifetime::Persistent | DelayedTriggerLifetime::Reflexive => "",
    }
}

fn expiry_words(expiry: &WheneverEventExpiry) -> &'static str {
    match expiry {
        WheneverEventExpiry::EndOfTurn => "this turn",
        WheneverEventExpiry::EndOfCombat => "this combat",
        WheneverEventExpiry::UntilControllersNextTurn { .. } => "until their next turn",
    }
}

/// The stack text for a triggered ability that came from a delayed trigger, if
/// it is one. Read when the entry carries no printed description.
pub fn delayed_stack_description(state: &GameState, ability: &ResolvedAbility) -> Option<String> {
    let origin = ability.delayed_origin.as_ref()?;
    // Once it has triggered, the moment has come: describe only the effect.
    let waited_on = condition_objects(&origin.condition);
    let acted_on = effect_objects(state, ability, &waited_on);
    let what = effect_phrase(ability, &subject_phrase(state, &acted_on))?;
    Some(capitalize(&format!("{what}.")))
}

/// Objects the trigger acts on or waits on, for marks on the board.
fn watched_objects(
    state: &GameState,
    condition: &DelayedTriggerCondition,
    ability: &ResolvedAbility,
) -> Vec<ObjectId> {
    let mut ids = condition_objects(condition);
    for id in effect_objects(state, ability, &ids) {
        push_unique(&mut ids, id);
    }
    ids
}

fn push_unique(ids: &mut Vec<ObjectId>, id: ObjectId) {
    if !ids.contains(&id) {
        ids.push(id);
    }
}

/// The specific object a "when ... leaves / dies / enters" condition waits on.
fn condition_objects(condition: &DelayedTriggerCondition) -> Vec<ObjectId> {
    let mut ids = Vec::new();
    match condition {
        DelayedTriggerCondition::WhenLeavesPlay { object_id } => push_unique(&mut ids, *object_id),
        DelayedTriggerCondition::WhenDies { filter, .. }
        | DelayedTriggerCondition::WhenLeavesPlayFiltered { filter, .. }
        | DelayedTriggerCondition::WhenEntersBattlefield { filter, .. }
        | DelayedTriggerCondition::WhenDiesOrExiled { filter, .. } => {
            if let TargetFilter::SpecificObject { id } = filter {
                push_unique(&mut ids, *id);
            }
        }
        DelayedTriggerCondition::AtNextPhase { .. }
        | DelayedTriggerCondition::AtNextPhaseForPlayer { .. }
        | DelayedTriggerCondition::AtBeginningOfAddedPhase { .. }
        | DelayedTriggerCondition::AtBeginningOfGrantedTurn { .. }
        | DelayedTriggerCondition::WheneverEvent { .. }
        | DelayedTriggerCondition::WhenNextEvent { .. } => {}
    }
    ids
}

/// The objects the effect acts on: its targets, its source for "this", or
/// else the object the condition waited on ("return it").
fn effect_objects(
    state: &GameState,
    ability: &ResolvedAbility,
    waited_on: &[ObjectId],
) -> Vec<ObjectId> {
    let mut ids = Vec::new();
    for target in &ability.targets {
        if let TargetRef::Object(id) = target {
            push_unique(&mut ids, *id);
        }
    }
    let target = effect_target(&ability.effect);
    if ids.is_empty() && target.is_some_and(is_self_ref) {
        push_unique(&mut ids, ability.source_id);
    }
    // CR 603.7c + CR 608.2c: a delayed trigger bound to the objects an earlier
    // instruction affected ("exile those tokens", "sacrifice them") names a
    // tracked set; its members are the objects it acts on.
    if ids.is_empty() {
        if let Some(
            filter @ (TargetFilter::TrackedSet { id: set }
            | TargetFilter::TrackedSetFiltered { id: set, .. }),
        ) = target
        {
            let ctx = FilterContext::from_source(state, ability.source_id);
            for &member in state.tracked_object_sets.get(set).into_iter().flatten() {
                if matches_target_filter(state, member, filter, &ctx) {
                    push_unique(&mut ids, member);
                }
            }
        }
    }
    if ids.is_empty() {
        ids.extend_from_slice(waited_on);
    }
    ids
}

fn is_self_ref(filter: &TargetFilter) -> bool {
    matches!(filter, TargetFilter::SelfRef)
}

fn effect_target(effect: &Effect) -> Option<&TargetFilter> {
    match effect {
        Effect::ChangeZone { target, .. }
        | Effect::ChangeZoneAll { target, .. }
        | Effect::Bounce { target, .. }
        | Effect::BounceAll { target, .. }
        | Effect::Destroy { target, .. }
        | Effect::DestroyAll { target, .. }
        | Effect::Sacrifice { target, .. } => Some(target),
        _ => None,
    }
}

fn source_name(state: &GameState, source_id: ObjectId, ability: &ResolvedAbility) -> String {
    // A face-down source stays unnamed, whatever printed card created it.
    if state
        .objects
        .get(&source_id)
        .is_some_and(|obj| obj.face_down)
    {
        return "A face-down permanent".to_string();
    }
    ability
        .delayed_origin
        .as_ref()
        .map(|origin| origin.creator.face_name.clone())
        .filter(|name| !name.is_empty())
        .or_else(|| object_name(state, source_id))
        .unwrap_or_else(|| "A card".to_string())
}

fn effect_source_name(state: &GameState, ability: &ResolvedAbility) -> String {
    let name = source_name(state, ability.source_id, ability);
    if name == "A card" {
        "its source".to_string()
    } else {
        name
    }
}

fn object_name(state: &GameState, id: ObjectId) -> Option<String> {
    state
        .objects
        .get(&id)
        .map(|obj| obj.name.clone())
        .filter(|name| !name.is_empty())
}

/// The printed instruction, when the ability carries one, as a sentence.
fn printed_description(ability: &ResolvedAbility) -> Option<String> {
    let text = ability.description.as_deref()?.trim();
    if text.is_empty() {
        return None;
    }
    let mut text = capitalize(text);
    if !text.ends_with('.') {
        text.push('.');
    }
    Some(text)
}

fn subject_phrase(state: &GameState, objects: &[ObjectId]) -> String {
    // A card in a hidden zone reads as "that card", never "Hidden Card".
    let names: Vec<String> = objects
        .iter()
        .filter_map(|id| object_name(state, *id))
        .map(|name| {
            if name == HIDDEN_CARD_NAME {
                "that card".to_string()
            } else {
                name
            }
        })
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
        DelayedTriggerCondition::WhenLeavesPlay { .. } => {
            format!("When {subject} leaves the battlefield")
        }
        DelayedTriggerCondition::WhenLeavesPlayFiltered { lifetime, .. } => format!(
            "When {subject} leaves the battlefield{}",
            lifetime_suffix(lifetime)
        ),
        DelayedTriggerCondition::WhenDies { lifetime, .. } => {
            format!("When {subject} dies{}", lifetime_suffix(lifetime))
        }
        DelayedTriggerCondition::WhenDiesOrExiled { lifetime, .. } => format!(
            "When {subject} dies or is exiled{}",
            lifetime_suffix(lifetime)
        ),
        DelayedTriggerCondition::WhenEntersBattlefield { lifetime, .. } => {
            format!("When {subject} enters{}", lifetime_suffix(lifetime))
        }
        DelayedTriggerCondition::WheneverEvent { expiry, .. } => {
            format!("Whenever it happens {}", expiry_words(expiry))
        }
        DelayedTriggerCondition::WhenNextEvent { lifetime, .. } => match lifetime {
            DelayedTriggerLifetime::ThisTurn => "The next time it happens this turn".to_string(),
            DelayedTriggerLifetime::Persistent | DelayedTriggerLifetime::Reflexive => {
                "The next time it happens".to_string()
            }
        },
    }
}

/// What the trigger does, for the common delayed instructions. `None` for any
/// other effect; callers fall back to the printed text.
fn effect_phrase(ability: &ResolvedAbility, subject: &str) -> Option<String> {
    let base = match &ability.effect {
        Effect::ChangeZone { destination, .. } => match destination {
            Zone::Exile => format!("exile {subject}"),
            Zone::Battlefield => format!("return {subject} to the battlefield"),
            Zone::Hand => format!("return {subject} to its owner's hand"),
            Zone::Graveyard => format!("put {subject} into its owner's graveyard"),
            Zone::Library => format!("put {subject} into its owner's library"),
            _ => format!("move {subject}"),
        },
        Effect::Bounce { .. } => format!("return {subject} to its owner's hand"),
        // CR 701.8a: destroy.
        Effect::Destroy { .. } => format!("destroy {subject}"),
        // CR 701.21a: sacrifice.
        Effect::Sacrifice { .. } => format!("sacrifice {subject}"),
        // A payment instruction (a Pact's upkeep cost).
        Effect::PayCost { cost, .. } => match cost_text(cost) {
            Some(cost) => format!("pay {cost}"),
            None => "pay a cost".to_string(),
        },
        _ => return None,
    };
    let mut text = base;
    if let Some(rider) = ability.sub_ability.as_deref().and_then(rider_phrase) {
        text.push_str(rider);
    }
    Some(text)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::zones::create_object;
    use crate::types::ability::QuantityExpr;
    use crate::types::identifiers::CardId;

    fn destroy(targets: Vec<TargetRef>, source: ObjectId) -> ResolvedAbility {
        ResolvedAbility::new(
            Effect::Destroy {
                target: TargetFilter::Any,
                cant_regenerate: false,
            },
            targets,
            source,
            PlayerId(0),
        )
    }

    #[test]
    fn the_watched_object_and_the_acted_on_object_keep_their_own_names() {
        let mut state = GameState::new_two_player(0);
        let alpha = create_object(
            &mut state,
            CardId(1),
            PlayerId(0),
            "Alpha".into(),
            Zone::Battlefield,
        );
        let beta = create_object(
            &mut state,
            CardId(2),
            PlayerId(1),
            "Beta".into(),
            Zone::Battlefield,
        );
        let ability = destroy(vec![TargetRef::Object(beta)], alpha);
        let condition = DelayedTriggerCondition::WhenLeavesPlay { object_id: alpha };
        assert_eq!(
            delayed_trigger_text(&state, &condition, &ability),
            "When Alpha leaves the battlefield, destroy Beta."
        );
        assert_eq!(
            watched_objects(&state, &condition, &ability),
            vec![alpha, beta]
        );
    }

    #[test]
    fn a_turn_bounded_condition_says_this_turn_and_it_falls_back_to_the_watched_object() {
        let mut state = GameState::new_two_player(0);
        let alpha = create_object(
            &mut state,
            CardId(1),
            PlayerId(0),
            "Alpha".into(),
            Zone::Battlefield,
        );
        let ability = destroy(Vec::new(), ObjectId(999));
        let condition = DelayedTriggerCondition::WhenDies {
            filter: TargetFilter::SpecificObject { id: alpha },
            lifetime: DelayedTriggerLifetime::ThisTurn,
        };
        assert_eq!(
            delayed_trigger_text(&state, &condition, &ability),
            "When Alpha dies this turn, destroy Alpha."
        );
        assert_eq!(
            delayed_trigger_label(&condition, &ability),
            "Destroy when it dies this turn"
        );
    }

    #[test]
    fn a_card_in_a_hidden_zone_reads_as_that_card() {
        let mut state = GameState::new_two_player(0);
        let hidden = create_object(
            &mut state,
            CardId(1),
            PlayerId(0),
            HIDDEN_CARD_NAME.into(),
            Zone::Library,
        );
        let ability = destroy(vec![TargetRef::Object(hidden)], ObjectId(999));
        let condition = DelayedTriggerCondition::AtNextPhase { phase: Phase::End };
        assert_eq!(
            delayed_trigger_text(&state, &condition, &ability),
            "At the beginning of the next end step, destroy that card."
        );
    }

    #[test]
    fn an_unworded_effect_uses_its_printed_text() {
        let mut state = GameState::new_two_player(0);
        let source = create_object(
            &mut state,
            CardId(1),
            PlayerId(0),
            "Alpha".into(),
            Zone::Battlefield,
        );
        let mut ability = ResolvedAbility::new(
            Effect::Draw {
                count: QuantityExpr::Fixed { value: 1 },
                target: TargetFilter::Controller,
            },
            Vec::new(),
            source,
            PlayerId(0),
        );
        let condition = DelayedTriggerCondition::AtNextPhase { phase: Phase::End };
        assert_eq!(
            delayed_trigger_text(&state, &condition, &ability),
            "At the beginning of the next end step, Alpha's delayed ability resolves."
        );
        ability.description = Some("at the beginning of the next end step, draw a card".into());
        assert_eq!(
            delayed_trigger_text(&state, &condition, &ability),
            "At the beginning of the next end step, draw a card."
        );
        assert_eq!(
            delayed_trigger_label(&condition, &ability),
            "Triggers at end step"
        );
        assert_eq!(delayed_stack_description(&state, &ability), None);
    }
}
