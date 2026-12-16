//! What it costs to tap a permanent now, and what keeping mana open is worth.
//!
//! One pricing authority for every decision that taps a permanent to pay for
//! something: Harmonize's optional tap, convoke and improvise, tapping a
//! creature for mana, "tap an untapped creature or artifact you control" costs,
//! and crew and saddle. A tap gives up:
//!
//! * CR 508.1a: a tapped creature can't be declared as an attacker, so a tap
//!   before the controller's attack declaration gives up that attack.
//! * CR 509.1a: a tapped creature can't block, and CR 502.3 untaps it only in
//!   its controller's untap step, so a tap also gives up blocking in the
//!   opponents' combats that come before then.
//! * CR 106.1: a mana source tapped for something other than its mana gives up
//!   that mana this turn.
//!
//! Attacks are measured for the whole team at once ([`damage_through`]): the
//! opponents' untapped creatures are assigned to the attackers they can stop,
//! one blocker per attacker (more for menace), biggest attacker first. A
//! creature's attack is worth what the team's damage drops by without it, so a
//! creature that a wall would stop still costs something to tap when the wall
//! would then stop another attacker instead. The evaluator reads the same
//! measure after a tap ([`forfeited_attack_damage`]). It reads current power,
//! which already includes until-end-of-turn pumps: a creature that was just
//! pumped costs more to tap, because the pump is lost with the attack.
//!
//! Policies work in card units (the score contract: 1.0 is one card), so the
//! pricing converts damage through the evaluator's own learned weights: life
//! over hand size. The evaluator prices it at its life weight directly.

use std::collections::{HashMap, HashSet};

use engine::game::combat::{
    attack_forfeited_by_tap, attacker_declaration_pending_for, can_block_pair_with_precomputed,
    collect_block_restriction_statics, collect_blocker_allowed_statics,
    collect_blocker_restriction_statics, is_on_attacking_team,
    min_blockers_required_from_precomputed, BlockRestrictions,
};
use engine::game::functioning_abilities::static_kind_present;
use engine::game::players;
use engine::types::ability::StaticDefinition;
use engine::types::card_type::CoreType;
use engine::types::game_state::GameState;
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::statics::StaticModeKind;
use engine::types::zones::Zone;

use crate::context::AiContext;
use crate::zone_eval::{available_mana, is_ready_mana_source, ZoneWeights};

/// Blocking legality on one board, with the static scans done once.
struct BlockLegality<'s> {
    state: &'s GameState,
    blocker_restriction: Vec<(ObjectId, StaticDefinition)>,
    block_restriction: BlockRestrictions<'s>,
    blocker_allowed: Vec<(ObjectId, StaticDefinition)>,
    shadow: bool,
}

impl<'s> BlockLegality<'s> {
    fn new(state: &'s GameState) -> Self {
        Self {
            state,
            blocker_restriction: collect_blocker_restriction_statics(state),
            block_restriction: collect_block_restriction_statics(state),
            blocker_allowed: collect_blocker_allowed_statics(state),
            shadow: static_kind_present(state, StaticModeKind::CanBlockShadow),
        }
    }

    /// CR 509.1b: whether `blocker` may block `attacker` (menace aside).
    fn can_block(&self, blocker: ObjectId, attacker: ObjectId) -> bool {
        can_block_pair_with_precomputed(
            self.state,
            blocker,
            attacker,
            &self.blocker_restriction,
            &self.block_restriction,
            &self.blocker_allowed,
            self.shadow,
        )
    }

    /// CR 702.111b + CR 509.1b: how many creatures must block `attacker`.
    fn blockers_needed(&self, attacker: ObjectId) -> usize {
        min_blockers_required_from_precomputed(self.state, attacker, &self.block_restriction)
            as usize
    }
}

/// The player's creatures that could still attack this turn, split by whether
/// they are untapped now (`ready`) or were tapped while their attack
/// declaration was still ahead (`forfeited`). A creature that already attacked
/// this turn was tapped by attacking (CR 508.1f), not by a cost, so it has
/// given nothing up.
struct AttackCandidates {
    ready: Vec<ObjectId>,
    forfeited: Vec<ObjectId>,
}

