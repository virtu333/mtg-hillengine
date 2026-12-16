//! What it costs to tap a permanent now, and what keeping mana open is worth.
//!
//! One pricing authority for every decision that taps a permanent to pay for
//! something: Harmonize's optional tap, convoke and improvise, tapping a
//! creature for mana, "tap an untapped creature you control" costs, and crew
//! and saddle. Tapping is not free when the permanent is a creature:
//!
//! * CR 508.1a: a tapped creature can't be declared as an attacker, so a tap
//!   before the controller's attack declaration gives up that attack.
//! * CR 509.1a: a tapped creature can't block, and CR 502.3 untaps it only in
//!   its controller's untap step, so a tap on its controller's own turn also
//!   gives up blocking on the opponents' turns that follow.
//!
//! [`attack_at_stake`] is the one measure of an attack, used both here before a
//! tap and by the evaluator after one ([`forfeited_attack_damage`], read by
//! `eval::evaluate_features`), so the search and the payment policies price
//! the same thing the same way. It reads current power, which already includes
//! until-end-of-turn pumps: a creature that was just pumped costs more to tap,
//! because the pump is lost with the attack. A creature with no attack worth
//! making (summoning sick, a defender, walled by a blocker it can't get past)
//! has nothing at stake, and costs at most its blocking value.
//!
//! Policies work in card units (the score contract: 1.0 is one card), so the
//! pricing converts damage through the evaluator's own learned weights: life
//! over hand size. The evaluator prices it at its life weight directly.

use engine::game::combat::{
    attack_forfeited_by_tap, attacker_declaration_pending_for, can_block_pair, is_on_attacking_team,
};
use engine::game::players;
use engine::types::card_type::CoreType;
use engine::types::game_state::GameState;
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::context::AiContext;
use crate::zone_eval::{available_mana, ZoneWeights};

/// Damage `object`'s attack would deal this turn, counting lifelink's life
/// as damage (both move the life differential by the same amount): its power,
/// twice over with double strike (CR 702.4b) and again with lifelink
/// (CR 702.15b). Zero when an untapped opposing creature can block it
/// (CR 509.1a) and survive, since that attack gets nothing through.
pub(crate) fn attack_at_stake(state: &GameState, object: ObjectId) -> f64 {
    let Some(obj) = state.objects.get(&object) else {
        return 0.0;
    };
    let power = obj.power.unwrap_or(0);
    if power <= 0 {
        return 0.0;
    }
    let opponents = players::opponents(state, obj.controller);
    let walled = state.battlefield.iter().any(|&id| {
        state.objects.get(&id).is_some_and(|blocker| {
            opponents.contains(&blocker.controller)
                && !blocker.tapped
                && blocker.card_types.core_types.contains(&CoreType::Creature)
                && blocker.toughness.unwrap_or(0) > power
                && can_block_pair(state, id, object)
        })
    });
    if walled {
        return 0.0;
    }
    let strikes = if obj.has_keyword(&Keyword::DoubleStrike) {
        2.0
    } else {
        1.0
    };
    let lifelink = if obj.has_keyword(&Keyword::Lifelink) {
        2.0
    } else {
        1.0
    };
    f64::from(power) * strikes * lifelink
}

/// Damage `player`'s attacks this turn lost because the creatures that would
/// make them are tapped while their attack declaration is still ahead
/// ([`attack_forfeited_by_tap`]). The evaluator subtracts it from the life
/// differential: those attacks were worth that much of the opponent's life.
/// Once attackers are declared it is zero, and the attack itself (or its
/// absence) shows in the life totals instead.
pub(crate) fn forfeited_attack_damage(state: &GameState, player: PlayerId) -> f64 {
    if !is_on_attacking_team(state, player) {
        return 0.0;
    }
    state
        .battlefield
        .iter()
        .filter(|&&id| {
            state.objects.get(&id).is_some_and(|obj| {
                obj.controller == player
                    && obj.tapped
                    && obj.card_types.core_types.contains(&CoreType::Creature)
            })
        })
        .filter(|&&id| attack_forfeited_by_tap(state, id))
        .map(|&id| attack_at_stake(state, id))
        .sum()
}

/// Prices taps for one player in one game state.
pub(crate) struct TapPricing<'a> {
    state: &'a GameState,
    player: PlayerId,
    /// Card value of one point of damage, from the evaluator's weights.
    damage_value: f64,
}

impl<'a> TapPricing<'a> {
    pub(crate) fn new(state: &'a GameState, player: PlayerId, context: &AiContext) -> Self {
        let weights = context.adjusted_weights.for_turn(state.turn_number);
        let damage_value = if weights.hand_size > 0.0 {
            (weights.life / weights.hand_size).max(0.0)
        } else {
            0.0
        };
        Self {
            state,
            player,
            damage_value,
        }
    }

