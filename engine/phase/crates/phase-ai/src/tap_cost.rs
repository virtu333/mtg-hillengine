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
//! opponents' untapped creatures are shared out over the attackers they can
//! stop, one blocker per attacker (more for menace), so as to stop the most
//! damage. A
//! creature's attack is worth what the team's damage drops by without it, so a
//! creature that a wall would stop still costs something to tap when the wall
//! would then stop another attacker instead. The evaluator credits the same
//! measure to the attack still to come ([`pending_attack_damage`]). It reads current power,
//! which already includes until-end-of-turn pumps: a creature that was just
//! pumped costs more to tap, because the pump is lost with the attack.
//!
//! Policies work in card units (the score contract: 1.0 is one card), so the
//! pricing converts damage through the evaluator's own learned weights: life
//! over hand size. The evaluator prices it at its life weight directly.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use engine::game::combat::{
    attacker_declaration_pending_for, blockers_declared, can_block_pair_with_precomputed,
    collect_block_restriction_statics, collect_blocker_allowed_statics,
    collect_blocker_restriction_statics, combat_damage_ahead, is_on_attacking_team,
    min_blockers_required_from_precomputed, AttackTarget, AttackerInfo, BlockRestrictions,
    CombatState,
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

/// The combat in progress, from its attack declaration until its last combat
/// damage is dealt.
struct CombatInProgress<'s> {
    combat: &'s CombatState,
    /// CR 509.1h: once blockers are declared, which attackers are blocked is
    /// settled.
    blocks_declared: bool,
}

fn combat_in_progress(state: &GameState) -> Option<CombatInProgress<'_>> {
    let combat = state.combat.as_ref()?;
    combat_damage_ahead(state).then(|| CombatInProgress {
        combat,
        blocks_declared: blockers_declared(state),
    })
}

/// The player's untapped creatures that can still be declared as attackers
/// this turn, in this combat or in an additional one already scheduled.
fn ready_attackers(state: &GameState, player: PlayerId) -> Vec<ObjectId> {
    if !is_on_attacking_team(state, player) {
        return Vec::new();
    }
    state
        .battlefield
        .iter()
        .copied()
        .filter(|&id| {
            state.objects.get(&id).is_some_and(|obj| {
                obj.controller == player
                    && !obj.tapped
                    && obj.card_types.core_types.contains(&CoreType::Creature)
                    && obj.power.unwrap_or(0) > 0
            }) && attacker_declaration_pending_for(state, id)
        })
        .collect()
}

/// Damage an attack deals, split by where it moves the life differential.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct AttackDamage {
    /// Damage to opposing players.
    pub(crate) to_opponents: f64,
    /// What the attack's blocks cost the defender, in points of life
    /// ([`blocker_worth`]): the creatures they destroy, less the attackers
    /// destroyed in return.
    pub(crate) blockers_lost: f64,
    /// CR 702.15b: life the attackers' controller gains from lifelink, from
    /// damage to players and to the creatures and permanents in the way alike.
    pub(crate) life_gain: f64,
}

impl AttackDamage {
    /// How far the attack moves the life differential, whose opponent side is
    /// the average over `opponents` opponents: the damage reaches one of them,
    /// the life gain is the player's own.
    pub(crate) fn life_differential(self, opponents: usize) -> f64 {
        (self.to_opponents + self.blockers_lost) / opponents.max(1) as f64 + self.life_gain
    }

    fn add(self, other: Self) -> Self {
        Self {
            to_opponents: self.to_opponents + other.to_opponents,
            blockers_lost: self.blockers_lost + other.blockers_lost,
            life_gain: self.life_gain + other.life_gain,
        }
    }
}

/// Combat damage `id` has still to deal this combat, and whether it has
/// lifelink: power once, or twice with double strike (CR 702.4b). CR 702.7b:
/// after a first-strike combat damage step, only creatures that had neither
/// first strike nor double strike as it began, and creatures that have double
/// strike now, deal damage again.
fn damage_to_deal(
    state: &GameState,
    combat: Option<&CombatState>,
    id: ObjectId,
) -> Option<(i32, bool)> {
    let obj = state.objects.get(&id)?;
    let power = obj.power.unwrap_or(0);
    if power <= 0 {
        return None;
    }
    let double_strike = obj.has_keyword(&Keyword::DoubleStrike);
    let strikes = match combat.filter(|combat| combat.first_strike_done) {
        Some(combat) => {
            let struck_first = combat
                .first_strike_participants
                .as_ref()
                .is_some_and(|participants| participants.contains(&id));
            i32::from(double_strike || !struck_first)
        }
        None if double_strike => 2,
        None => 1,
    };
    (strikes > 0).then(|| (power * strikes, obj.has_keyword(&Keyword::Lifelink)))
}

