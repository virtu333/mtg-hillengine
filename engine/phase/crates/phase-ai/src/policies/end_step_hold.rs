//! Fork: hold an instant-speed creature-token maker for the opponent's end step.
//!
//! Report (team game, 2026-12-15): a UW Control bot activated Fountainport's
//! "{3}, {T}, Pay 1 life: Create a 1/1 blue Fish creature token" in its own main
//! phase. A player holds that mana through the opponent's turn and makes the Fish
//! at the opponent's end step: the mana stays up for instants (and as a bluff)
//! the whole turn, and the Fish arrives in time to attack on the AI's next turn
//! all the same (CR 302.6: it only needs to be under the AI's control since that
//! turn began).
//!
//! Upstream `ActivationPatience` holds activations only in the AI's own upkeep
//! and draw step, so nothing priced this. This module classifies the shape and
//! `ActivationPatiencePolicy::verdict` applies its usual penalty, which the search
//! applies at full strength at the root while lending the activation's line to
//! PassPriority (`search::lend_deferral_witness`). The lend is sound here for the
//! same reason as there: CR 117.1b keeps the activation on offer, and nothing the
//! AI does in between depends on a token it has no use for until its next turn.
//!
//! The shape, read from the ability's own definition:
//! - every node of its chain creates creature tokens, without haste and not
//!   entering attacking or blocking (a token that can attack or block now is a
//!   reason to make it now), or puts counters on the token it just created;
//! - it has no activation restriction at all: "as a sorcery" can't wait for an
//!   end step, and "only once each turn" would lose this turn's activation;
//! - it has no resolution condition (`activation_patience`'s escape hatch 4).
//!
//! The windows: every priority with an empty stack, except the end step of an
//! opponent's turn, where it is released, and an opponent's beginning of combat
//! and declare attackers steps, where a token made now can still block
//! (CR 509.1a), so the search decides on its own. On the AI's own turn it holds
//! only once nothing on offer is limited to that turn (a land, a sorcery-speed
//! play), because the lent line could go on to one. The source must not be a
//! creature, and the hold stands down when the AI is stabilizing, since a blocker
//! made early can matter more than mana held up.

use engine::ai_support::CandidateAction;
use engine::game::players;
use engine::types::ability::{AbilityDefinition, ActivationRestriction, Effect, TargetFilter};
use engine::types::actions::GameAction;
use engine::types::card_type::CoreType;
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;

use crate::ability_chain::{collect_scoped_nodes, AbilityScope};

/// Whether this priority is one where the AI should hold an end-step token maker.
///
/// On the AI's own turn the hold also needs passing to keep the line it is lent: no root action
/// that only this turn allows (a land, a sorcery-speed spell or activation), which the held
/// activation's continuation might go on to take.
pub(crate) fn holds_for_end_step(
    state: &GameState,
    ai_player: PlayerId,
    candidates: &[CandidateAction],
) -> bool {
    if !state.stack.is_empty() || !matches!(state.waiting_for, WaitingFor::Priority { .. }) {
        return false;
    }
    // A team's shared turn is the AI's own turn too.
    if !players::is_opponents_turn(state, ai_player) {
        return !candidates
            .iter()
            .any(|candidate| only_this_turn(state, &candidate.action));
    }
    !matches!(
        state.phase,
        Phase::End | Phase::BeginCombat | Phase::DeclareAttackers
    )
}

/// An action the opponent's end step can't repeat: a land (CR 305.1), a spell without instant
/// timing (CR 307.1, CR 117.1a, CR 702.8a), or an activation "only as a sorcery" (CR 602.5d).
fn only_this_turn(state: &GameState, action: &GameAction) -> bool {
    match action {
        GameAction::PlayLand { .. } => true,
        GameAction::CastSpell { object_id, .. } => {
            state.objects.get(object_id).is_some_and(|object| {
                !object.card_types.core_types.contains(&CoreType::Instant)
                    && !object.has_keyword(&Keyword::Flash)
            })
        }
        GameAction::ActivateAbility {
            source_id,
            ability_index,
            ..
        } => state
            .objects
            .get(source_id)
            .and_then(|object| object.abilities.get(*ability_index))
            .is_some_and(|ability| {
                ability
                    .activation_restrictions
                    .contains(&ActivationRestriction::AsSorcery)
            }),
        _ => false,
    }
}