    /// Card value given up by tapping `object` now. Zero for anything that is
    /// not one of the player's creatures on the battlefield.
    pub(crate) fn cost(&self, object: ObjectId) -> f64 {
        let Some(obj) = self.state.objects.get(&object) else {
            return 0.0;
        };
        if obj.zone != Zone::Battlefield
            || obj.controller != self.player
            || obj.tapped
            || !obj.card_types.core_types.contains(&CoreType::Creature)
        {
            return 0.0;
        }
        let block = self.block_value(object);
        if !self.would_attack(object) {
            return block;
        }
        let attack = self.attack_value(object);
        // CR 702.20b: vigilance attacks without tapping, so it keeps both. Any
        // other attacker taps to attack and gives up its block anyway.
        if obj.has_keyword(&Keyword::Vigilance) {
            attack + block
        } else {
            attack.max(block)
        }
    }

    /// CR 508.1a: the creature can still be declared as an attacker this turn
    /// and has an attack worth making.
    fn would_attack(&self, object: ObjectId) -> bool {
        is_on_attacking_team(self.state, self.player)
            && attacker_declaration_pending_for(self.state, object)
            && attack_at_stake(self.state, object) > 0.0
    }

    fn attack_value(&self, object: ObjectId) -> f64 {
        attack_at_stake(self.state, object) * self.damage_value
    }

    /// Damage the creature could prevent as a blocker before it untaps, in card
    /// units: the biggest opposing creature it can block and survive, or, when
    /// the opponents' board threatens lethal, the biggest one it can chump.
    fn block_value(&self, object: ObjectId) -> f64 {
        if !self.blocks_ahead_before_untap() {
            return 0.0;
        }
        let Some(obj) = self.state.objects.get(&object) else {
            return 0.0;
        };
        let toughness = obj.toughness.unwrap_or(0);
        let life = self.state.players[self.player.0 as usize].life;
        let opponents = players::opponents(self.state, self.player);
        let attackers: Vec<(ObjectId, i32)> = self
            .state
            .battlefield
            .iter()
            .filter_map(|&id| {
                let o = self.state.objects.get(&id)?;
                (opponents.contains(&o.controller)
                    && o.card_types.core_types.contains(&CoreType::Creature))
                .then(|| (id, o.power.unwrap_or(0)))
            })
            .filter(|&(_, power)| power > 0)
            .collect();
        let threatened: i32 = attackers.iter().map(|&(_, power)| power).sum();
        let under_pressure = threatened >= life;
        let prevented = attackers
            .iter()
            .filter(|&&(attacker, power)| {
                (power < toughness || under_pressure)
                    && can_block_pair(self.state, object, attacker)
            })
            .map(|&(_, power)| power)
            .max()
            .unwrap_or(0);
        f64::from(prevented) * self.damage_value
    }

    /// CR 502.3 + CR 509.1a: whether a declare-blockers step in which this
    /// player defends comes before the player's next untap step. On the
    /// player's own turn, every opponent's next combat does. On an opponent's
    /// turn, only that turn's combat, if blockers aren't declared yet.
    fn blocks_ahead_before_untap(&self) -> bool {
        if self.state.active_player == self.player {
            return true;
        }
        matches!(
            self.state.phase,
            Phase::Untap
                | Phase::Upkeep
                | Phase::Draw
                | Phase::PreCombatMain
                | Phase::BeginCombat
                | Phase::DeclareAttackers
        )
    }
}

/// Card value of having `kept` more mana open after paying for `spell`, when
/// `still_to_pay` mana of it is owed: the hand cards (other than the spell)
/// that become castable this turn only because of the kept mana, each worth the
/// evaluator's own castable-this-turn bonus for the deck's archetype.
pub(crate) fn mana_kept_value(
    state: &GameState,
    player: PlayerId,
    context: &AiContext,
    spell: ObjectId,
    still_to_pay: u32,
    kept: u32,
) -> f64 {
    if kept == 0 {
        return 0.0;
    }
    let weights = ZoneWeights::for_archetype(context.deck_profile.archetype);
    let without = available_mana(state, player).saturating_sub(still_to_pay);
    let with = without + kept;
    let enabled = state.players[player.0 as usize]
        .hand
        .iter()
        .filter(|&&id| id != spell)
        .filter_map(|id| state.objects.get(id))
        .filter(|obj| !obj.card_types.core_types.contains(&CoreType::Land))
        .filter(|obj| {
            let value = obj.mana_cost.mana_value();
            value > without && value <= with
        })
        .count();
    enabled as f64 * weights.castable_bonus
}