fn attack_candidates(state: &GameState, player: PlayerId) -> AttackCandidates {
    let mut candidates = AttackCandidates {
        ready: Vec::new(),
        forfeited: Vec::new(),
    };
    if !is_on_attacking_team(state, player) {
        return candidates;
    }
    for &id in &state.battlefield {
        let Some(obj) = state.objects.get(&id) else {
            continue;
        };
        if obj.controller != player
            || !obj.card_types.core_types.contains(&CoreType::Creature)
            || obj.power.unwrap_or(0) <= 0
        {
            continue;
        }
        if !obj.tapped {
            if attacker_declaration_pending_for(state, id) {
                candidates.ready.push(id);
            }
        } else if !state.creatures_attacked_this_turn.contains(&id)
            && attack_forfeited_by_tap(state, id)
        {
            candidates.forfeited.push(id);
        }
    }
    candidates
}

/// Damage `attackers` would get through if they all attacked, counting
/// lifelink's life as damage (both move the life differential by the same
/// amount): power, twice with double strike (CR 702.4b), and again with
/// lifelink (CR 702.15b). CR 509.1a: each untapped opposing creature can block
/// one attacker, and an attacker is stopped when enough of them can block it
/// (CR 702.111b: two for menace) and one survives its damage.
fn damage_through(
    state: &GameState,
    legality: &BlockLegality<'_>,
    player: PlayerId,
    attackers: &[ObjectId],
) -> f64 {
    let opponents = players::opponents(state, player);
    let mut blockers: Vec<(ObjectId, i32)> = state
        .battlefield
        .iter()
        .filter_map(|&id| {
            let o = state.objects.get(&id)?;
            (opponents.contains(&o.controller)
                && !o.tapped
                && o.card_types.core_types.contains(&CoreType::Creature))
            .then(|| (id, o.toughness.unwrap_or(0)))
        })
        .collect();
    // The smallest wall that stops an attacker is the one assigned to it.
    blockers.sort_by_key(|&(id, toughness)| (toughness, id));

    let mut ranked: Vec<(ObjectId, i32, f64)> = attackers
        .iter()
        .filter_map(|&id| {
            let obj = state.objects.get(&id)?;
            let power = obj.power.unwrap_or(0);
            if power <= 0 {
                return None;
            }
            let strikes = if obj.has_keyword(&Keyword::DoubleStrike) {
                2
            } else {
                1
            };
            let lifelink = if obj.has_keyword(&Keyword::Lifelink) {
                2.0
            } else {
                1.0
            };
            let damage = power * strikes;
            Some((id, damage, f64::from(damage) * lifelink))
        })
        .collect();
    ranked.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));

    // An attacker is stopped by a blocker that can block it and survives its
    // damage (a wall). Attackers that one creature can block are matched to
    // walls first, biggest first, each taking a wall only if every attacker
    // already stopped can still be (an augmenting path): that stops the most
    // damage there is to stop, whichever walls are shared between them.
    let walls_for = |attacker: ObjectId, damage: i32| -> Vec<ObjectId> {
        blockers
            .iter()
            .filter(|&&(blocker, toughness)| {
                toughness > damage && legality.can_block(blocker, attacker)
            })
            .map(|&(blocker, _)| blocker)
            .collect()
    };
    let (single, multi): (Vec<_>, Vec<_>) = ranked
        .into_iter()
        .partition(|&(attacker, _, _)| legality.blockers_needed(attacker) <= 1);
    let single_walls: Vec<Vec<ObjectId>> = single
        .iter()
        .map(|&(attacker, damage, _)| walls_for(attacker, damage))
        .collect();
    let mut matched: HashMap<ObjectId, usize> = HashMap::new();
    let mut total = 0.0;
    for (index, &(_, _, value)) in single.iter().enumerate() {
        let mut visited = HashSet::new();
        if !augment(index, &single_walls, &mut matched, &mut visited) {
            total += value;
        }
    }
    // CR 702.111b: menace (and "can't be blocked except by N or more") needs
    // that many blockers, one of them a wall, from the creatures left over.
    let mut used: HashSet<ObjectId> = matched.keys().copied().collect();
    for (attacker, damage, value) in multi {
        let needed = legality.blockers_needed(attacker);
        let able: Vec<(ObjectId, i32)> = blockers
            .iter()
            .copied()
            .filter(|&(blocker, _)| {
                !used.contains(&blocker) && legality.can_block(blocker, attacker)
            })
            .collect();
        match able.iter().find(|&&(_, toughness)| toughness > damage) {
            Some(&(wall, _)) if able.len() >= needed => {
                used.insert(wall);
                for &(other, _) in able.iter().filter(|&&(id, _)| id != wall).take(needed - 1) {
                    used.insert(other);
                }
            }
            _ => total += value,
        }
    }
    total
}

