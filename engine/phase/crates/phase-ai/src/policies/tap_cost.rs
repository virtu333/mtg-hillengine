//! [`TapCostPolicy`]: scores payment choices with the shared tap pricing in
//! [`crate::tap_cost`].

use engine::game::casting::reduce_harmonize_cost_for_creature_power;
use engine::types::actions::GameAction;
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::player::PlayerId;

use crate::features::DeckFeatures;
use crate::tap_cost::{mana_kept_value, TapPricing};

use super::context::PolicyContext;
use super::registry::{DecisionKind, PolicyId, PolicyReason, PolicyVerdict, TacticalPolicy};

/// Scores the payment choices that tap a permanent: the Harmonize tap, convoke
/// and improvise, and tapping a creature for mana. Each is the mana it keeps
/// open ([`mana_kept_value`]) minus what the tap gives up ([`TapPricing::cost`]).
/// Paying with lands is the zero point.
pub struct TapCostPolicy;

impl TacticalPolicy for TapCostPolicy {
    fn id(&self) -> PolicyId {
        PolicyId::TapCost
    }

    fn decision_kinds(&self) -> &'static [DecisionKind] {
        &[
            DecisionKind::ActivateAbility,
            DecisionKind::ActivateManaAbility,
            DecisionKind::ManaPayment,
        ]
    }

    fn activation(
        &self,
        _features: &DeckFeatures,
        _state: &GameState,
        _player: PlayerId,
    ) -> Option<f32> {
        // activation-constant: every deck pays costs by tapping permanents.
        Some(1.0)
    }

    fn verdict(&self, ctx: &PolicyContext<'_>) -> PolicyVerdict {
        let Some(score) = tap_payment_score(ctx) else {
            return PolicyVerdict::neutral(PolicyReason::new("tap_cost_not_a_tap_payment"));
        };
        PolicyVerdict::score(score, PolicyReason::new("tap_cost_value"))
    }
}

fn tap_payment_score(ctx: &PolicyContext<'_>) -> Option<f64> {
    let pricing = || TapPricing::new(ctx.state, ctx.ai_player, ctx.context);
    match (&ctx.candidate.action, &ctx.decision.waiting_for) {
        // CR 702.180a: tapping a creature for harmonize lowers the generic part
        // of the cost by its power.
        (
            GameAction::HarmonizeTap {
                creature_id: Some(creature),
            },
            WaitingFor::HarmonizeTapChoice { pending_cast, .. },
        ) => {
            let power = ctx.state.objects.get(creature)?.power.unwrap_or(0).max(0) as u32;
            let reduced = reduce_harmonize_cost_for_creature_power(&pending_cast.cost, power);
            let saved = pending_cast
                .cost
                .mana_value()
                .saturating_sub(reduced.mana_value());
            // A mana creature tapped for harmonize doesn't make its own mana:
            // that one is not kept.
            let pricing = pricing();
            let lost = u32::from(pricing.is_ready_mana_source(*creature));
            let kept = mana_kept_value(
                ctx.state,
                ctx.ai_player,
                ctx.context,
                Some(pending_cast.object_id),
                pending_cast.cost.mana_value(),
                saved.saturating_sub(lost),
            );
            Some(kept - pricing.combat_cost(*creature))
        }
        // CR 702.51a / CR 702.126a: each convoke or improvise tap pays for one
        // mana of the spell, so one mana source stays untapped.
        (GameAction::TapForConvoke { object_id, .. }, _) => {
            let pending_cast = ctx.state.pending_cast.as_deref()?;
            // Owed against all available mana, the pool included (as
            // `mana_kept_value` counts it): the cost before the pool pays.
            let still_to_pay = pending_cast.cost.mana_value();
            // Convoking with a mana source spends the mana it would have made,
            // so it keeps nothing open.
            let pricing = pricing();
            let kept = if pricing.is_ready_mana_source(*object_id) {
                0.0
            } else {
                mana_kept_value(
                    ctx.state,
                    ctx.ai_player,
                    ctx.context,
                    Some(pending_cast.object_id),
                    still_to_pay,
                    1,
                )
            };
            Some(kept - pricing.combat_cost(*object_id))
        }
        // CR 605.3a: tapping a creature for mana instead of a land leaves the
        // same amount of mana open; only the creature's tap differs.
        (
            GameAction::TapLandForMana { selection } | GameAction::ActivateManaSource { selection },
            _,
        ) => Some(-pricing().combat_cost(selection.source.object_id)),
        _ => None,
    }
}
