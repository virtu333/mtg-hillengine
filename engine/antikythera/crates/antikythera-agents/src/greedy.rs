//! A one-ply heuristic agent: plays lands, casts the most expensive spell it
//! can, aims removal at the opponent's best creature, attacks when the
//! attacker will not lose a trade, and blocks when the block is favourable
//! or necessary. Deterministic. Useful as a stronger baseline than random
//! and as the default opponent in human play.

use antikythera_core::card::{AbilityDef, AbilityId, CounterKind, Effect, Keyword, Modification};
use antikythera_core::decision::{Choice, ChoiceId, Decision, DecisionKind};
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::{Characteristics, GameState, Target};

use crate::{ActivationGuard, Agent};

#[derive(Default)]
pub struct GreedyAgent {
    guard: ActivationGuard,
}

/// Rough worth of a creature for trade decisions.
fn value(c: &Characteristics) -> i32 {
    c.power() + c.toughness() + i32::try_from(c.keywords.iter().count()).unwrap_or(0)
}

/// Whether `a` deals lethal damage to `b` in combat, ignoring first strike.
fn kills(a: &Characteristics, b: &Characteristics, b_damage: u32) -> bool {
    if b.has(Keyword::Indestructible) {
        return false;
    }
    if a.power() <= 0 {
        return false;
    }
    a.has(Keyword::Deathtouch) || a.power() >= b.toughness() - i32::try_from(b_damage).unwrap_or(0)
}

/// Whether `blocker` could legally block `attacker` (evasion only).
fn could_block(blocker: &Characteristics, attacker: &Characteristics) -> bool {
    !(attacker.has(Keyword::Flying)
        && !(blocker.has(Keyword::Flying) || blocker.has(Keyword::Reach)))
}

impl GreedyAgent {
    fn chars(state: &GameState, id: ObjId) -> Characteristics {
        state
            .characteristics(id)
            .expect("option refers to an object that exists")
    }

    fn untapped_creatures(state: &GameState, p: PlayerId) -> Vec<ObjId> {
        state
            .creatures_of(p)
            .filter(|id| !state.objects[*id].tapped)
            .collect()
    }

    /// Attack with `id` if no untapped opposing creature can block it
    /// profitably (kill it without dying).
    fn safe_attacker(state: &GameState, id: ObjId, me: PlayerId) -> bool {
        let a = Self::chars(state, id);
        let opp = state.opponent(me);
        Self::untapped_creatures(state, opp).into_iter().all(|b| {
            let bc = Self::chars(state, b);
            !could_block(&bc, &a)
                || !kills(&bc, &a, state.objects[id].damage)
                || kills(&a, &bc, state.objects[b].damage)
        })
    }

    fn block_score(state: &GameState, me: PlayerId, blocker: ObjId, attacker: ObjId) -> i32 {
        let b = Self::chars(state, blocker);
        let a = Self::chars(state, attacker);
        let life = state.player(me).life;
        let incoming: i32 = state.combat.as_ref().map_or(0, |c| {
            c.attackers
                .iter()
                .filter_map(|at| state.characteristics(at.id))
                .map(|a| a.power().max(0))
                .sum()
        });
        let mut score = 0;
        if kills(&b, &a, state.objects[attacker].damage) {
            score += value(&a);
        }
        if kills(&a, &b, state.objects[blocker].damage) {
            score -= value(&b);
        }
        if incoming >= life {
            // Chump when it keeps us alive.
            score += a.power().max(0) * 3;
        }
        score
    }

