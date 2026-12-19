//! Fork: a one-step preview of an activation, shared by the waiting holds.
//!
//! A hold rests on one premise: activating later reproduces activating now,
//! because nothing between now and then can use the result. Instead of
//! classifying abilities by shape, the holds play the activation out on a copy
//! of the game and read what changed:
//!
//! - [`play_out`] activates, answers each prompt ([`prompt_answer`]), and
//!   passes priority until the activation has resolved.
//! - [`changes_this_turn`] asks whether the result could be used before the
//!   opponent's end step. It lists what MAY change (the cost's mana, life and
//!   tapped noncreatures; the AI's library, and its hand on an opponent's
//!   turn; a new creature token that can't act yet) and treats any other
//!   difference as a change. Any doubt answers yes, and the search then judges
//!   the activation like any other play.
//!
//! The preview clones the game and runs the engine, so callers use it only for
//! the root decision.

use engine::ai_support::legal_actions_full;
use engine::game::engine::apply_as_current_for_simulation;
use engine::game::game_object::GameObject;
use engine::game::{mana_abilities, players};
use engine::types::ability::AbilityKind;
use engine::types::actions::GameAction;
use engine::types::card_type::CoreType;
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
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
            _ => prompt_answer(legal_actions_full(&sim).0)?,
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

/// The preview's answer to a prompt: "yes" to a "you may" (so the line with
/// the optional effect is the one judged), else the last legal answer that
/// doesn't cancel the activation (for a library search, the largest
/// selection, which finds a card whenever the library holds one).
fn prompt_answer(mut answers: Vec<GameAction>) -> Option<GameAction> {
    let accept = GameAction::DecideOptionalEffect { accept: true };
    if answers.contains(&accept) {
        return Some(accept);
    }
    answers.retain(|answer| !matches!(answer, GameAction::CancelCast));
    answers.pop()
}

/// Whether the activation's result could be used before the opponent's end
/// step, so waiting would not reproduce activating now. Only these may differ
/// after it resolves; anything else is a change:
///
/// - Its cost: the AI's life going down (CR 119.4) and noncreature permanents
///   of the AI's becoming tapped (CR 701.26a). A creature of the AI's becoming
///   tapped is a change: it could attack or block this turn (CR 508.1a,
///   CR 509.1a).
/// - The AI's library (a draw, a scry), and its hand only on an opponent's
///   turn: on its own turn a new card could be played this turn. Even then, a
///   drawn card the AI knew and could cast at instant speed is a change.
/// - New creature tokens of the AI's that can't act before the opponent's end
///   step: no haste (CR 302.6, CR 702.10) and no activated ability other than a
///   mana ability.
///
/// A trigger that saw the activation (CR 603.2) is a change, as is any new
/// continuous effect, delayed trigger, damage replacement (a prevention or
/// regeneration shield) or "next spell this turn" effect, the monarch or the
/// initiative changing hands, and any change to another player or another
/// zone. Permanents are compared on the fields a result can use (types,
/// colors, face, attachment, power, toughness, counters, damage, keywords,
/// abilities, replacement effects, tapped and controller).
///
/// Known gap: on the AI's own turn a new creature token could still be tapped
/// for convoke, crew a Vehicle or be sacrificed this turn; the hold assumes the
/// lent line doesn't need it.
pub(crate) fn changes_this_turn(
    before: &GameState,
    preview: &Preview,
    ai_player: PlayerId,
) -> bool {
    if preview.triggered {
        return true;
    }
    let after = &preview.after;
    if after.next_continuous_effect_id != before.next_continuous_effect_id
        || after.next_delayed_trigger_token != before.next_delayed_trigger_token
        || after.pending_damage_replacements != before.pending_damage_replacements
        // "The next spell you cast this turn ..." (CR 514.2: gone after cleanup).
        || after.pending_spell_cost_reductions != before.pending_spell_cost_reductions
        || after.pending_next_spell_modifiers != before.pending_next_spell_modifiers
        || after.monarch != before.monarch
        || after.initiative != before.initiative
        || after.exile != before.exile
        || after.command_zone != before.command_zone
        || !after.stack.is_empty()
    {
        return true;
    }

    let own_turn = !players::is_opponents_turn(before, ai_player);
    for (was, now) in before.players.iter().zip(after.players.iter()) {
        let mut expected = was.clone();
        if was.id == ai_player {
            if now.life <= was.life {
                expected.life = now.life;
                expected.life_lost_this_turn = now.life_lost_this_turn;
            }
            expected.library = now.library.clone();
            expected.has_drawn_this_turn = now.has_drawn_this_turn;
            expected.cards_drawn_this_turn = now.cards_drawn_this_turn;
            expected.cards_drawn_this_step = now.cards_drawn_this_step;
            if !own_turn {
                if drew_known_instant_speed_card(before, after, was, now, ai_player) {
                    return true;
                }
                expected.hand = now.hand.clone();
            }
        }
        if expected != *now {
            return true;
        }
    }

    for id in before.battlefield.iter() {
        let (Some(was), Some(now)) = (before.objects.get(id), after.objects.get(id)) else {
            return true;
        };
        let cost_tap = was.controller == ai_player
            && !was.card_types.core_types.contains(&CoreType::Creature)
            && !was.tapped;
        let unchanged = after.battlefield.contains(id)
            && was.controller == now.controller
            && (was.tapped == now.tapped || cost_tap)
            && was.card_types == now.card_types
            && was.color == now.color
            && was.face_down == now.face_down
            && was.attached_to == now.attached_to
            && was.damage_marked == now.damage_marked
            && was.power == now.power
            && was.toughness == now.toughness
            && was.counters == now.counters
            && was.keywords == now.keywords
            && was.abilities == now.abilities
            && was.replacement_definitions == now.replacement_definitions;
        if !unchanged {
            return true;
        }
    }
    after.battlefield.iter().any(|id| {
        !before.battlefield.contains(id)
            && !after
                .objects
                .get(id)
                .is_some_and(|object| waiting_creature_token(object, ai_player))
    })
}