/// Finds a wall for attacker `index`, moving already-stopped attackers to
/// other walls where that frees one (Kuhn's augmenting path).
fn augment(
    index: usize,
    walls: &[Vec<ObjectId>],
    matched: &mut HashMap<ObjectId, usize>,
    visited: &mut HashSet<ObjectId>,
) -> bool {
    for &wall in &walls[index] {
        if !visited.insert(wall) {
            continue;
        }
        let free = match matched.get(&wall).copied() {
            None => true,
            Some(other) => augment(other, walls, matched, visited),
        };
        if free {
            matched.insert(wall, index);
            return true;
        }
    }
    false
}

/// Damage `player`'s attacks this turn lost because creatures that would make
/// them are tapped while their attack declaration is still ahead: the team's
/// damage with those creatures untapped, less its damage without them. The
/// evaluator subtracts it from the life differential.
pub(crate) fn forfeited_attack_damage(state: &GameState, player: PlayerId) -> f64 {
    let candidates = attack_candidates(state, player);
    if candidates.forfeited.is_empty() {
        return 0.0;
    }
    let legality = BlockLegality::new(state);
    let all: Vec<ObjectId> = candidates
        .ready
        .iter()
        .chain(&candidates.forfeited)
        .copied()
        .collect();
    (damage_through(state, &legality, player, &all)
        - damage_through(state, &legality, player, &candidates.ready))
    .max(0.0)
}

/// Prices taps for one player in one game state.
pub(crate) struct TapPricing<'a> {
    state: &'a GameState,
    player: PlayerId,
    context: &'a AiContext,
    legality: BlockLegality<'a>,
    /// The player's untapped creatures that can still attack this turn.
    ready: Vec<ObjectId>,
    /// Damage `ready` gets through together.
    team_damage: f64,
    /// Card value of one point of damage, from the evaluator's weights.
    damage_value: f64,
}

impl<'a> TapPricing<'a> {
    pub(crate) fn new(state: &'a GameState, player: PlayerId, context: &'a AiContext) -> Self {
        let weights = context.adjusted_weights.for_turn(state.turn_number);
        let damage_value = if weights.hand_size > 0.0 {
            (weights.life / weights.hand_size).max(0.0)
        } else {
            0.0
        };
        let legality = BlockLegality::new(state);
        let ready = attack_candidates(state, player).ready;
        let team_damage = damage_through(state, &legality, player, &ready);
        Self {
            state,
            player,
            context,
            legality,
            ready,
            team_damage,
            damage_value,
        }
    }

    /// Card value given up by tapping `object` for something other than its
    /// own mana: its combat ([`Self::combat_cost`]) or, for a mana source, the
    /// mana it would have made this turn, whichever is worth more. Attacking,
    /// blocking and tapping for mana each tap it, so it could do only one.
    pub(crate) fn cost(&self, object: ObjectId) -> f64 {
        let mana = if self.is_ready_mana_source(object) {
            mana_kept_value(self.state, self.player, self.context, None, 1, 1)
        } else {
            0.0
        };
        self.combat_cost(object).max(mana)
    }

    /// Whether `object` is the player's untapped mana source that can add mana now.
    pub(crate) fn is_ready_mana_source(&self, object: ObjectId) -> bool {
        self.state.objects.get(&object).is_some_and(|obj| {
            obj.zone == Zone::Battlefield
                && obj.controller == self.player
                && is_ready_mana_source(obj)
        })
    }

    /// Card value of the combat that tapping `object` now gives up. Zero for
    /// anything that is not one of the player's untapped creatures.
    pub(crate) fn combat_cost(&self, object: ObjectId) -> f64 {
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
        let attack = self.attack_value(object);
        if attack <= 0.0 {
            return block;
        }
        // CR 702.20b: vigilance attacks without tapping, so it keeps both. Any
        // other attacker taps to attack and gives up its block anyway.
        if obj.has_keyword(&Keyword::Vigilance) {
            attack + block
        } else {
            attack.max(block)
        }
    }