    /// Worth of `t` as a target of the spell `spell` on the stack.
    fn target_score(state: &GameState, me: PlayerId, spell: ObjId, t: Target) -> i32 {
        // Auras: judge by the sign of their P/T change (or a granted keyword;
        // taking control counts as removal).
        let aura_delta: Option<i32> = state.def_of(spell).filter(|d| d.is_aura()).map(|d| {
            d.abilities
                .iter()
                .filter_map(|a| match a {
                    AbilityDef::Static(sa) => Some(sa),
                    _ => None,
                })
                .flat_map(|sa| sa.parts.iter())
                .map(|m| match m {
                    Modification::ModifyPt { power, toughness } => power + toughness,
                    Modification::AddKeywords(_) => 1,
                    Modification::RemoveAllAbilities | Modification::Control => -1,
                    _ => 0,
                })
                .sum()
        });
        Self::score_target(state, me, state.effects_of(spell), aura_delta, t)
    }

    /// Worth of `t` as a target of an activated ability about to be
    /// activated.
    fn ability_target_score(state: &GameState, me: PlayerId, ability: AbilityId, t: Target) -> i32 {
        Self::score_target(state, me, state.pool.ability(ability).effects(), None, t)
    }

    fn score_target(
        state: &GameState,
        me: PlayerId,
        effects: &[Effect],
        aura_delta: Option<i32>,
        t: Target,
    ) -> i32 {
        let opp = state.opponent(me);
        let helps_target = effects.iter().any(|e| {
            matches!(
                e,
                Effect::Pump { .. }
                    | Effect::AddCounters { .. }
                    | Effect::Attach { .. }
                    | Effect::Regenerate { .. }
                    | Effect::DistributeCounters {
                        kind: CounterKind::PlusOnePlusOne,
                        ..
                    }
            )
        }) || aura_delta.is_some_and(|d| d > 0);
        let destroys_aura = aura_delta.is_some_and(|d| d < 0);
        let damage: u32 = effects
            .iter()
            .map(|e| match e {
                Effect::DealDamage { amount, .. } | Effect::DealDamageDivided { amount, .. } => {
                    amount.hint()
                }
                _ => 0,
            })
            .sum();
        let destroys = effects.iter().any(|e| {
            matches!(
                e,
                Effect::Destroy { .. }
                    | Effect::DestroyNoRegen { .. }
                    | Effect::GainControl { .. }
                    | Effect::Tap { .. }
            )
        });
        match t {
            Target::Player(p) => {
                if helps_target {
                    // "Put a +1/+1 counter on each creature target player
                    // controls" (Practiced Offense): aim it at yourself.
                    // Scoring every player alike picked player 0 from
                    // either seat, a seat bias in mirror matches.
                    return if p == me { 1 } else { i32::MIN / 2 };
                }
                if p == opp {
                    // Face damage: good when it ends the game, otherwise modest.
                    if i32::try_from(damage).unwrap_or(0) >= state.player(p).life {
                        1_000
                    } else {
                        1
                    }
                } else {
                    i32::MIN / 2
                }
            }
            Target::Object(id) => {
                let c = Self::chars(state, id);
                let mine = state.objects[id].controller == me;
                if helps_target {
                    if mine {
                        // Prefer a creature currently in combat.
                        let in_combat = state.combat.as_ref().is_some_and(|cb| cb.is_in_combat(id));
                        value(&c) + if in_combat { 10 } else { 0 }
                    } else {
                        i32::MIN / 2
                    }
                } else if mine {
                    i32::MIN / 2
                } else if destroys
                    || destroys_aura
                    || (damage > 0
                        && !c.has(Keyword::Indestructible)
                        && i32::try_from(damage + state.objects[id].damage).unwrap_or(0)
                            >= c.toughness())
                {
                    value(&c) + 2
                } else {
                    // Damage that does not kill: nearly worthless.
                    0
                }
            }
        }
    }