/// Damage `attackers` would get through if they all attacked now, and the
/// opposing creatures the blocks would cost.
/// CR 509.1a: each untapped opposing creature can block one attacker, and an
/// attacker is stopped when enough of them block it (CR 702.111b: two for
/// menace). CR 510.1c: a blocked attacker divides its damage among its
/// blockers, so it kills the ones it can (CR 704.5g), the most valuable first.
/// A stopped lifelinker still gains its controller life from the damage it
/// deals the blockers (CR 702.15b).
fn damage_through(
    state: &GameState,
    legality: &BlockLegality<'_>,
    player: PlayerId,
    attackers: &[ObjectId],
) -> AttackDamage {
    let opponents = players::opponents(state, player);
    let blockers: Vec<ObjectId> = state
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            state.objects.get(id).is_some_and(|o| {
                opponents.contains(&o.controller)
                    && !o.tapped
                    && o.card_types.core_types.contains(&CoreType::Creature)
            })
        })
        .collect();

    let combat = state.combat.as_ref();
    let mut life_gain = 0.0;
    let mut ranked: Vec<(ObjectId, i32, f64)> = attackers
        .iter()
        .filter_map(|&id| {
            let (damage, lifelink) = damage_to_deal(state, combat, id)?;
            if lifelink {
                life_gain += f64::from(damage);
            }
            Some((id, damage, f64::from(damage)))
        })
        .collect();
    ranked.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
    let total_attack: f64 = ranked.iter().map(|&(_, _, value)| value).sum();

    let blocks = if blockers.len() <= EXACT_ALLOCATION_MAX_BLOCKERS {
        let worth: Vec<f64> = blockers
            .iter()
            .map(|&id| blocker_worth(state, id))
            .collect();
        let options: Vec<BlockOption> = ranked
            .iter()
            .map(|&(attacker, damage, value)| {
                let able = blockers
                    .iter()
                    .enumerate()
                    .filter(|&(_, &blocker)| legality.can_block(blocker, attacker))
                    .fold(0u32, |able, (bit, _)| able | 1 << bit);
                BlockOption::new(
                    state,
                    attacker,
                    damage,
                    value,
                    legality.blockers_needed(attacker).max(1),
                    able,
                    &blockers,
                )
            })
            .collect();
        // The defender blocks to lose the least: damage taken plus creatures
        // given up. When that leaves damage enough to kill it, it blocks to
        // stop the most damage instead (CR 104.3b), whatever it gives up.
        let cheapest = best_blocks(&options, &worth, 1.0);
        if total_attack - cheapest.stopped >= f64::from(lowest_life(state, &opponents)) {
            best_blocks(&options, &worth, SURVIVAL_DAMAGE_WEIGHT)
        } else {
            cheapest
        }
    } else {
        let mut sorted: Vec<(ObjectId, i32)> = blockers
            .iter()
            .map(|&id| (id, state.objects[&id].toughness.unwrap_or(0)))
            .collect();
        // The smallest wall that stops an attacker is the one assigned to it.
        sorted.sort_by_key(|&(id, toughness)| (toughness, id));
        Blocks {
            stopped: most_stopped_by_matching(&ranked, &sorted, legality),
            lost: 0.0,
        }
    };
    AttackDamage {
        to_opponents: (total_attack - blocks.stopped).max(0.0),
        blockers_lost: blocks.lost,
        life_gain,
    }
}

/// Damage `player`'s creatures would get through in an attack on a turn of
/// theirs still to come: every creature with power counts, tapped or newly
/// arrived (CR 502.3 untaps it, CR 302.6 lets it attack by then), against the
/// opposing creatures untapped now, which are the ones that stay untapped
/// until their controller's own untap step. The caller passes a state without
/// this turn's marked damage and combat ([`as_a_later_turn_meets_it`]).
fn standing_attack_damage(state: &GameState, player: PlayerId) -> AttackDamage {
    let attackers: Vec<ObjectId> = state
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            state.objects.get(id).is_some_and(|obj| {
                obj.controller == player
                    && obj.card_types.core_types.contains(&CoreType::Creature)
                    && obj.power.unwrap_or(0) > 0
                    // CR 702.3b: a creature with defender can't attack.
                    && !obj.has_keyword(&Keyword::Defender)
            })
        })
        .collect();
    if attackers.is_empty() {
        return AttackDamage::default();
    }
    damage_through(state, &BlockLegality::new(state), player, &attackers)
}

/// What a player one standing attack from death gives up, in evaluation
/// points: about the swing of losing the two best cards in hand, far inside
/// the terminal scores.
const CLOCK_SCALE: f64 = 14.0;

/// How close `damage` a turn brings a player at `life` to death: the share of
/// the life total it takes, squared, so that the last points of life count
/// for most (CR 104.3b: a player at 0 life loses).
fn clock_pressure(damage: f64, life: i32) -> f64 {
    if damage <= 0.0 {
        return 0.0;
    }
    let share = (damage / f64::from(life.max(1))).min(1.0);
    share * share
}

/// The board as an attack on a later turn meets it. CR 514.2: damage marked
/// on a permanent is removed in the cleanup step, so every creature is at its
/// full toughness; without this a burn spell that can't kill its target would
/// look like it took the target out of the race. CR 702.7b: who has already
/// dealt first-strike damage is a fact about this combat's damage steps and
/// says nothing about the next combat. The state is copied only when a
/// permanent has damage marked or a first-strike damage step has been dealt.
fn as_a_later_turn_meets_it(state: &GameState) -> Cow<'_, GameState> {
    let damaged = |id: &ObjectId| {
        state
            .objects
            .get(id)
            .is_some_and(|obj| obj.damage_marked > 0)
    };
    let struck_first = state
        .combat
        .as_ref()
        .is_some_and(|combat| combat.first_strike_done);
    if !struck_first && !state.battlefield.iter().any(damaged) {
        return Cow::Borrowed(state);
    }
    let mut later = state.clone();
    let ids: Vec<ObjectId> = later.battlefield.iter().copied().filter(damaged).collect();
    for id in ids {
        if let Some(obj) = later.objects.get_mut(&id) {
            obj.damage_marked = 0;
        }
    }
    later.combat = None;
    Cow::Owned(later)
}