/// A creature token of `ai_player`'s that can neither attack nor activate an
/// ability (other than for mana) before the opponent's end step.
fn waiting_creature_token(object: &GameObject, ai_player: PlayerId) -> bool {
    object.is_token
        && object.controller == ai_player
        && object.card_types.core_types.contains(&CoreType::Creature)
        && !object.has_keyword(&Keyword::Haste)
        && object.abilities.iter().all(|ability| {
            ability.kind != AbilityKind::Activated || mana_abilities::is_mana_ability(ability)
        })
}

/// Whether a card that came into the AI's hand from its library was one the
/// AI already knew there (CR 401.2: the library's order is hidden, but a card
/// it looked at or that a static lets it see is known, CR 701.20e), and can be
/// cast at instant speed: an instant (CR 304.1) or a card with flash
/// (CR 702.8a). Drawing it on the opponent's turn lets the AI cast it this
/// turn. An unknown card's identity is not read.
fn drew_known_instant_speed_card(
    before: &GameState,
    after: &GameState,
    was: &engine::types::player::Player,
    now: &engine::types::player::Player,
    ai_player: PlayerId,
) -> bool {
    let mut drawn = now
        .hand
        .iter()
        .filter(|id| !was.hand.contains(id) && was.library.contains(id))
        .peekable();
    if drawn.peek().is_none() {
        return false;
    }
    let hidden = engine::game::visibility::library_ids_hidden_from(before, ai_player);
    drawn.filter(|id| !hidden.contains(id)).any(|id| {
        after.objects.get(id).is_some_and(|obj| {
            obj.card_types.core_types.contains(&CoreType::Instant)
                || engine::game::keywords::has_flash(obj)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::game::scenario::{GameScenario, P0, P1};
    use engine::types::game_state::CastPaymentMode;
    use engine::types::mana::ManaColor;
    use engine::types::phase::Phase;

    /// Plays P0's artifact activation `oracle` out on `active`'s `phase` with three
    /// untapped Forests and a 2/2 of P0's, and reports whether it changes this turn.
    fn changes(oracle: &str, active: PlayerId, phase: Phase) -> bool {
        let mut scenario = GameScenario::new();
        scenario.at_phase(phase);
        let source = scenario.add_artifact_from_oracle(P0, "Source", oracle).id();
        scenario.add_creature(P0, "Bear", 2, 2);
        for _ in 0..3 {
            scenario.add_basic_land(P0, ManaColor::Green);
        }
        for _ in 0..4 {
            scenario.add_land_to_library_top(P0, "Forest");
            scenario.add_land_to_library_top(P1, "Forest");
        }
        let mut runner = scenario.build();
        let state = runner.state_mut();
        state.turn_number = 5;
        state.active_player = active;
        state.priority_player = P0;
        state.waiting_for = WaitingFor::Priority { player: P0 };
        let action = GameAction::ActivateAbility {
            source_id: source,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        };
        let preview = play_out(state, &action).expect("the activation plays out");
        changes_this_turn(state, &preview, P0)
    }

    #[test]
    fn a_draw_or_a_creature_token_on_the_opponents_turn_changes_nothing() {
        for oracle in [
            "{2}, {T}: Draw a card.",
            "{1}, {T}: Scry 1.",
            "{2}, {T}: Create a 1/1 blue Fish creature token.",
        ] {
            assert!(!changes(oracle, P1, Phase::PreCombatMain), "{oracle}");
        }
    }

    #[test]
    fn a_result_usable_this_turn_is_a_change() {
        for (oracle, active) in [
            // Treasure: mana this turn (sacrificed for it, so not a standing source).
            ("{T}: Create a Treasure token.", P1),
            // A creature that can attack now.
            (
                "{2}, {T}: Create a 1/1 red Goblin creature token with haste.",
                P0,
            ),
            // A regeneration shield on the AI's creature.
            ("{1}: Regenerate target creature you control.", P1),
            // A pump on the AI's creature.
            (
                "{1}: Target creature you control gets +1/+1 until end of turn.",
                P1,
            ),
            // Damage to the opponent.
            (
                "{2}, {T}: This artifact deals 1 damage to each opponent.",
                P1,
            ),
            // A discount that ends with the turn.
            (
                "{T}: The next creature spell you cast this turn costs {1} less to cast.",
                P0,
            ),
            // A card the AI could play on its own turn, also behind "you may".
            ("{2}, {T}: You may draw a card.", P0),
        ] {
            assert!(changes(oracle, active, Phase::PreCombatMain), "{oracle}");
        }
    }

    /// A draw on the opponent's upkeep, with an instant or a sorcery on top
    /// of the AI's library that the AI knows or doesn't, and reports whether
    /// it changes this turn.
    fn draw_onto(is_instant: bool, known: bool) -> bool {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::Upkeep);
        let source = scenario
            .add_artifact_from_oracle(P0, "Source", "{2}, {T}: Draw a card.")
            .id();
        for _ in 0..3 {
            scenario.add_basic_land(P0, ManaColor::Green);
        }
        for _ in 0..4 {
            scenario.add_land_to_library_top(P0, "Forest");
            scenario.add_land_to_library_top(P1, "Forest");
        }
        scenario.add_spell_to_library_top(P0, "Top Spell", is_instant);
        let mut runner = scenario.build();
        let state = runner.state_mut();
        state.turn_number = 5;
        state.active_player = P1;
        state.priority_player = P0;
        state.waiting_for = WaitingFor::Priority { player: P0 };
        state.players[P0.0 as usize].can_look_at_top_of_library = known;
        let action = GameAction::ActivateAbility {
            source_id: source,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        };
        let preview = play_out(state, &action).expect("the activation plays out");
        changes_this_turn(state, &preview, P0)
    }

    /// CR 401.2 + CR 701.20e: drawing an instant the AI knows is on top lets
    /// it cast that instant this turn, so the draw is a change. A card it
    /// doesn't know, or a known sorcery, is not.
    #[test]
    fn drawing_a_known_instant_on_the_opponents_turn_is_a_change() {
        assert!(draw_onto(true, true), "known instant");
        assert!(
            !draw_onto(true, false),
            "unknown card: its identity isn't read"
        );
        assert!(
            !draw_onto(false, true),
            "known sorcery: not castable this turn"
        );
    }
}
