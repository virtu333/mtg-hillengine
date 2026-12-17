//! Fork: hold an instant-speed activation for the opponent's end step when nothing this turn can
//! use what it does.
//!
//! Report (team game, 2026-12-15): a UW Control bot activated Fountainport's
//! "{3}, {T}, Pay 1 life: Create a 1/1 blue Fish creature token" in its own main
//! phase. A player holds that mana through the opponent's turn and makes the Fish
//! at the opponent's end step: the mana stays up for instants (and as a bluff)
//! the whole turn, and the Fish arrives in time to attack on the AI's next turn
//! all the same (CR 302.6: it only needs to be under the AI's control since that
//! turn began). The same holds for drawing a card, scrying, and anything else
//! whose result nothing uses before then.
//!
//! Upstream `ActivationPatience` holds activations only in the AI's own upkeep
//! and draw step, so nothing priced this. `ActivationPatiencePolicy::verdict` applies
//! its usual penalty, which the search applies at full strength at the root while
//! lending the activation's line to PassPriority (`search::lend_deferral_witness`).
//! The lend is sound for the same reason as there: CR 117.1b keeps the activation on
//! offer, and nothing the AI does in between depends on its result.
//!
//! Which activations wait is not read from their shape. The activation is played
//! out on a copy of the game ([`super::activation_preview`]), and it waits only when
//! nothing in the result is usable before the opponent's end step. The ability must
//! also be one the end step can repeat ([`repeats_at_end_step`]).
//!
//! The windows: every priority with an empty stack, except the end step of an
//! opponent's turn, where it is released, and every combat step on either turn,
//! where a result can be needed at once (a blocker, CR 509.1a, or a shield), so
//! the search decides on its own. On the AI's own turn it holds
//! only after its draw step (upstream's upkeep and draw windows answer before
//! it) and once nothing on offer is limited to that turn (a land, a
//! sorcery-speed play), because the lent line could go on to one.

use engine::ai_support::CandidateAction;
use engine::game::players;
use engine::types::ability::ActivationRestriction;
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
    // CR 506.1: combat is where an activation's result is most likely to be needed (a
    // regeneration or prevention shield, a blocker), so every combat step is left to the
    // search, on either player's turn.
    if (Phase::BeginCombat..=Phase::EndCombat).contains(&state.phase) {
        return false;
    }
    // A team's shared turn is the AI's own turn too.
    if !players::is_opponents_turn(state, ai_player) {
        // CR 504.1: before the AI's own draw, upstream's patience windows answer, since
        // an activation now can change what that draw takes (a scry or surveil) in ways
        // one played-out preview can't show.
        if state.phase <= Phase::Draw {
            return false;
        }
        return !candidates
            .iter()
            .any(|candidate| only_this_turn(state, &candidate.action));
    }
    state.phase != Phase::End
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

/// Whether the ability at `ability_index` of `source_id` can be activated at the opponent's end
/// step just as now: no activation restriction ("as a sorcery" can't wait for an end step, and
/// "only once each turn" would lose this turn's activation, CR 602.5b), no modes, and no
/// resolution condition on any part of it (`activation_patience`'s escape hatch 4): a
/// condition true now may be false at the end step. What it does is read by
/// playing it out ([`super::activation_preview`]), not from its shape.
pub(crate) fn repeats_at_end_step(
    state: &GameState,
    source_id: ObjectId,
    ability_index: usize,
) -> bool {
    state
        .objects
        .get(&source_id)
        .and_then(|object| object.abilities.get(ability_index))
        .is_some_and(|ability| {
            ability.activation_restrictions.is_empty()
                && ability.modal.is_none()
                && collect_scoped_nodes(ability, AbilityScope::Potential)
                    .iter()
                    .all(|node| node.condition.is_none())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::game::scenario::{GameScenario, P0, P1};

    fn holds_at(active: PlayerId, phase: Phase) -> bool {
        let mut scenario = GameScenario::new();
        scenario.at_phase(phase);
        let mut runner = scenario.build();
        let state = runner.state_mut();
        state.active_player = active;
        state.priority_player = P0;
        state.waiting_for = WaitingFor::Priority { player: P0 };
        holds_for_end_step(state, P0, &[])
    }

    /// Combat can need a result at once (a blocker, a shield), on either turn, and the
    /// opponent's end step is where the hold is released.
    #[test]
    fn released_in_combat_and_at_the_opponents_end_step() {
        for active in [P0, P1] {
            for phase in [
                Phase::BeginCombat,
                Phase::DeclareAttackers,
                Phase::DeclareBlockers,
                Phase::CombatDamage,
                Phase::EndCombat,
            ] {
                assert!(!holds_at(active, phase), "{active:?} {phase:?}");
            }
        }
        assert!(!holds_at(P1, Phase::End));
        assert!(holds_at(P1, Phase::PreCombatMain));
        assert!(holds_at(P0, Phase::PostCombatMain));
        // Before the AI's own draw the upstream windows answer.
        assert!(!holds_at(P0, Phase::Upkeep));
    }
}