/// Fork: the race, from `player`'s side, in evaluation points. The linear
/// life feature reads 1 life against four attackers as slightly behind; this
/// adds how much of each side's life the other side's standing attack takes
/// in one turn ([`standing_attack_damage`], blocks included). Only the board
/// is read, so nothing hidden enters it.
pub(crate) fn damage_clock_differential(state: &GameState, player: PlayerId) -> f64 {
    let opponents = players::opponents(state, player);
    if opponents.is_empty() {
        return 0.0;
    }
    let life_of = |id: PlayerId| state.players.get(id.0 as usize).map_or(0, |p| p.life);
    let state = &*as_a_later_turn_meets_it(state);
    let mine = standing_attack_damage(state, player).to_opponents;
    let on_them = clock_pressure(mine, lowest_life(state, &opponents));
    let theirs: f64 = opponents
        .iter()
        .map(|&opponent| {
            // CR 506.2: an opponent's attack is split among its own opponents;
            // against one player all of it can come here.
            standing_attack_damage(state, opponent).to_opponents
        })
        .sum();
    let on_me = clock_pressure(theirs, life_of(player));
    CLOCK_SCALE * (on_them - on_me)
}

/// Boards with at most this many opposing untapped creatures share them out
/// exactly ([`best_blocks`]); 2^8 sets of used blockers keep the search cheap
/// enough for the evaluator, which calls it at every leaf.
const EXACT_ALLOCATION_MAX_BLOCKERS: usize = 8;

/// How much more a point of damage stopped counts than a point of creatures
/// lost, when the damage would otherwise be lethal: enough that stopping more
/// damage always wins, with the creatures lost breaking ties.
const SURVIVAL_DAMAGE_WEIGHT: f64 = 1000.0;

/// The lowest life total among `opponents` (0 when there are none).
fn lowest_life(state: &GameState, opponents: &[PlayerId]) -> i32 {
    opponents
        .iter()
        .filter_map(|&id| state.players.get(id.0 as usize).map(|p| p.life))
        .min()
        .unwrap_or(0)
}

/// What losing creature `id` costs its controller, in points of life: the
/// evaluator's own price of a creature (its count, power and toughness
/// features) over its price of a point of life, at the learned weights for
/// this turn. The same opponent model for every caller, so the pending attack
/// the evaluator credits and the taps the policies price agree.
fn blocker_worth(state: &GameState, id: ObjectId) -> f64 {
    let Some(obj) = state.objects.get(&id) else {
        return 0.0;
    };
    let weights = crate::eval::EvalWeightSet::learned();
    let weights = weights.for_turn(state.turn_number);
    if weights.life <= 0.0 {
        return 0.0;
    }
    let power = f64::from(obj.power.unwrap_or(0).max(0));
    let toughness = f64::from(obj.toughness.unwrap_or(0).max(0));
    (weights.board_presence + weights.board_power * power + weights.board_toughness * toughness)
        / weights.life
}

/// Damage `attacker` must assign to `blocker` to destroy it: its toughness
/// less the damage already marked on it (CR 704.5g), or 1 from a deathtouch
/// source (CR 702.2c). `None` for an indestructible blocker, which damage
/// doesn't destroy (CR 702.12b).
fn damage_to_kill(state: &GameState, attacker: ObjectId, blocker: ObjectId) -> Option<i32> {
    let deathtouch = state
        .objects
        .get(&attacker)
        .is_some_and(|obj| obj.has_keyword(&Keyword::Deathtouch));
    damage_to_kill_by(state, blocker, deathtouch)
}

/// Damage that destroys creature `id`, from a source with or without
/// deathtouch; `None` when damage doesn't destroy it (CR 702.12b).
fn damage_to_kill_by(state: &GameState, id: ObjectId, deathtouch: bool) -> Option<i32> {
    let obj = state.objects.get(&id)?;
    if obj.has_keyword(&Keyword::Indestructible) {
        return None;
    }
    let remaining = obj.toughness.unwrap_or(0) - obj.damage_marked as i32;
    Some(if deathtouch { 1 } else { remaining.max(1) })
}

/// One attacker's blocking options: the blockers that may block it (`able`,
/// a bit set over the opposing untapped creatures), how many it needs, the
/// damage it deals, what each blocker takes to destroy, and what each
/// blocker's damage does to the attacker.
struct BlockOption {
    needed: usize,
    able: u32,
    damage: i32,
    value: f64,
    kill_needs: Vec<Option<i32>>,
    /// Damage each blocker deals the attacker (CR 510.1d), counted as enough
    /// to destroy it when the blocker has deathtouch (CR 702.2c).
    blocker_damage: Vec<i32>,
    /// Damage that destroys the attacker; `None` when it is indestructible.
    attacker_kill_need: Option<i32>,
    attacker_worth: f64,
}

impl BlockOption {
    fn new(
        state: &GameState,
        attacker: ObjectId,
        damage: i32,
        value: f64,
        needed: usize,
        able: u32,
        blockers: &[ObjectId],
    ) -> Self {
        let attacker_kill_need = damage_to_kill_by(state, attacker, false);
        let blocker_damage = blockers
            .iter()
            .map(|id| {
                let Some(blocker) = state.objects.get(id) else {
                    return 0;
                };
                let power = blocker.power.unwrap_or(0).max(0);
                match attacker_kill_need {
                    Some(need) if power > 0 && blocker.has_keyword(&Keyword::Deathtouch) => {
                        power.max(need)
                    }
                    _ => power,
                }
            })
            .collect();
        Self {
            needed,
            able,
            damage,
            value,
            kill_needs: blockers
                .iter()
                .map(|&blocker| damage_to_kill(state, attacker, blocker))
                .collect(),
            blocker_damage,
            attacker_kill_need,
            attacker_worth: blocker_worth(state, attacker),
        }
    }

    /// What blocking with `set` costs the defender, in points of life: the
    /// worth of the blockers the attacker destroys, dividing its damage to
    /// destroy the most worth (CR 510.1c), less the attacker's own worth when
    /// the blockers' damage destroys it (CR 510.1d). First strike is not
    /// modelled: every creature is taken to deal its damage.
    fn loss(&self, set: u32, worth: &[f64]) -> f64 {
        let dealt: i32 = (0..self.blocker_damage.len())
            .filter(|bit| set & (1 << bit) != 0)
            .map(|bit| self.blocker_damage[bit])
            .sum();
        let attacker_lost = match self.attacker_kill_need {
            Some(need) if dealt >= need => self.attacker_worth,
            _ => 0.0,
        };
        self.blockers_destroyed(set, worth) - attacker_lost
    }