    /// Worth of a division of damage or counters among `spell`'s
    /// targets (CR 601.2d): kills and face damage for harm, counters on
    /// our own creatures for help.
    fn division_score(state: &GameState, me: PlayerId, spell: ObjId, parts: &[u32]) -> i64 {
        let effects = state.effects_of(spell);
        let Some(help) = effects.iter().find_map(|e| match e {
            Effect::DealDamageDivided { .. } => Some(false),
            Effect::DistributeCounters { kind, .. } => Some(*kind == CounterKind::PlusOnePlusOne),
            _ => None,
        }) else {
            return 0;
        };
        let targets = &state.objects[spell].targets;
        let first = targets.len().saturating_sub(parts.len());
        let opp = state.opponent(me);
        let mut score = 0i64;
        for (t, n) in targets[first..].iter().zip(parts) {
            let n = i64::from(*n);
            score += match *t {
                Target::Player(p) if p == opp && !help => {
                    if n >= i64::from(state.player(p).life) {
                        100_000
                    } else {
                        n
                    }
                }
                Target::Player(_) => -10 * n,
                Target::Object(id) => {
                    let Some(c) = state.characteristics(id) else {
                        continue;
                    };
                    let mine = state.objects[id].controller == me;
                    if help {
                        if mine { n * 2 } else { -10 * n }
                    } else if mine {
                        -10 * n
                    } else {
                        let lethal = i64::from(c.toughness()) - i64::from(state.objects[id].damage);
                        if n >= lethal && !c.has(Keyword::Indestructible) {
                            // A kill; less overkill is better.
                            i64::from(value(&c) + 2) * 100 - (n - lethal)
                        } else {
                            0
                        }
                    }
                }
            };
        }
        score
    }

    fn best_by<F: Fn(&Choice) -> i64>(d: &Decision, score: F) -> ChoiceId {
        let mut best = (0usize, i64::MIN);
        for (i, c) in d.options.iter().enumerate() {
            let s = score(c);
            if s > best.1 {
                best = (i, s);
            }
        }
        u32::try_from(best.0).unwrap_or(0)
    }
}

impl Agent for GreedyAgent {
    fn choose(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        let choice = self.choose_inner(state, d);
        if let Some(c) = d.options.get(choice as usize) {
            self.guard.note(c);
        }
        choice
    }
}