/// Whether the ability at `ability_index` of `source_id` is an instant-speed maker of creature
/// tokens that can neither attack nor block before the opponent's end step would make them.
pub(crate) fn is_end_step_token_maker(
    state: &GameState,
    source_id: ObjectId,
    ability_index: usize,
) -> bool {
    // A creature that taps for it could attack or block instead, which waiting doesn't keep.
    state.objects.get(&source_id).is_some_and(|object| {
        !object.card_types.core_types.contains(&CoreType::Creature)
            && object
                .abilities
                .get(ability_index)
                .is_some_and(ability_is_end_step_token_maker)
    })
}

fn ability_is_end_step_token_maker(ability: &AbilityDefinition) -> bool {
    if !ability.activation_restrictions.is_empty() || ability.modal.is_some() {
        return false;
    }
    let nodes = collect_scoped_nodes(ability, AbilityScope::Potential);
    nodes
        .iter()
        .any(|node| is_waiting_creature_token(&node.effect))
        && nodes.iter().all(|node| {
            node.condition.is_none()
                && (is_waiting_creature_token(&node.effect)
                    || counters_on_the_created_token(&node.effect))
        })
}

/// A creature token that can neither attack nor block before an end step would bring it.
fn is_waiting_creature_token(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::Token {
            types,
            keywords,
            enters_attacking: false,
            enters_blocking: None,
            attach_to: None,
            ..
        } if types.iter().any(|t| t == "Creature") && !keywords.contains(&Keyword::Haste)
    )
}

/// "Create a 0/0 token, then put X +1/+1 counters on it" (CR 608.2c + CR 122.6) is the same
/// token as one that enters with them, so it is held the same way.
fn counters_on_the_created_token(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::PutCounter {
            target: TargetFilter::LastCreated,
            ..
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::types::ability::AbilityKind;

    fn ability_from(json: &str) -> AbilityDefinition {
        serde_json::from_str(json).expect("ability parses")
    }

    const FISH: &str = r#"{"kind":"Activated","effect":{"type":"Token","name":"Fish",
        "power":{"type":"Fixed","value":1},"toughness":{"type":"Fixed","value":1},
        "types":["Creature","Fish"],"colors":["Blue"],"keywords":[],"tapped":false,
        "count":{"type":"Fixed","value":1},"owner":{"type":"Controller"},
        "enters_attacking":false},
        "cost":{"type":"Composite","costs":[{"type":"Mana","cost":{"type":"Cost","shards":[],"generic":3}},
        {"type":"Tap"},{"type":"PayLife","amount":{"type":"Fixed","value":1}}]}}"#;

    #[test]
    fn fountainport_fish_is_an_end_step_token_maker() {
        let ability = ability_from(FISH);
        assert_eq!(ability.kind, AbilityKind::Activated);
        assert!(ability_is_end_step_token_maker(&ability));
    }

    #[test]
    fn a_hasty_or_noncreature_or_sorcery_speed_token_is_not() {
        let hasty = FISH.replace(r#""keywords":[]"#, r#""keywords":["Haste"]"#);
        assert!(!ability_is_end_step_token_maker(&ability_from(&hasty)));
        let treasure = FISH.replace(r#"["Creature","Fish"]"#, r#"["Artifact","Treasure"]"#);
        assert!(!ability_is_end_step_token_maker(&ability_from(&treasure)));
        let mut sorcery = ability_from(FISH);
        sorcery
            .activation_restrictions
            .push(engine::types::ability::ActivationRestriction::AsSorcery);
        assert!(!ability_is_end_step_token_maker(&sorcery));
    }
}