    /// CR 510.1c: the life-point worth of the blockers in `set` that this
    /// attacker destroys, dividing its damage to destroy the most worth.
    fn blockers_destroyed(&self, set: u32, worth: &[f64]) -> f64 {
        let mut most = 0.0f64;
        let mut killed = set;
        loop {
            let mut need = 0;
            let mut value = 0.0;
            let mut possible = true;
            let mut bits = killed;
            while bits != 0 {
                let bit = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                match self.kill_needs[bit] {
                    Some(n) => {
                        need += n;
                        value += worth[bit];
                    }
                    None => possible = false,
                }
            }
            if possible && need <= self.damage {
                most = most.max(value);
            }
            if killed == 0 {
                break;
            }
            killed = (killed - 1) & set;
        }
        most
    }
}

/// Damage the defender's blocks stop and the life-point worth of the
/// creatures they cost.
#[derive(Clone, Copy, Default)]
struct Blocks {
    stopped: f64,
    lost: f64,
}

/// The defender's best blocks, trying every way to share out `worth.len()`
/// blockers: each blocks at most one attacker (CR 509.1a) and an attacker is
/// blocked by at least `needed` of them (CR 702.111b); more than that can
/// gang up to destroy it. Each point of damage stopped counts `damage_weight`
/// and each point of [`BlockOption::loss`] counts 1; an attacker is blocked
/// only where that gains something. An attacker whose block would cost the
/// defender less than nothing is taken to stay home (0 damage, 0 loss).
fn best_blocks(options: &[BlockOption], worth: &[f64], damage_weight: f64) -> Blocks {
    struct Search<'a> {
        options: &'a [BlockOption],
        /// Each option's loss for every blocking set it may use, by set.
        losses: Vec<Vec<f64>>,
        damage_weight: f64,
        stride: usize,
        /// Best (gain, blocks) from an attacker index on, by blockers used.
        memo: Vec<Option<(f64, Blocks)>>,
    }
    impl Search<'_> {
        fn best(&mut self, index: usize, used: u32) -> (f64, Blocks) {
            let Some(option) = self.options.get(index) else {
                return (0.0, Blocks::default());
            };
            let slot = index * self.stride + used as usize;
            if let Some(found) = self.memo[slot] {
                return found;
            }
            let mut most = self.best(index + 1, used);
            let free = option.able & !used;
            let mut set = free;
            while set != 0 {
                if set.count_ones() as usize >= option.needed {
                    // An attacker the block would destroy for less than it
                    // takes stays home instead: it then deals nothing and
                    // trades nothing.
                    let lost = self.losses[index][set as usize].max(0.0);
                    let gain = option.value * self.damage_weight - lost;
                    if gain > 0.0 {
                        let (rest_gain, rest) = self.best(index + 1, used | set);
                        if gain + rest_gain > most.0 {
                            most = (
                                gain + rest_gain,
                                Blocks {
                                    stopped: option.value + rest.stopped,
                                    lost: lost + rest.lost,
                                },
                            );
                        }
                    }
                }
                set = (set - 1) & free;
            }
            self.memo[slot] = Some(most);
            most
        }
    }
    let stride = 1usize << worth.len();
    let losses = options
        .iter()
        .map(|option| {
            let mut losses = vec![0.0; stride];
            let mut set = option.able;
            while set != 0 {
                losses[set as usize] = option.loss(set, worth);
                set = (set - 1) & option.able;
            }
            losses
        })
        .collect();
    Search {
        options,
        losses,
        damage_weight,
        stride,
        memo: vec![None; options.len() * stride],
    }
    .best(0, 0)
    .1
}

