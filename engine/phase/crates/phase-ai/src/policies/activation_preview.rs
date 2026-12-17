//! Fork: a one-step preview of an activation, shared by the waiting holds.
//!
//! A hold rests on one premise: activating later reproduces activating now,
//! because nothing between now and then can use the result. Instead of
//! classifying abilities by shape, the holds play the activation out on a copy
//! of the game and read what changed:
//!
//! - [`play_out`] activates, answers each prompt with the last legal answer
//!   (for a library search, the largest selection), and passes priority until
//!   the activation has resolved.
//! - [`changes_this_turn`] asks whether anything in the result is usable
//!   before the opponent's end step. It is coarse in the safe direction: any
//!   doubt answers yes, and the search then judges the activation like any
//!   other play.
//!
//! The preview clones the game and runs the engine, so callers use it only for
//! the root decision.

use engine::ai_support::legal_actions_full;
use engine::game::engine::apply_as_current_for_simulation;
use engine::game::players;
use engine::types::actions::GameAction;
use engine::types::card_type::CoreType;
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;

/// The game after an activation has resolved on a copy.
pub(crate) struct Preview {
    pub(crate) after: GameState,
    /// CR 603.2: something besides the activation went on the stack while it
    /// was paid for or resolved, so a trigger saw it now.
    pub(crate) triggered: bool,
}

/// Plays `action` (an activation) out on a copy of `state` until it has
/// resolved. `None` when the copy can't: the activation was refused, never
/// reached the stack, ended the game, or was still resolving or left a prompt
/// after the step cap.
pub(crate) fn play_out(state: &GameState, action: &GameAction) -> Option<Preview> {
    const MAX_STEPS: usize = 32;

    let mut sim = state.clone();
    let stack_before: Vec<ObjectId> = state.stack.iter().map(|entry| entry.id).collect();
    apply_as_current_for_simulation(&mut sim, action.clone()).ok()?;
    // The activation's stack entry, once its payment has put it there (an
    // activation with a mana cost can stop at a payment prompt first, CR 602.2b).
    let mut entry: Option<ObjectId> = None;
    let mut triggered = false;
    let still_resolving = |sim: &GameState, entry: ObjectId| {
        // CR 608.2: the entry leaves the stack as it starts resolving and is
        // done only when the resolution finishes, prompts included.
        sim.stack.iter().any(|stacked| stacked.id == entry)
            || sim
                .resolving_stack_entry
                .as_ref()
                .is_some_and(|resolving| resolving.id == entry)
    };
    for _ in 0..MAX_STEPS {
        let new_entries: Vec<ObjectId> = sim
            .stack
            .iter()
            .map(|stacked| stacked.id)
            .filter(|id| !stack_before.contains(id))
            .collect();
        if entry.is_none() {
            entry = new_entries.first().copied();
        }
        if let Some(entry) = entry {
            // Anything else new on the stack was put there by a trigger.
            if new_entries.iter().any(|id| *id != entry) {
                triggered = true;
            }
            if !still_resolving(&sim, entry) {
                break;
            }
        }
        let next = match &sim.waiting_for {
            // Priority with nothing of ours on the stack: the activation never
            // got there, so there is nothing to judge.
            WaitingFor::Priority { .. } if entry.is_none() => return None,
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::GameOver { .. } => return None,
            _ => legal_actions_full(&sim).0.pop()?,
        };
        apply_as_current_for_simulation(&mut sim, next).ok()?;
    }
    let entry = entry?;
    // Still resolving after the step cap, or a prompt left after it resolved
    // (a trigger choosing its target or its order).
    if still_resolving(&sim, entry) || !matches!(sim.waiting_for, WaitingFor::Priority { .. }) {
        return None;
    }
    Some(Preview {
        after: sim,
        triggered,
    })
}

/// Whether anything the activation did can be used before the opponent's end
/// step, so waiting for it would not reproduce activating now.
///
/// - A trigger saw it (CR 603.2).
/// - It touched an opponent: their life, hand, or any permanent of theirs.
/// - It cost or changed a creature of the AI's, which could attack or block
///   this turn (CR 508.1a, CR 509.1a), or changed any other permanent of the
///   AI's beyond tapping it (its types, power, toughness, counters, damage,
///   keywords or abilities): a land that becomes a creature can attack. Lands
///   tapped for its cost are what waiting keeps open, so they don't count.
/// - It gave the AI a permanent that acts this turn: an untapped mana source
///   (CR 106.1), or on the AI's own turn before combat a creature with haste
///   (CR 302.6, CR 702.10).
/// - On the AI's own turn before its end step, it put a card in the AI's hand,
///   which this turn could play.
pub(crate) fn changes_this_turn(
    before: &GameState,
    preview: &Preview,
    ai_player: PlayerId,
) -> bool {
    if preview.triggered {
        return true;
    }
    let after = &preview.after;

    for opponent in players::opponents(before, ai_player) {
        let (was, now) = (
            &before.players[opponent.0 as usize],
            &after.players[opponent.0 as usize],
        );
        if was.life != now.life || was.hand.len() != now.hand.len() {
            return true;
        }
    }
    let controlled_by = |state: &GameState, id: &ObjectId, player: PlayerId| {
        state
            .objects
            .get(id)
            .is_some_and(|object| object.controller == player)
    };
    // `tapped_counts`: whether becoming tapped is a change. A noncreature of the
    // AI's tapped for the cost is what waiting keeps open, so for those it isn't.
    let unchanged = |id: &ObjectId, tapped_counts: bool| match (
        before.objects.get(id),
        after.objects.get(id),
    ) {
        (Some(was), Some(now)) => {
            after.battlefield.contains(id)
                && was.controller == now.controller
                && (!tapped_counts || was.tapped == now.tapped)
                && was.card_types == now.card_types
                && was.keywords == now.keywords
                && was.abilities == now.abilities
                && was.damage_marked == now.damage_marked
                && was.power == now.power
                && was.toughness == now.toughness
                && was.counters == now.counters
        }
        _ => false,
    };
    for id in before.battlefield.iter() {
        let Some(object) = before.objects.get(id) else {
            continue;
        };
        let is_ours = object.controller == ai_player;
        let is_creature = object.card_types.core_types.contains(&CoreType::Creature);
        if !unchanged(id, !is_ours || is_creature) {
            return true;
        }
    }

    let own_turn = !players::is_opponents_turn(before, ai_player);
    for id in after.battlefield.iter() {
        if before.battlefield.contains(id) {
            continue;
        }
        let Some(object) = after.objects.get(id) else {
            continue;
        };
        if !controlled_by(after, id, ai_player) {
            return true;
        }
        if !object.tapped && crate::zone_eval::is_intrinsic_mana_source(object) {
            return true;
        }
        if own_turn
            && before.phase <= Phase::BeginCombat
            && object.card_types.core_types.contains(&CoreType::Creature)
            && object.has_keyword(&Keyword::Haste)
        {
            return true;
        }
    }

    let hand_grew = after.players[ai_player.0 as usize].hand.len()
        > before.players[ai_player.0 as usize].hand.len();
    own_turn && before.phase < Phase::End && hand_grew
}