impl GreedyAgent {
    #[allow(clippy::too_many_lines)] // one arm per decision kind
    fn choose_inner(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        let me = d.player;
        let blocked: Vec<bool> = d
            .options
            .iter()
            .map(|c| !self.guard.allows(state, c))
            .collect();
        match d.kind {
            DecisionKind::Mulligan => Self::best_by(d, |c| i64::from(*c == Choice::Keep)),
            // "You may": yes (the first option).
            // Scry keeps, surveil keeps, and a counter's ransom is paid.
            DecisionKind::Bottom
            | DecisionKind::AssignCombatDamage { .. }
            | DecisionKind::OrderTriggers
            | DecisionKind::ChooseReplacement
            | DecisionKind::YouMay { .. }
            | DecisionKind::CastFromExile { .. }
            | DecisionKind::Scry { .. }
            | DecisionKind::Surveil { .. }
            | DecisionKind::ChooseColor
            | DecisionKind::ChooseType
            | DecisionKind::SearchLibrary
            | DecisionKind::PayOrCounter { .. }
            | DecisionKind::TopOrBottom { .. }
            | DecisionKind::Kicker { .. }
            | DecisionKind::Buyback { .. }
            | DecisionKind::ChooseCard
            | DecisionKind::ChooseOption { .. }
            | DecisionKind::Offspring { .. }
            | DecisionKind::Bargain { .. }
            | DecisionKind::Casualty { .. }
            | DecisionKind::Teamwork { .. }
            | DecisionKind::Gift { .. }
            | DecisionKind::OptionalCost { .. }
            | DecisionKind::Splice { .. }
            | DecisionKind::Conspire { .. }
            | DecisionKind::CopyTarget { .. }
            | DecisionKind::FormBand { .. }
            | DecisionKind::ChooseAdditionalCost { .. }
            // Phyrexian symbols paid with mana where it can.
            | DecisionKind::PhyrexianLife { .. }
            | DecisionKind::PutFromHand => 0,
            // Keep the newest (the engine lists them oldest first).
            // The newest legend, and the largest X the mana allows.
            DecisionKind::LegendRule
            | DecisionKind::ChooseX { .. }
            | DecisionKind::Replicate { .. }
            | DecisionKind::Multikicker { .. } => u32::try_from(d.options.len() - 1).unwrap_or(0),
            // Attack a planeswalker the attacker can finish; otherwise the player.
            DecisionKind::ChooseAttackTarget { attacker } => Self::best_by(d, |c| match c {
                Choice::AttackTarget(Target::Player(_)) => 5,
                Choice::AttackTarget(Target::Object(pw)) => {
                    let power = Self::chars(state, attacker).power.max(0);
                    let loyalty = state
                        .objects
                        .get(*pw)
                        .map_or(0, |o| o.counters(CounterKind::Loyalty));
                    if u32::try_from(power).unwrap_or(0) >= loyalty {
                        10
                    } else {
                        2
                    }
                }
                _ => i64::MIN,
            }),
            // Sacrifice the cheapest permanent.
            DecisionKind::ChooseSacrifice { .. } | DecisionKind::Edict => {
                Self::best_by(d, |c| match c {
                    Choice::Sacrifice(id) => {
                        let def = state.def_of(*id).expect("permanent");
                        -i64::from(def.mana_cost.mana_value())
                    }
                    _ => i64::MIN,
                })
            }
            // Copy the biggest creature on offer.
            DecisionKind::ChooseCopy => Self::best_by(d, |c| match c {
                Choice::CopyOf { def, .. } => {
                    let p = state.printed(*def);
                    i64::from(value(&p))
                }
                Choice::NoCopy => -1,
                _ => i64::MIN,
            }),
            // A mode with a worthwhile target beats one without; untargeted
            // modes are fine.
            DecisionKind::ChooseMode { spell } => Self::best_by(d, |c| match c {
                Choice::Mode(i) => {
                    let def = state.def_of(spell).expect("spell on the stack");
                    let Some((specs, effects)) = def.spell_variants().get(*i).copied() else {
                        return i64::MIN;
                    };
                    if specs.is_empty() {
                        return 5;
                    }
                    let best = state
                        .battlefield
                        .iter()
                        .map(|o| Target::Object(*o))
                        .chain(state.players_in_game().map(Target::Player))
                        .filter(|t| specs.iter().any(|s| state.is_legal_target(me, *s, *t)))
                        .map(|t| Self::score_target(state, me, effects, None, t))
                        .max()
                        .unwrap_or(i32::MIN);
                    if best > 0 { 10 + i64::from(best) } else { -1 }
                }
                _ => i64::MIN,
            }),
            DecisionKind::PriorityAction => Self::best_by(d, |c| match c {
                Choice::PlayLand(_) => 1_000,
                Choice::Cast(id) => {
                    let def = state.def_of(*id).expect("card in hand");
                    let mv = i64::from(def.mana_cost.mana_value());
                    // Cast creatures freely; hold targeted spells for a
                    // worthwhile target (the target scorer decides, but a
                    // spell with only poor targets should stay in hand).
                    let has_good_target = def.spell_ability().is_none_or(|(specs, _)| {
                        specs.is_empty()
                            || state
                                .battlefield
                                .iter()
                                .map(|o| Target::Object(*o))
                                .chain(state.players_in_game().map(Target::Player))
                                .any(|t| {
                                    specs.iter().any(|s| state.is_legal_target(me, *s, t))
                                        && Self::target_score(state, me, *id, t) > 0
                                })
                    });
                    if has_good_target { 100 + mv } else { -1 }
                }
                Choice::Activate {
                    source, ability, ..
                } => {
                    if d.options.iter().zip(&blocked).any(|(o, b)| *b && o == c) {
                        return -100;
                    }
                    // Targeted abilities with a worthwhile target are worth
                    // using (damage, destruction, equipping); untargeted
                    // ones (firebreathing, sacrifice outlets) are left alone.
                    let specs = state.pool.ability(*ability).targets();
                    // Loyalty abilities are free value; use the untargeted
                    // ones every turn.
                    let loyalty = matches!(
                        state.pool.ability(*ability),
                        AbilityDef::Activated(a) if a.is_loyalty()
                    );
                    if specs.is_empty() {
                        return if loyalty { 10 } else { -5 };
                    }
                    let good = state
                        .battlefield
                        .iter()
                        .map(|o| Target::Object(*o))
                        .chain(state.players_in_game().map(Target::Player))
                        .any(|t| {
                            specs.iter().any(|s| state.is_legal_target(me, *s, t))
                                && Self::ability_target_score(state, me, *ability, t) > 0
                        });
                    if good {
                        // Costs are paid from the same mana as spells: use
                        // spare mana after casting.
                        let _ = source;
                        50
                    } else {
                        -5
                    }
                }
                Choice::Pass => 0,
                _ => -10,
            }),
            DecisionKind::ChooseTarget { spell, .. } => {
                // A divided spell spreads thinner with each target: stop
                // unless the next one is worth it.
                let divided = state.effects_of(spell).iter().any(|e| {
                    matches!(
                        e,
                        Effect::DealDamageDivided { .. } | Effect::DistributeCounters { .. }
                    )
                });
                Self::best_by(d, |c| match c {
                    Choice::Target(t) => i64::from(Self::target_score(state, me, spell, *t)),
                    // Declining an optional target ("up to two").
                    Choice::Done => i64::from(divided),
                    _ => i64::MIN,
                })
            }
            DecisionKind::Divide { spell } => Self::best_by(d, |c| match c {
                Choice::Divide(parts) => Self::division_score(state, me, spell, parts),
                _ => i64::MIN,
            }),
            DecisionKind::DeclareAttackers => {
                let opp = state.opponent(me);
                let eligible: Vec<ObjId> = d
                    .options
                    .iter()
                    .flat_map(|c| match c {
                        Choice::Attackers(set) => set.clone(),
                        Choice::AddAttacker(id) => vec![*id],
                        _ => Vec::new(),
                    })
                    .collect();
                let total_power: i32 = eligible
                    .iter()
                    .map(|id| Self::chars(state, *id).power().max(0))
                    .sum();
                let alpha = total_power >= state.player(opp).life
                    && Self::untapped_creatures(state, opp).is_empty();
                let wanted: Vec<ObjId> = eligible
                    .iter()
                    .copied()
                    .filter(|id| alpha || Self::safe_attacker(state, *id, me))
                    .collect();
                Self::best_by(d, |c| match c {
                    Choice::Attackers(set) => {
                        let hits = set.iter().filter(|id| wanted.contains(id)).count();
                        let misses = set.len() - hits;
                        i64::try_from(hits).unwrap_or(0) * 10
                            - i64::try_from(misses).unwrap_or(0) * 10
                    }
                    Choice::AddAttacker(id) => {
                        if wanted.contains(id) {
                            1
                        } else {
                            -1
                        }
                    }
                    Choice::Done => 0,
                    _ => i64::MIN,
                })
            }
            DecisionKind::DeclareBlockers => Self::best_by(d, |c| match c {
                Choice::Blocks(set) => set
                    .iter()
                    .map(|(b, a)| i64::from(Self::block_score(state, me, *b, *a)))
                    .sum(),
                Choice::AddBlock { blocker, attacker } => {
                    let s = i64::from(Self::block_score(state, me, *blocker, *attacker));
                    if s > 0 { s } else { i64::MIN / 2 }
                }
                Choice::Done => 0,
                _ => i64::MIN,
            }),
            DecisionKind::Discard | DecisionKind::ChooseDiscardCost { .. } => {
                Self::best_by(d, |c| match c {
                    Choice::Discard { def, .. } => {
                        let def = state.pool.get(*def);
                        if def.is_land() {
                            10
                        } else {
                            -i64::from(def.mana_cost.mana_value())
                        }
                    }
                    _ => i64::MIN,
                })
            }
        }
    }
}