    /// CR 508.1a: what the team's attack loses without this creature, in card units.
    fn attack_value(&self, object: ObjectId) -> f64 {
        if !self.ready.contains(&object) {
            return 0.0;
        }
        let without: Vec<ObjectId> = self
            .ready
            .iter()
            .copied()
            .filter(|&id| id != object)
            .collect();
        let lost =
            self.team_damage - damage_through(self.state, &self.legality, self.player, &without);
        lost.max(0.0) * self.damage_value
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
                (power < toughness || under_pressure) && self.legality.can_block(object, attacker)
            })
            .map(|&(_, power)| power)
            .max()
            .unwrap_or(0);
        f64::from(prevented) * self.damage_value
    }

    /// CR 502.3 + CR 509.1a: whether an opponent's combat, in which this player
    /// can block, comes before the player's next untap step. On the player's
    /// team's own turn, every opponent's next combat does. On an opponent's
    /// turn, a later opponent's combat does too, unless the player's team takes
    /// the next turn (CR 101.4 turn order); then only this turn's, while its
    /// blockers aren't declared yet.
    fn blocks_ahead_before_untap(&self) -> bool {
        if is_on_attacking_team(self.state, self.player) {
            return true;
        }
        if players::opponents(self.state, self.player).contains(&self.next_turn_player()) {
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

impl TapPricing<'_> {
    /// CR 805.4: the first player after the active player, in turn
    /// order, who is not on the active player's team. Teammates who share a
    /// turn take it together, so the next turn is the next team's.
    fn next_turn_player(&self) -> PlayerId {
        let active = self.state.active_player;
        let opponents_of_active = players::opponents(self.state, active);
        let mut next = players::next_player_in_turn_order(self.state, active);
        for _ in 0..self.state.players.len() {
            if next == active || opponents_of_active.contains(&next) {
                break;
            }
            next = players::next_player_in_turn_order(self.state, next);
        }
        next
    }
}

/// Card value of having `kept` more mana open after paying `still_to_pay` more
/// mana this turn: the hand cards (other than `spell`) that become castable
/// this turn only because of the kept mana, each worth the evaluator's own
/// castable-this-turn bonus for the deck's archetype. `still_to_pay` counts
/// against all available mana, the pool included.
pub(crate) fn mana_kept_value(
    state: &GameState,
    player: PlayerId,
    context: &AiContext,
    spell: Option<ObjectId>,
    still_to_pay: u32,
    kept: u32,
) -> f64 {
    if kept == 0 {
        return 0.0;
    }
    let weights = ZoneWeights::for_archetype(context.deck_profile.archetype);
    // Kept mana pays any shortfall first; only what is left over is open.
    let available = available_mana(state, player);
    let without = available.saturating_sub(still_to_pay);
    let with = (available + kept).saturating_sub(still_to_pay);
    let enabled = state.players[player.0 as usize]
        .hand
        .iter()
        .filter(|&&id| Some(id) != spell)
        .filter_map(|id| state.objects.get(id))
        .filter(|obj| !obj.card_types.core_types.contains(&CoreType::Land))
        .filter(|obj| {
            let value = obj.mana_cost.mana_value();
            value > without && value <= with
        })
        .count();
    enabled as f64 * weights.castable_bonus
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::game::scenario::{GameScenario, P0, P1};
    use engine::types::game_state::ExtraPhase;
    use engine::types::identifiers::ExtraPhaseId;
    use engine::types::phase::{PhaseGroup, TurnSegment};

    /// Builds P0's main phase 1 with `attackers` (power, toughness) and P1's
    /// `walls`, and returns the state with P0's creature ids.
    fn board(
        phase: Phase,
        attackers: &[(i32, i32, Option<Keyword>)],
        walls: &[(i32, i32)],
    ) -> (GameState, Vec<ObjectId>) {
        let mut scenario = GameScenario::new();
        scenario.at_phase(phase);
        let ids = attackers
            .iter()
            .enumerate()
            .map(|(i, &(power, toughness, ref keyword))| {
                let mut creature =
                    scenario.add_creature(P0, &format!("Attacker {i}"), power, toughness);
                if let Some(keyword) = keyword {
                    creature.with_keyword(keyword.clone());
                }
                creature.id()
            })
            .collect();
        for (i, &(power, toughness)) in walls.iter().enumerate() {
            scenario.add_creature(P1, &format!("Wall {i}"), power, toughness);
        }
        let mut state = scenario.build().state().clone();
        state.active_player = P0;
        (state, ids)
    }

    fn tap(state: &mut GameState, id: ObjectId) {
        state.objects.get_mut(&id).unwrap().tapped = true;
    }

    /// CR 509.1a: one blocker stops one attacker. Of three 2/2s facing one
    /// 0/4, two get through, so tapping any one of them gives up 2 damage
    /// even though the wall could stop each of them alone.
    #[test]
    fn one_wall_stops_only_one_attacker() {
        let (mut state, ids) = board(
            Phase::PreCombatMain,
            &[(2, 2, None), (2, 2, None), (2, 2, None)],
            &[(0, 4)],
        );
        assert_eq!(forfeited_attack_damage(&state, P0), 0.0);
        tap(&mut state, ids[0]);
        assert_eq!(forfeited_attack_damage(&state, P0), 2.0);
        tap(&mut state, ids[1]);
        assert_eq!(
            forfeited_attack_damage(&state, P0),
            4.0,
            "with one 2/2 left, the wall stops it, so both taps cost 2 each"
        );
    }

    /// Walls are shared out to stop the most damage: the reach 0/4 takes the
    /// flyer and the 0/5 the 3/3, so neither attack gets through and tapping
    /// either gives nothing up.
    #[test]
    fn walls_go_where_they_stop_the_most_damage() {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        let ground = scenario.add_creature(P0, "Ground", 3, 3).id();
        let flyer = {
            let mut flyer = scenario.add_creature(P0, "Flyer", 2, 2);
            flyer.with_keyword(Keyword::Flying);
            flyer.id()
        };
        scenario
            .add_creature(P1, "Reach Wall", 0, 4)
            .with_keyword(Keyword::Reach);
        scenario.add_creature(P1, "Tall Wall", 0, 5);
        let mut state = scenario.build().state().clone();
        state.active_player = P0;
        let legality = BlockLegality::new(&state);
        assert_eq!(damage_through(&state, &legality, P0, &[ground, flyer]), 0.0);
        tap(&mut state, flyer);
        assert_eq!(forfeited_attack_damage(&state, P0), 0.0);
    }

    /// CR 702.111b: menace needs two blockers, so a lone wall doesn't stop it.
    #[test]
    fn a_lone_wall_does_not_stop_menace() {
        let (mut state, ids) = board(
            Phase::PreCombatMain,
            &[(3, 3, Some(Keyword::Menace))],
            &[(0, 4)],
        );
        tap(&mut state, ids[0]);
        assert_eq!(forfeited_attack_damage(&state, P0), 3.0);

        let (mut walled, ids) = board(
            Phase::PreCombatMain,
            &[(3, 3, Some(Keyword::Menace))],
            &[(0, 4), (0, 1)],
        );
        tap(&mut walled, ids[0]);
        assert_eq!(
            forfeited_attack_damage(&walled, P0),
            0.0,
            "two blockers, one of them a wall, stop it"
        );
    }

    /// CR 508.1f: a creature that attacked was tapped by attacking, not by a
    /// cost. With an extra combat ahead it has given nothing up; a creature
    /// tapped without attacking has.
    #[test]
    fn an_attacker_tapped_by_attacking_forfeits_nothing_before_an_extra_combat() {
        let (mut state, ids) = board(Phase::PostCombatMain, &[(3, 3, None), (2, 2, None)], &[]);
        state.extra_phases.push(ExtraPhase {
            anchor: Phase::PostCombatMain,
            segment: TurnSegment::Phase(PhaseGroup::Combat),
            attacker_restriction: None,
            attacker_restriction_source: None,
            id: ExtraPhaseId::default(),
        });
        tap(&mut state, ids[0]);
        state.creatures_attacked_this_turn.insert(ids[0]);
        assert_eq!(forfeited_attack_damage(&state, P0), 0.0);
        tap(&mut state, ids[1]);
        assert_eq!(
            forfeited_attack_damage(&state, P0),
            2.0,
            "reach: the creature tapped without attacking still counts"
        );
    }
}