/// Large boards: attackers that one creature can block are matched to walls
/// first, biggest first, each taking a wall only if every attacker already
/// stopped can still be (an augmenting path); attackers that need more
/// blockers then take what is left.
fn most_stopped_by_matching(
    ranked: &[(ObjectId, i32, f64)],
    blockers: &[(ObjectId, i32)],
    legality: &BlockLegality<'_>,
) -> f64 {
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
        .iter()
        .copied()
        .partition(|&(attacker, _, _)| legality.blockers_needed(attacker) <= 1);
    let single_walls: Vec<Vec<ObjectId>> = single
        .iter()
        .map(|&(attacker, damage, _)| walls_for(attacker, damage))
        .collect();
    let mut matched: HashMap<ObjectId, usize> = HashMap::new();
    let mut stopped = 0.0;
    for (index, &(_, _, value)) in single.iter().enumerate() {
        let mut visited = HashSet::new();
        if augment(index, &single_walls, &mut matched, &mut visited) {
            stopped += value;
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
        if let Some(&(wall, _)) = able.iter().find(|&&(_, toughness)| toughness > damage) {
            if able.len() >= needed {
                used.insert(wall);
                for &(other, _) in able.iter().filter(|&&(id, _)| id != wall).take(needed - 1) {
                    used.insert(other);
                }
                stopped += value;
            }
        }
    }
    stopped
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

/// Damage `player`'s attack this turn is still to deal, from before the
/// attack declaration until the last combat damage. Before the declaration,
/// what the creatures that can attack get through ([`damage_through`]); once
/// attackers are declared, what they get through, and once blockers are
/// declared, the unblocked attackers' damage to players (CR 509.1h), with an
/// additional combat already scheduled adding what the creatures still
/// untapped get through in it. The evaluator adds it to the life differential,
/// which the damage itself moves once it is dealt, so a position is worth the
/// same just before and just after its combat, and a turn that ends without the
/// attack shows the damage it never dealt.
///
/// Not modelled: trample damage past blockers (CR 702.19b); damage to a
/// planeswalker or battle, which moves no life total, counts only for its
/// lifelink once declared; teammates' attackers; and a creature's second
/// attack in an additional combat when it attacks in an earlier one.
pub(crate) fn pending_attack_damage(state: &GameState, player: PlayerId) -> AttackDamage {
    let ready = ready_attackers(state, player);
    let in_combat = combat_in_progress(state).filter(|_| is_on_attacking_team(state, player));
    let declared: Vec<&AttackerInfo> = in_combat
        .as_ref()
        .map(|current| {
            current
                .combat
                .attackers
                .iter()
                .filter(|attacker| {
                    state
                        .objects
                        .get(&attacker.object_id)
                        .is_some_and(|obj| obj.controller == player)
                })
                .collect()
        })
        .unwrap_or_default();
    if ready.is_empty() && declared.is_empty() {
        return AttackDamage::default();
    }
    let legality = BlockLegality::new(state);
    let later = damage_through(state, &legality, player, &ready);
    let Some(current) = in_combat else {
        return later;
    };
    // CR 506.3: only damage to a player moves a life total.
    let at_player =
        |attacker: &&&AttackerInfo| matches!(attacker.attack_target, AttackTarget::Player(_));
    let now = if current.blocks_declared {
        // CR 509.1h: a blocked creature stays blocked; an unblocked one deals
        // its damage to the player or permanent it attacks.
        declared
            .iter()
            .filter_map(|attacker| {
                let (damage, lifelink) =
                    damage_to_deal(state, Some(current.combat), attacker.object_id)?;
                let blockers_lost = current
                    .combat
                    .blocker_assignments
                    .get(&attacker.object_id)
                    .map_or(0.0, |blockers| {
                        declared_block_loss(state, attacker.object_id, damage, blockers)
                    });
                let damage = f64::from(damage);
                Some(AttackDamage {
                    to_opponents: if !attacker.blocked && at_player(&attacker) {
                        damage
                    } else {
                        0.0
                    },
                    blockers_lost,
                    life_gain: if lifelink { damage } else { 0.0 },
                })
            })
            .fold(AttackDamage::default(), AttackDamage::add)
    } else {
        let (at_players, elsewhere): (Vec<&&AttackerInfo>, Vec<&&AttackerInfo>) =
            declared.iter().partition(at_player);
        let ids = |attackers: Vec<&&AttackerInfo>| -> Vec<ObjectId> {
            attackers
                .iter()
                .map(|attacker| attacker.object_id)
                .collect()
        };
        let through = damage_through(state, &legality, player, &ids(at_players));
        let elsewhere = damage_through(state, &legality, player, &ids(elsewhere));
        // Both estimates share out the same blockers, so only the attack on
        // players counts the trade; the attack on permanents adds its
        // lifelink alone.
        AttackDamage {
            to_opponents: through.to_opponents,
            blockers_lost: through.blockers_lost,
            life_gain: through.life_gain + elsewhere.life_gain,
        }
    };
    // An additional combat's blocks would come from the same creatures this
    // combat's blocks use, so its trade isn't counted on top.
    now.add(AttackDamage {
        blockers_lost: 0.0,
        ..later
    })
}

/// CR 509.1h + CR 510.1c: what the declared `blockers` of `attacker`,
/// dealing `damage`, cost the defender ([`BlockOption::loss`]).
fn declared_block_loss(
    state: &GameState,
    attacker: ObjectId,
    damage: i32,
    blockers: &[ObjectId],
) -> f64 {
    let blockers = &blockers[..blockers.len().min(EXACT_ALLOCATION_MAX_BLOCKERS)];
    let worth: Vec<f64> = blockers
        .iter()
        .map(|&id| blocker_worth(state, id))
        .collect();
    let all = (1u32 << blockers.len()) - 1;
    BlockOption::new(state, attacker, damage, 0.0, blockers.len(), all, blockers).loss(all, &worth)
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
        // A creature already attacking gives nothing up by becoming tapped
        // (CR 506.4 lists how a creature leaves combat, and that isn't one);
        // an untapped one can still attack in an additional combat.
        let ready = ready_attackers(state, player);
        let opponents = players::opponents(state, player).len();
        let team_damage =
            damage_through(state, &legality, player, &ready).life_differential(opponents);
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
        let opponents = players::opponents(self.state, self.player).len();
        let lost = self.team_damage
            - damage_through(self.state, &self.legality, self.player, &without)
                .life_differential(opponents);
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
    use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
    use engine::types::game_state::ExtraPhase;
    use engine::types::game_state::WaitingFor;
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

    /// The attack's worth to the life differential against one opponent.
    fn worth(state: &GameState) -> f64 {
        pending_attack_damage(state, P0).life_differential(1)
    }

    /// Passes priority (declaring no blocks) until `done`.
    fn pass_until(runner: &mut GameRunner, done: impl Fn(&GameRunner) -> bool) {
        for _ in 0..32 {
            if done(runner) {
                return;
            }
            if matches!(
                runner.state().waiting_for,
                WaitingFor::DeclareBlockers { .. }
            ) {
                runner.declare_blockers(&[]).expect("no blocks");
            } else {
                runner.pass_holding_team().expect("priority passes");
            }
        }
        panic!("never reached the expected point");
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
        assert_eq!(worth(&state), 4.0);
        tap(&mut state, ids[0]);
        assert_eq!(worth(&state), 2.0);
        tap(&mut state, ids[1]);
        assert_eq!(
            worth(&state),
            0.0,
            "with one 2/2 left, the wall stops it, so both taps cost 2 each"
        );
    }

    /// Walls are shared out to stop the most damage: the reach 0/4 takes the
    /// flyer and the 0/5 the 3/3, so neither attack gets through. With the
    /// reach wall tapped, the flyer gets through.
    #[test]
    fn walls_go_where_they_stop_the_most_damage() {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        scenario.add_creature(P0, "Ground", 3, 3);
        scenario
            .add_creature(P0, "Flyer", 2, 2)
            .with_keyword(Keyword::Flying);
        let reach = {
            let mut wall = scenario.add_creature(P1, "Reach Wall", 0, 4);
            wall.with_keyword(Keyword::Reach);
            wall.id()
        };
        scenario.add_creature(P1, "Tall Wall", 0, 5);
        let mut state = scenario.build().state().clone();
        state.active_player = P0;
        assert_eq!(worth(&state), 0.0);
        tap(&mut state, reach);
        assert_eq!(worth(&state), 2.0);
    }

    /// CR 702.111b: menace needs two blockers, so a lone wall doesn't stop it.
    #[test]
    fn a_lone_wall_does_not_stop_menace() {
        let (state, _) = board(
            Phase::PreCombatMain,
            &[(3, 3, Some(Keyword::Menace))],
            &[(0, 4)],
        );
        assert_eq!(worth(&state), 3.0);

        let (walled, _) = board(
            Phase::PreCombatMain,
            &[(3, 3, Some(Keyword::Menace))],
            &[(0, 4), (0, 4)],
        );
        assert_eq!(
            worth(&walled),
            0.0,
            "two blockers that both survive it stop it for free"
        );
    }

    /// CR 702.111b + CR 510.1c: a 5/5 with menace facing two 1/1s, or a 0/6
    /// and a 1/1. Either block stops it but loses the 1/1s it can kill, which
    /// the evaluator prices above 5 life, so at 20 life the defender takes the
    /// damage. At 5 life the damage is lethal (CR 104.3b), so it blocks, and
    /// the attack is worth the creatures it destroys. Two 0/6s block it for free.
    #[test]
    fn blocks_that_lose_creatures_are_priced() {
        let attack = |walls: &[(i32, i32)], life: i32| {
            let (mut state, _) = board(
                Phase::PreCombatMain,
                &[(5, 5, Some(Keyword::Menace))],
                walls,
            );
            state.players[P1.0 as usize].life = life;
            let one_one = state
                .battlefield
                .iter()
                .copied()
                .find(|id| state.objects[id].toughness == Some(1));
            let one_one = one_one.map_or(0.0, |id| blocker_worth(&state, id));
            (pending_attack_damage(&state, P0), one_one)
        };

        let (attack_20, one_one) = attack(&[(1, 1), (1, 1)], 20);
        assert!(one_one > 2.5, "a 1/1 is worth {one_one} life");
        assert_eq!(
            (attack_20.to_opponents, attack_20.blockers_lost),
            (5.0, 0.0)
        );
        let (attack_5, _) = attack(&[(1, 1), (1, 1)], 5);
        assert_eq!(attack_5.to_opponents, 0.0, "lethal: both 1/1s block");
        assert!((attack_5.blockers_lost - 2.0 * one_one).abs() < 1e-9);

        let (attack_20, _) = attack(&[(0, 6), (1, 1)], 20);
        assert_eq!(
            (attack_20.to_opponents, attack_20.blockers_lost),
            (5.0, 0.0)
        );
        let (attack_5, _) = attack(&[(0, 6), (1, 1)], 5);
        assert_eq!(attack_5.to_opponents, 0.0);
        assert!(
            (attack_5.blockers_lost - one_one).abs() < 1e-9,
            "only the 1/1 dies; the 0/6 survives the 5 damage"
        );

        let (walls, _) = attack(&[(0, 6), (0, 6)], 20);
        assert_eq!((walls.to_opponents, walls.blockers_lost), (0.0, 0.0));
    }

    /// CR 510.1d: a blocker that destroys the attacker wins back its worth. A
    /// 2/2 into a 2/2 is an even trade the defender takes to stop the damage,
    /// so the attack is worth nothing. Two 2/2s can gang up on a 3/3 and lose
    /// only one 2/2 for it, so the 3/3 stays home: worth nothing, and no
    /// creature lost either way. Once the gang block is declared, the trade
    /// is counted as it stands.
    #[test]
    fn blocks_that_destroy_the_attacker_are_priced() {
        let (state, _) = board(Phase::PreCombatMain, &[(2, 2, None)], &[(2, 2)]);
        let attack = pending_attack_damage(&state, P0);
        assert_eq!(attack.to_opponents, 0.0);
        assert!(attack.blockers_lost.abs() < 1e-9, "{attack:?}");

        let (state, ids) = board(Phase::PreCombatMain, &[(3, 3, None)], &[(2, 2), (2, 2)]);
        let attack = pending_attack_damage(&state, P0);
        let two_two = state
            .battlefield
            .iter()
            .copied()
            .find(|id| state.objects[id].controller == P1)
            .map(|id| blocker_worth(&state, id))
            .unwrap();
        assert_eq!(
            (attack.to_opponents, attack.blockers_lost),
            (0.0, 0.0),
            "the 3/3 doesn't attack into the gang block"
        );
        let blockers: Vec<ObjectId> = state
            .battlefield
            .iter()
            .copied()
            .filter(|id| state.objects[id].controller == P1)
            .collect();
        let declared = declared_block_loss(&state, ids[0], 3, &blockers);
        assert!(
            (declared - (two_two - blocker_worth(&state, ids[0]))).abs() < 1e-9,
            "declared: one 2/2 for the 3/3 ({declared})"
        );
    }

    /// CR 702.111b: the blockers are shared out to stop the most damage, not
    /// the cheapest attacker first. A 1/1 and a 5/5 with menace face two 0/6s:
    /// both walls on the 5/5 let only the 1/1 through, so tapping the 1/1
    /// gives up 1 damage, not 5.
    #[test]
    fn walls_double_block_menace_when_that_stops_more() {
        let (mut state, ids) = board(
            Phase::PreCombatMain,
            &[(1, 1, None), (5, 5, Some(Keyword::Menace))],
            &[(0, 6), (0, 6)],
        );
        assert_eq!(worth(&state), 1.0);
        tap(&mut state, ids[0]);
        assert_eq!(worth(&state), 0.0);
    }

    /// The defender's blocks are the best of every legal way to block, on
    /// random small boards with menace, deathtouch, flying, reach and
    /// indestructible in the mix: least damage plus creatures lost, or, when
    /// that leaves lethal damage, most damage stopped.
    #[test]
    fn blocks_match_trying_every_legal_block() {
        use rand::rngs::SmallRng;
        use rand::{Rng, SeedableRng};

        let mut rng = SmallRng::seed_from_u64(170);
        for case in 0..300 {
            let mut scenario = GameScenario::new();
            scenario.at_phase(Phase::PreCombatMain);
            let mut attackers = Vec::new();
            for i in 0..rng.random_range(1..=3) {
                let power = rng.random_range(1..=6);
                let mut creature = scenario.add_creature(P0, &format!("A{i}"), power, power);
                match rng.random_range(0..5) {
                    0 => {
                        creature.with_keyword(Keyword::Menace);
                    }
                    1 => {
                        creature.with_keyword(Keyword::Flying);
                    }
                    2 => {
                        creature.with_keyword(Keyword::Deathtouch);
                    }
                    _ => {}
                }
                attackers.push(creature.id());
            }
            let mut blockers = Vec::new();
            for i in 0..rng.random_range(0..=5) {
                let power = rng.random_range(0..=3);
                let toughness = rng.random_range(1..=7);
                let mut blocker = scenario.add_creature(P1, &format!("B{i}"), power, toughness);
                match rng.random_range(0..5) {
                    0 => {
                        blocker.with_keyword(Keyword::Reach);
                    }
                    1 => {
                        blocker.with_keyword(Keyword::Indestructible);
                    }
                    _ => {}
                }
                blockers.push(blocker.id());
            }
            let mut state = scenario.build().state().clone();
            state.active_player = P0;
            let life = rng.random_range(1..=20);
            state.players[P1.0 as usize].life = life;
            let legality = BlockLegality::new(&state);

            // Every assignment of each blocker to no attacker or one it can
            // block; an attacker with fewer than it needs is an illegal block.
            let mut outcomes = Vec::new();
            let choices = attackers.len() + 1;
            for code in 0..choices.pow(blockers.len() as u32) {
                let mut sets = vec![Vec::new(); attackers.len()];
                let mut rest = code;
                let mut legal = true;
                for &blocker in &blockers {
                    let choice = rest % choices;
                    rest /= choices;
                    if choice > 0 {
                        legal &= legality.can_block(blocker, attackers[choice - 1]);
                        sets[choice - 1].push(blocker);
                    }
                }
                let (mut through, mut lost) = (0.0, 0.0);
                for (&attacker, set) in attackers.iter().zip(&sets) {
                    let damage = state.objects[&attacker].power.unwrap_or(0);
                    if set.is_empty() {
                        through += f64::from(damage);
                    } else if set.len() < legality.blockers_needed(attacker) {
                        legal = false;
                    } else {
                        lost += declared_block_loss(&state, attacker, damage, set).max(0.0);
                    }
                }
                if legal {
                    outcomes.push((through, lost));
                }
            }
            let cheapest = outcomes
                .iter()
                .map(|&(through, lost)| through + lost)
                .fold(f64::INFINITY, f64::min);
            let cheapest_through = outcomes
                .iter()
                .filter(|&&(through, lost)| through + lost == cheapest)
                .map(|&(through, _)| through)
                .fold(f64::INFINITY, f64::min);
            let survival = |through: f64, lost: f64| through * SURVIVAL_DAMAGE_WEIGHT + lost;
            let expected = if cheapest_through >= f64::from(life) {
                outcomes
                    .iter()
                    .map(|&(through, lost)| survival(through, lost))
                    .fold(f64::INFINITY, f64::min)
            } else {
                cheapest
            };

            let attack = pending_attack_damage(&state, P0);
            let found = if cheapest_through >= f64::from(life) {
                survival(attack.to_opponents, attack.blockers_lost)
            } else {
                attack.to_opponents + attack.blockers_lost
            };
            assert!(
                (found - expected).abs() < 1e-6,
                "case {case}: blocks cost {found}, best legal blocks {expected}"
            );
        }
    }

    /// CR 702.15b: a lifelinker the wall stops still gains its controller
    /// life from the damage it deals the wall. The gain is the player's own,
    /// so it isn't shared out over opponents the way damage to them is.
    #[test]
    fn a_walled_lifelinker_still_gains_life() {
        let (state, _) = board(
            Phase::PreCombatMain,
            &[(2, 2, Some(Keyword::Lifelink)), (3, 3, None)],
            &[(0, 4)],
        );
        let attack = pending_attack_damage(&state, P0);
        assert_eq!(
            attack,
            AttackDamage {
                to_opponents: 2.0,
                blockers_lost: 0.0,
                life_gain: 2.0
            },
            "the wall stops the 3/3, the bigger attack"
        );
        assert_eq!(attack.life_differential(2), 3.0);
    }

    /// CR 508.1a: after combat only an additional combat leaves an attack to
    /// make, and only untapped creatures can make it. A creature tapped by
    /// attacking (CR 508.1f) has its damage in the life totals already.
    #[test]
    fn only_untapped_creatures_count_before_an_extra_combat() {
        let (mut state, ids) = board(Phase::PostCombatMain, &[(3, 3, None), (2, 2, None)], &[]);
        tap(&mut state, ids[0]);
        state.creatures_attacked_this_turn.insert(ids[0]);
        assert_eq!(worth(&state), 0.0, "no combat is left this turn");
        state.extra_phases.push(ExtraPhase {
            anchor: Phase::PostCombatMain,
            segment: TurnSegment::Phase(PhaseGroup::Combat),
            attacker_restriction: None,
            attacker_restriction_source: None,
            id: ExtraPhaseId::default(),
        });
        assert_eq!(worth(&state), 2.0);
    }

    /// The credit carries the attack's value through combat and turns into
    /// life at combat damage. Three 2/2s into one 0/4 are worth 4 before the
    /// declaration and after it; the wall then doesn't block, so once blocks
    /// are declared all three are unblocked and worth 6, which is what the
    /// opponent loses.
    #[test]
    fn the_credit_becomes_life_at_combat_damage() {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        let attackers: Vec<ObjectId> = (0..3)
            .map(|i| scenario.add_creature(P0, &format!("Bear {i}"), 2, 2).id())
            .collect();
        scenario.add_creature(P1, "Wall", 0, 4);
        let mut runner = scenario.build();
        assert_eq!(worth(runner.state()), 4.0);

        runner.advance_to_phase(Phase::DeclareAttackers);
        let attacks: Vec<_> = attackers
            .iter()
            .map(|&id| (id, AttackTarget::Player(P1)))
            .collect();
        runner.declare_attackers(&attacks).expect("bears attack");
        assert_eq!(worth(runner.state()), 4.0);

        pass_until(&mut runner, |runner| {
            matches!(
                runner.state().waiting_for,
                WaitingFor::DeclareBlockers { .. }
            )
        });
        runner.declare_blockers(&[]).expect("the wall stays back");
        assert_eq!(worth(runner.state()), 6.0);

        let life_before = runner.state().players[1].life;
        runner.combat_damage();
        assert_eq!(runner.state().players[1].life, life_before - 6);
        assert_eq!(worth(runner.state()), 0.0);
    }

    /// An attack that is never made leaves no credit and no damage.
    #[test]
    fn an_attack_not_made_is_worth_nothing() {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        scenario.add_creature(P0, "Bear", 2, 2);
        let mut runner = scenario.build();
        assert_eq!(worth(runner.state()), 2.0);
        runner.advance_to_phase(Phase::DeclareAttackers);
        runner.declare_attackers(&[]).expect("no attack");
        assert_eq!(worth(runner.state()), 0.0);
        assert_eq!(runner.state().players[1].life, 20);
    }

    /// CR 510.4 + CR 702.7b: between the first-strike combat damage step and
    /// the regular one, the double striker's second hit and the regular
    /// attacker's damage are still to come. At every point the credit plus
    /// the damage dealt so far is the whole attack.
    #[test]
    fn the_credit_counts_damage_left_after_first_strike() {
        let mut scenario = GameScenario::new();
        scenario.at_phase(Phase::PreCombatMain);
        let double = {
            let mut creature = scenario.add_creature(P0, "Double", 2, 2);
            creature.with_keyword(Keyword::DoubleStrike);
            creature.id()
        };
        let regular = scenario.add_creature(P0, "Regular", 3, 3).id();
        let mut runner = scenario.build();
        assert_eq!(worth(runner.state()), 7.0);

        runner.advance_to_phase(Phase::DeclareAttackers);
        runner
            .declare_attackers(&[
                (double, AttackTarget::Player(P1)),
                (regular, AttackTarget::Player(P1)),
            ])
            .expect("both attack");
        pass_until(&mut runner, |runner| runner.between_combat_damage_steps());
        assert_eq!(runner.state().players[1].life, 18);
        assert_eq!(worth(runner.state()), 5.0);

        runner.pass_combat_damage_window();
        pass_until(&mut runner, |runner| {
            runner
                .state()
                .combat
                .as_ref()
                .is_none_or(|c| c.regular_damage_done)
        });
        assert_eq!(runner.state().players[1].life, 13);
        assert_eq!(worth(runner.state()), 0.0);
    }
    /// CR 514.2: 2 damage marked on a 4/4 is gone before its next attack, so
    /// it doesn't turn a 2/2 into a blocker that kills it. Dave's Torch the
    /// Tower at a 4/4 it can't kill looked like it had stopped the attack.
    #[test]
    fn marked_damage_does_not_slow_the_race() {
        let (mut state, ids) = board(Phase::PreCombatMain, &[(4, 4, None)], &[(2, 2)]);
        let healthy = damage_clock_differential(&state, P1);
        assert!(healthy < 0.0, "a 4/4 is coming at P1: {healthy}");
        state
            .objects
            .get_mut(&ids[0])
            .expect("attacker")
            .damage_marked = 2;
        assert_eq!(damage_clock_differential(&state, P1), healthy);
    }
    /// CR 702.7b: between this combat's two damage steps a first striker has
    /// no damage left to deal in it. It still attacks next turn.
    #[test]
    fn a_first_striker_mid_combat_still_counts_in_the_race() {
        let (mut state, ids) = board(
            Phase::PreCombatMain,
            &[(4, 4, Some(Keyword::FirstStrike))],
            &[],
        );
        let before_combat = damage_clock_differential(&state, P1);
        assert!(
            before_combat < 0.0,
            "a 4/4 is coming at P1: {before_combat}"
        );
        state.combat = Some(CombatState {
            first_strike_done: true,
            first_strike_participants: Some(ids.iter().copied().collect()),
            ..CombatState::default()
        });
        assert_eq!(damage_clock_differential(&state, P1), before_combat);
    }
}
