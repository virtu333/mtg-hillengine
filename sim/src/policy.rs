//! The fast policy: rules of thumb for every decision the engine asks.
//!
//! It is what a player does without thinking hard: play a land, spend
//! the mana on the best thing in hand, hold counterspells for the
//! opponent's turn, aim removal at something that dies, attack when
//! nothing eats the attacker for free, block to kill or to survive. It
//! knows cards only through `profile` and positions only through `eval`.
//!
//! It has two jobs. The lookahead (`search`) plays both seats with it to
//! see where a choice leads, so it has to be cheap: a few microseconds a
//! decision, nothing simulated. And it answers the decisions the
//! lookahead doesn't cover (mulligans, scry, what to discard).

use antikythera_agents::ActivationGuard;
use antikythera_core::card::{AbilityDef, CardDef, CardPool, CardRef, CounterKind, Keyword, Layout, Mode, Supertype, TargetSpec};
use antikythera_core::decision::{Choice, ChoiceId, Decision, DecisionKind};
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::{AltCast, Characteristics, Flow, GameState, ObjKind, Target, Zone};
use antikythera_core::turn::Step;

use crate::cards;
use crate::eval;
use crate::role::{self, Role};
use crate::profile::{self as pf, Entry, Profile};

/// When in the turn a priority decision falls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Timing {
    /// Own main phase, nothing on the stack.
    Main,
    /// The opponent's spell or ability is on top of the stack.
    Respond,
    /// The opponent's end step, nothing on the stack.
    TheirEnd,
    /// The opponent's beginning of combat: the last moment to tap a
    /// creature before it can be declared as an attacker.
    TheirCombat,
    /// The opponent's combat once attackers are declared.
    TheirAttack,
    /// Own combat once blockers are declared.
    MyCombat,
    /// The opponent's combat once our blockers are declared.
    TheirBlocked,
    Other,
}

pub fn timing(state: &GameState, me: PlayerId) -> Timing {
    if let Some(top) = state.stack.last() {
        let theirs = state.objects.get(*top).is_some_and(|o| o.controller != me);
        return if theirs { Timing::Respond } else { Timing::Other };
    }
    timing_of_step(state, me)
}

/// The timing `spell` was cast at, asked while its modes and targets are
/// chosen: what was on top of the stack before it.
fn timing_of_cast(state: &GameState, me: PlayerId, spell: ObjId) -> Timing {
    match state.stack.iter().rev().find(|id| **id != spell).and_then(|id| state.objects.get(*id)) {
        Some(o) if o.controller != me => Timing::Respond,
        Some(_) => Timing::Other,
        None => timing_of_step(state, me),
    }
}

/// The opponent's spell or ability nearest the top of the stack: what an
/// answer cast now, or being cast, answers.
fn facing(state: &GameState, me: PlayerId) -> Option<ObjId> {
    state.stack.iter().rev().find(|id| state.objects.get(**id).is_some_and(|o| o.controller != me)).copied()
}

fn timing_of_step(state: &GameState, me: PlayerId) -> Timing {
    let my_turn = state.active_player == me;
    match (my_turn, state.step) {
        (true, Step::PrecombatMain | Step::PostcombatMain) => Timing::Main,
        (false, Step::End) => Timing::TheirEnd,
        (false, Step::BeginningOfCombat) if state.creatures_of(state.active_player).any(|id| about_to_attack(state, id)) => Timing::TheirCombat,
        (false, Step::DeclareAttackers) if state.combat.as_ref().is_some_and(|c| !c.attackers.is_empty()) => Timing::TheirAttack,
        (true, Step::DeclareBlockers) if state.combat.as_ref().is_some_and(|c| !c.attackers.is_empty()) => Timing::MyCombat,
        (false, Step::DeclareBlockers) if state.combat.as_ref().is_some_and(|c| c.attackers.iter().any(|a| !a.blockers.is_empty())) => Timing::TheirBlocked,
        _ => Timing::Other,
    }
}

#[derive(Default)]
pub struct Policy {
    mulligans: u32,
    guard: ActivationGuard,
    /// The turn on which this player keeps its mana for the opponent's
    /// turn: nothing is cast at sorcery speed.
    pub hold_turn: u32,
    /// A strategic model to choose cards by (`cards`); the rules without.
    pub cards: Option<&'static crate::strat::Model>,
    /// Every deck plays by the same rules: none of what a deck's role
    /// adds (`control`). The pilot of before the roles, for comparisons.
    pub no_role: bool,
    /// An attacker goes at a planeswalker only when its own power removes
    /// it, as before 2026-12-18: attackers are not sent together.
    pub lone_attackers: bool,
    /// Mulligans and the cards put on the bottom as before 2026-12-25: any
    /// five cards are kept, and a spell goes to the bottom by its printed
    /// cost and colours.
    pub old_hands: bool,
    /// Each seat's role, once read.
    pub roles: [Option<Role>; 2],
}

/// The combat damage a creature deals over a combat: twice its power
/// with double strike.
fn hit(c: &Characteristics) -> i32 {
    let p = c.power().max(0);
    if c.has(Keyword::DoubleStrike) { 2 * p } else { p }
}

/// What a blocked attacker still deals to the player: nothing, or with
/// trample what is left over its blockers' toughness (one point each
/// with deathtouch).
fn past_blockers(a: &Characteristics, toughness: i32, blockers: i32) -> i32 {
    if !a.has(Keyword::Trample) {
        return 0;
    }
    let soak = if a.has(Keyword::Deathtouch) { blockers } else { toughness.max(0) };
    (hit(a) - soak).max(0)
}

/// Whether `a` deals lethal combat damage to `b` (`b_damage` already on it).
fn kills(a: &Characteristics, b: &Characteristics, b_damage: u32) -> bool {
    if a.power() <= 0 || b.has(Keyword::Indestructible) {
        return false;
    }
    a.has(Keyword::Deathtouch) || hit(a) >= b.toughness() - i32::try_from(b_damage).unwrap_or(0)
}

/// Whether `a` kills `b` in a fight where first strike counts: a first
/// striker whose first blow kills takes nothing back.
fn wins_fight(a: &Characteristics, a_damage: u32, b: &Characteristics, b_damage: u32) -> (bool, bool) {
    let first = |c: &Characteristics| c.has(Keyword::FirstStrike) || c.has(Keyword::DoubleStrike);
    let fast = |x: &Characteristics, y: &Characteristics, y_damage: u32| {
        first(x)
            && !first(y)
            && x.power() > 0
            && !y.has(Keyword::Indestructible)
            && (x.has(Keyword::Deathtouch) || x.power() >= y.toughness() - i32::try_from(y_damage).unwrap_or(0))
    };
    let mut a_kills = kills(a, b, b_damage);
    let mut b_kills = kills(b, a, a_damage);
    if fast(a, b, b_damage) {
        b_kills = false;
    }
    if fast(b, a, a_damage) {
        a_kills = false;
    }
    (a_kills, b_kills)
}

/// The least combat damage `attackers` deal to the defending player
/// however `blockers` block: each blocker stops one attacker it can
/// block, an attacker with menace takes two, and a blocked trampler
/// deals what is left over. Exact for small combats; for large ones each
/// attacker, biggest first, takes the blocker that could stop the fewest
/// of the others.
fn least_through(attackers: &[&Characteristics], blockers: &[&Characteristics]) -> i32 {
    let mut order: Vec<&Characteristics> = attackers.iter().copied().filter(|a| hit(a) > 0).collect();
    order.sort_by_key(|a| -hit(a));
    let mut used = vec![false; blockers.len()];
    if order.len() <= 5 && blockers.len() <= 6 {
        return least_from(&order, blockers, &mut used);
    }
    let mut dmg = 0;
    for (k, a) in order.iter().enumerate() {
        let need = if a.has(Keyword::Menace) { 2 } else { 1 };
        // How many of the attackers still to come a blocker could stop.
        let flex = |i: usize| order[k + 1..].iter().filter(|x| !evades(x, blockers[i])).count();
        let mut free: Vec<usize> = (0..blockers.len()).filter(|i| !used[*i] && !evades(a, blockers[*i])).collect();
        free.sort_by_key(|i| (flex(*i), -blockers[*i].toughness()));
        if free.len() >= need {
            let mut soak = 0;
            for i in free.into_iter().take(need) {
                used[i] = true;
                soak += blockers[i].toughness();
            }
            dmg += past_blockers(a, soak, need as i32);
        } else {
            dmg += hit(a);
        }
    }
    dmg
}

/// `least_through` by trying every block of the first attacker, then the
/// rest.
fn least_from(attackers: &[&Characteristics], blockers: &[&Characteristics], used: &mut [bool]) -> i32 {
    let Some((a, rest)) = attackers.split_first() else { return 0 };
    // Unblocked.
    let mut best = hit(a) + least_from(rest, blockers, used);
    let able: Vec<usize> = (0..blockers.len()).filter(|i| !used[*i] && !evades(a, blockers[*i])).collect();
    if a.has(Keyword::Menace) {
        for (x, i) in able.iter().enumerate() {
            for j in &able[x + 1..] {
                used[*i] = true;
                used[*j] = true;
                let d = past_blockers(a, blockers[*i].toughness() + blockers[*j].toughness(), 2) + least_from(rest, blockers, used);
                used[*i] = false;
                used[*j] = false;
                best = best.min(d);
            }
        }
    } else {
        for i in able {
            if best == 0 {
                break;
            }
            used[i] = true;
            let d = past_blockers(a, blockers[i].toughness(), 1) + least_from(rest, blockers, used);
            used[i] = false;
            best = best.min(d);
        }
    }
    best
}

fn evades(attacker: &Characteristics, blocker: &Characteristics) -> bool {
    attacker.has(Keyword::Unblockable) || (attacker.has(Keyword::Flying) && !(blocker.has(Keyword::Flying) || blocker.has(Keyword::Reach)))
}

/// The two of `blockers` that gang up on an attacker at a profit, if
/// any: together they kill it, and what it takes with it is worth less
/// than it is. `blockers` are the creatures that can block it, each with
/// the damage already on it and its worth. Returns their indices and the
/// profit.
fn gang_block(a: &Characteristics, a_damage: u32, a_value: f64, blockers: &[(Characteristics, u32, f64)]) -> Option<(usize, usize, f64)> {
    if a.has(Keyword::Indestructible) || a.has(Keyword::FirstStrike) || a.has(Keyword::DoubleStrike) {
        return None;
    }
    let left = a.toughness() - i32::try_from(a_damage).unwrap_or(0);
    let power = a.power().max(0);
    let touch = a.has(Keyword::Deathtouch);
    let mut best: Option<(usize, usize, f64)> = None;
    for i in 0..blockers.len() {
        for j in i + 1..blockers.len() {
            let (c1, d1, v1) = &blockers[i];
            let (c2, d2, v2) = &blockers[j];
            let deadly = (c1.has(Keyword::Deathtouch) && c1.power() > 0) || (c2.has(Keyword::Deathtouch) && c2.power() > 0);
            if !deadly && c1.power().max(0) + c2.power().max(0) < left {
                continue;
            }
            // What it takes to kill each of them (nothing does it for an
            // indestructible one).
            let need = |c: &Characteristics, d: u32| -> i32 {
                if c.has(Keyword::Indestructible) {
                    i32::MAX / 4
                } else if touch {
                    1
                } else {
                    (c.toughness() - i32::try_from(d).unwrap_or(0)).max(1)
                }
            };
            let (n1, n2) = (need(c1, *d1), need(c2, *d2));
            let lost = if power >= n1 + n2 {
                v1 + v2
            } else {
                let mut l: f64 = 0.0;
                if power >= n1 {
                    l = l.max(*v1);
                }
                if power >= n2 {
                    l = l.max(*v2);
                }
                l
            };
            let gain = a_value - lost;
            if gain >= 0.5 && best.is_none_or(|(_, _, g)| gain > g) {
                best = Some((i, j, gain));
            }
        }
    }
    best
}

fn index_of(d: &Decision, want: &Choice) -> Option<ChoiceId> {
    d.options.iter().position(|c| c == want).and_then(|i| u32::try_from(i).ok())
}

fn best_by<F: FnMut(usize, &Choice) -> f64>(d: &Decision, mut score: F) -> ChoiceId {
    let mut best = (0usize, f64::NEG_INFINITY);
    for (i, c) in d.options.iter().enumerate() {
        let s = score(i, c);
        if s > best.1 {
            best = (i, s);
        }
    }
    u32::try_from(best.0).unwrap_or(0)
}

fn same_set<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

/// Lands a player controls, and how many of them are untapped.
pub fn lands_of(state: &GameState, p: PlayerId) -> (u32, u32) {
    let mut all = 0;
    let mut untapped = 0;
    for id in state.permanents_of(p) {
        let o = &state.objects[id];
        if state.pool.get(o.def).is_land() {
            all += 1;
            if !o.tapped {
                untapped += 1;
            }
        }
    }
    (all, untapped)
}

/// The most mana value castable from `hand` with `mana` mana: the largest
/// total of spell costs that fits, so two two-drops fill four mana beside
/// a three-drop (a stand-in for a real payment check; colours are not
/// read).
pub(crate) fn best_use(state: &GameState, me: PlayerId, hand: &[ObjId], mana: u32) -> u32 {
    let mana = mana.min(63);
    let fits = u64::MAX >> (63 - mana);
    // The totals some of the spells add up to, as a bit set.
    let mut sums = 1u64;
    for o in hand.iter().filter_map(|id| state.objects.get(*id)).filter(|o| !state.pool.get(o.def).is_land()) {
        let cost = pf::cost_now(state, me, o.def);
        if cost > 0 && cost <= mana {
            sums = (sums | sums << cost) & fits;
        }
    }
    63 - sums.leading_zeros()
}

/// Colours of the coloured mana symbols in a cost, as a WUBRG bit set.
fn cost_colors(state: &GameState, card: CardRef) -> u8 {
    pf::land(&state.pool, card).cost_colors
}

/// Whether lands that make `colors` can pay the coloured symbols of the
/// card's cost or of another way to cast it from hand: an adventure, an
/// omen, a half of a split card, the other face of a modal card. (A
/// prepare spell is never cast from hand, and an aftermath half only from
/// the graveyard; the second is not told apart here.)
fn pays_card(pool: &CardPool, def: &CardDef, colors: u8) -> bool {
    pays_colors(def, colors)
        || (matches!(def.layout, Layout::Adventure | Layout::Omen | Layout::Split | Layout::ModalDfc)
            && def.faces.iter().map(|f| pool.get(*f)).any(|f| !f.is_land() && f.mana_cost.mana_value() > 0 && pays_colors(f, colors)))
}

/// Whether lands that make `colors` (a WUBRG bit set) can pay the coloured
/// symbols of a cost. A hybrid symbol asks for either of its colours, and
/// one that life or generic mana also pays asks for none. A colourless
/// symbol ({C}) is taken as paid: which lands make colourless is not read.
fn pays_colors(def: &CardDef, colors: u8) -> bool {
    let text = format!("{}", def.mana_cost).to_lowercase();
    text.split('{').filter_map(|s| s.split_once('}').map(|(sym, _)| sym)).all(|sym| {
        let need = ['w', 'u', 'b', 'r', 'g'].iter().enumerate().filter(|(_, c)| sym.contains(**c)).fold(0u8, |a, (i, _)| a | 1 << i);
        if sym.contains('/') {
            need == 0 || need & colors != 0 || sym.contains('p') || sym.bytes().any(|b| b.is_ascii_digit())
        } else {
            need & !colors == 0
        }
    })
}

/// Whether the untapped lands pay for `first` and then for `second`: the
/// mana of both, and the colours of each, one land making one mana.
fn pays_both(state: &GameState, me: PlayerId, first: CardRef, second: CardRef) -> bool {
    let lands: Vec<pf::Land> = state.permanents_of(me).map(|id| &state.objects[id]).filter(|o| !o.tapped && state.pool.get(o.def).is_land()).map(|o| pf::land(&state.pool, o.def)).collect();
    let (one, two) = (pf::cost_now(state, me, first), pf::cost_now(state, me, second));
    if (lands.len() as u32) < one + two {
        return false;
    }
    let without = |i: usize| pf::colors_of_lands(lands.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, l)| *l));
    let (a, b) = (state.pool.get(first), state.pool.get(second));
    if one == 1 {
        // The land that pays for the first is gone for the second.
        return (0..lands.len()).any(|i| pays_colors(a, lands[i].colors) && pays_colors(b, without(i)));
    }
    let all = pf::colors_of_lands(lands.iter().copied());
    pays_colors(a, all) && pays_colors(b, all)
}

/// What a fight between `mine` and `foe` gains: their creature when it
/// dies, less ours when that dies. `pump` is what the card adds to ours.
fn fight_value(state: &GameState, mine: ObjId, foe: ObjId, pump: (i8, i8)) -> f64 {
    let (Some(a), Some(b)) = (state.characteristics(mine), state.characteristics(foe)) else { return -100.0 };
    let left = |id: ObjId, toughness: i32| toughness - state.objects.get(id).map_or(0, |o| i32::try_from(o.damage).unwrap_or(0));
    let dies = |hit: i32, by: &Characteristics, left: i32, c: &Characteristics| hit > 0 && (hit >= left || by.has(Keyword::Deathtouch)) && !c.has(Keyword::Indestructible);
    let foe_dies = dies(a.power() + i32::from(pump.0), &a, left(foe, b.toughness()), &b);
    let mine_dies = dies(b.power(), &b, left(mine, a.toughness()) + i32::from(pump.1), &a);
    let won = if foe_dies { eval::permanent_value(state, foe) } else { 0.0 };
    won - if mine_dies { eval::permanent_value(state, mine) } else { 0.0 }
}

/// What an effect with `profile` gains by hitting `t`, a permanent or
/// player on the other side.
fn harm_value(state: &GameState, me: PlayerId, p: Profile, t: Target) -> f64 {
    let opp = state.opponent(me);
    match t {
        Target::Player(who) if who == opp => {
            if p.is(pf::BURN) && p.damage > 0 && p.damage < 99 && i32::from(p.damage) >= state.player(opp).life {
                1000.0
            } else if p.is(pf::BURN | pf::DISCARD) {
                0.6
            } else {
                0.3
            }
        }
        Target::Player(_) => -100.0,
        Target::Object(id) => {
            let Some(o) = state.objects.get(id) else { return -100.0 };
            if o.controller == me {
                return -100.0;
            }
            let Some(c) = state.characteristics(id) else { return 0.0 };
            if c.is_land() && !c.is_creature() {
                return 0.4;
            }
            if p.is(pf::FIGHT) {
                if !c.is_creature() {
                    return 0.0;
                }
                return state.creatures_of(me).map(|mine| fight_value(state, mine, id, p.pump)).fold(-100.0, f64::max);
            }
            let v = eval::permanent_value(state, id);
            let hits = p.damage == 0 || p.damage == 99;
            if c.is_creature() {
                let left = c.toughness() - i32::try_from(o.damage).unwrap_or(0);
                if hits || (i32::from(p.damage) >= left && !c.has(Keyword::Indestructible)) { v } else { 0.2 }
            } else if c.is_planeswalker() {
                let loyalty = o.counters(antikythera_core::card::CounterKind::Loyalty);
                if hits || u32::from(p.damage) >= loyalty { v } else { 0.3 * v }
            } else {
                v
            }
        }
    }
}

/// The best `harm_value` among the legal targets of a spell with these
/// target specs. With no specs (a permanent whose removal is a trigger),
/// the opponent's best nonland permanent. Where the opponent chooses
/// (Strategic Betrayal), the least of their creatures, or the biggest
/// where the text says so.
fn best_harm(state: &GameState, me: PlayerId, specs: &[TargetSpec], p: Profile) -> f64 {
    let opp = state.opponent(me);
    let mut best = f64::NEG_INFINITY;
    if p.is(pf::EDICT) {
        let worth = state.creatures_of(opp).map(|id| eval::permanent_value(state, id));
        let given = if p.is(pf::EDICT_BEST) { worth.reduce(f64::max) } else { worth.reduce(f64::min) };
        best = given.unwrap_or(best);
        if specs.is_empty() {
            // "Each opponent sacrifices a creature" aims at nothing.
            return best;
        }
    }
    for id in state.permanents_of(opp) {
        let t = Target::Object(id);
        if specs.is_empty() || specs.iter().any(|s| state.is_legal_target(me, *s, t)) {
            best = best.max(harm_value(state, me, p, t));
        }
    }
    let t = Target::Player(opp);
    if !specs.is_empty() && specs.iter().any(|s| state.is_legal_target(me, *s, t)) {
        best = best.max(harm_value(state, me, p, t));
    }
    best
}

/// What exiling one of our creatures and returning it gains: its entering
/// trigger again, and a warped card that stays, less what our own Auras
/// on it are worth (and plus theirs). A token does not come back.
fn blink_value(state: &GameState, id: ObjId) -> f64 {
    let Some(o) = state.objects.get(id) else { return 0.0 };
    if o.kind == ObjKind::Token {
        return -5.0;
    }
    let p = pf::of(&state.pool, o.def);
    let enters = if p.is(pf::ENTERS) { 2.0 + 0.2 * f64::from(p.mv) } else { 0.0 };
    let stays = if o.alt == AltCast::Warp { eval::printed_value(state, o.def) } else { 0.0 };
    let auras: f64 = [PlayerId(0), PlayerId(1)]
        .into_iter()
        .flat_map(|p| state.permanents_of(p))
        .filter(|a| state.objects[*a].attached_to == Some(id) && state.pool.get(state.objects[*a].def).is_aura())
        .map(|a| if state.objects[a].controller == o.controller { -1.0 - eval::permanent_value(state, a) } else { eval::permanent_value(state, a) })
        .sum();
    0.5 + enters + stays + auras
}

/// Whether the opponent's spell or ability on top of the stack is aimed
/// at a permanent of ours.
fn aimed_at_ours(state: &GameState, me: PlayerId, which: impl Fn(ObjId) -> bool) -> bool {
    let ours = |t: &Target| matches!(t, Target::Object(id) if which(*id) && state.objects.get(*id).is_some_and(|x| x.controller == me && x.zone == Zone::Battlefield));
    facing(state, me).and_then(|t| state.objects.get(t)).is_some_and(|o| o.targets.iter().any(ours))
}

/// Whether a blink saves this creature from what is aimed at it.
fn blink_saves(state: &GameState, id: ObjId) -> bool {
    state.characteristics(id).is_some_and(|c| c.is_creature()) && blink_value(state, id) > 0.0
}

/// The targets of a permanent's triggers; empty when it has none.
fn trigger_specs(def: &CardDef) -> Vec<TargetSpec> {
    let targets = def.abilities.iter().filter_map(|a| if let AbilityDef::Triggered(t) = a { Some(&t.targets) } else { None });
    targets.flatten().copied().collect()
}

/// The target specs a card's spell would choose among, over all its modes.
fn spell_specs(def: &CardDef) -> Vec<TargetSpec> {
    let direct = def.cast_targets();
    if !direct.is_empty() {
        return direct.to_vec();
    }
    def.spell_variants().iter().flat_map(|(specs, _)| specs.iter().copied()).collect()
}

/// Whether sweeper `def` would kill a creature of this toughness (any
/// creature, where the text gave none): everything but damage or a
/// shrink too small for it, at the card's biggest tier.
fn sweeps(def: &CardDef, toughness: Option<i32>) -> bool {
    let kills = |text: &str| match (pf::sweep_size(&text.to_lowercase()), toughness) {
        (Some(n), Some(t)) => n >= t,
        _ => true,
    };
    match def.modes() {
        Some(modes) if !def.tiered.is_empty() => modes.iter().any(|m| kills(&m.text)),
        _ => kills(&def.oracle_text),
    }
}

/// Whether the opponent's creatures would kill `me` within three attacks
/// as they stand.
fn pressed(state: &GameState, me: PlayerId) -> bool {
    let power: i32 = state.creatures_of(state.opponent(me)).filter_map(|id| state.characteristics(id)).map(|c| hit(&c)).sum();
    power > 0 && 3 * power >= state.player(me).life
}

/// What a sweeper with this (lowercase) text would kill: the worth of
/// the opponent's creatures that go, and of ours. Damage counts against
/// what is left of each creature's toughness.
fn sweep_kills(state: &GameState, me: PlayerId, text: &str) -> (f64, f64) {
    let size = pf::sweep_size(text);
    let spared = pf::sweep_spares(text);
    let bounce = text.contains("return all");
    let total = |p: PlayerId| -> f64 {
        state
            .creatures_of(p)
            .filter(|id| {
                let (Some(c), Some(o)) = (state.characteristics(*id), state.objects.get(*id)) else { return false };
                if spared.is_some_and(|t| state.pool.get(o.def).subtypes.iter().any(|s| s.eq_ignore_ascii_case(t))) {
                    return false;
                }
                match size {
                    Some(n) => !c.has(Keyword::Indestructible) && c.toughness() - i32::try_from(o.damage).unwrap_or(0) <= n,
                    None => bounce || !c.has(Keyword::Indestructible),
                }
            })
            .map(|id| eval::permanent_value(state, id))
            .sum()
    };
    (total(state.opponent(me)), total(me))
}

/// What a sweep with this text gains over what it should for `cost`
/// mana: it has to kill clearly more of theirs than of ours, and more
/// the more it costs. Zero or more means cast it.
fn sweep_gain(state: &GameState, me: PlayerId, text: &str, cost: u32) -> f64 {
    patient_sweep_gain(state, me, text, cost, 1.0)
}

/// `sweep_gain` with the bar `patience` times as high: a player in no
/// hurry asks more of a sweep.
fn patient_sweep_gain(state: &GameState, me: PlayerId, text: &str, cost: u32, patience: f64) -> f64 {
    let (theirs, ours) = sweep_kills(state, me, text);
    theirs - ours - patience * (1.5 + 0.8 * f64::from(cost))
}

/// The gain of the best version of sweeper `def` that `mana` pays for: a
/// tiered card (Fire Magic) is as big as the tier paid.
fn best_sweep(state: &GameState, me: PlayerId, def: &CardDef, mana: u32) -> f64 {
    best_patient_sweep(state, me, def, mana, 1.0)
}

fn best_patient_sweep(state: &GameState, me: PlayerId, def: &CardDef, mana: u32, patience: f64) -> f64 {
    let base = def.mana_cost.mana_value();
    match def.modes() {
        Some(modes) if !def.tiered.is_empty() => modes
            .iter()
            .zip(&def.tiered)
            .map(|(m, extra)| (m, base + extra.mana_value()))
            .filter(|(_, cost)| *cost <= mana)
            .map(|(m, cost)| patient_sweep_gain(state, me, &m.text.to_lowercase(), cost, patience))
            .fold(f64::NEG_INFINITY, f64::max),
        _ => patient_sweep_gain(state, me, &def.oracle_text.to_lowercase(), base, patience),
    }
}

/// The profile of whatever is choosing targets or modes: a spell (its
/// chosen mode if modal), or an ability on the stack (its source's card).
fn stack_profile(state: &GameState, spell: ObjId) -> Profile {
    let Some(o) = state.objects.get(spell) else { return Profile::default() };
    if let Some(a) = o.ability {
        if let AbilityDef::Activated(act) = state.pool.ability(a.ability) {
            return pf::of_ability(a.ability, &act.text);
        }
        return pf::of(&state.pool, a.def);
    }
    if let Some(modes) = state.modes_of(spell) {
        let m = usize::from(o.cast.mode());
        if let Some(mode) = modes.get(m) {
            return pf::of_mode(o.def, m, &mode.text);
        }
    }
    pf::of(&state.pool, o.def)
}

/// The part of a (lowercase) card text that taps creatures as the card is
/// cast: a spell's own effect ("tap target creature", also after another
/// sentence) or the trigger of the card itself entering ("when this
/// creature enters, tap up to two target creatures", also behind a name
/// for the ability: "wasp's sting — when the wondrous wasp enters, tap up
/// to one target creature"). Gives how many creatures it taps, and how
/// many targets the same ability names before them. `None` for "untap
/// target creature", for one mode among several, for an activated
/// ability, for an ability given to another permanent (in quotes), and
/// for a trigger with another condition (valiant, a land entering, an
/// attack).
fn tap_clause(text: &str) -> Option<(usize, usize)> {
    const PHRASES: [(&str, usize); 4] =
        [("tap up to two target creatures", 2), ("tap two target creatures", 2), ("tap up to one target creature", 1), ("tap target creature", 1)];
    for line in text.lines().map(str::trim) {
        // A mode may not be the one chosen.
        if line.starts_with('•') {
            continue;
        }
        for (phrase, n) in PHRASES {
            let Some(at) = line.find(phrase) else { continue };
            let before = &line[..at];
            if before.chars().next_back().is_some_and(char::is_alphabetic) {
                // "untap target creature"
                continue;
            }
            if before.contains(": ") {
                // A cost: an activated ability, used later if at all.
                continue;
            }
            if before.matches('"').count() % 2 == 1 {
                // An ability the card gives to another permanent.
                continue;
            }
            // An ability word or the ability's own name comes before the
            // ability itself.
            let ability = before.rsplit(" — ").next().unwrap_or(before);
            // "When you do" further on is still the same spell or trigger.
            let triggered = ability.starts_with("when ") || ability.starts_with("whenever ") || ability.starts_with("at the beginning");
            if triggered && !enters_itself(ability) {
                continue;
            }
            return Some((n, ability.matches("target").count()));
        }
    }
    None
}

/// Whether a (lowercase) trigger is the card itself entering: "when this
/// creature enters", "when the wondrous wasp enters", "whenever this
/// creature or another creature you control enters". Not "whenever a land
/// you control enters".
fn enters_itself(trigger: &str) -> bool {
    let Some(rest) = trigger.strip_prefix("when ").or_else(|| trigger.strip_prefix("whenever ")) else { return false };
    let Some(end) = rest.find(" enters") else { return false };
    let subject = &rest[..end];
    subject.starts_with("this ")
        || !(["a ", "an ", "another ", "one or more ", "each ", "any "].iter().any(|w| subject.starts_with(w)) || subject.contains(" you control") || subject.contains(" controls"))
}

/// The tap among the targets this spell or ability on the stack is
/// choosing: for an activated ability its own effect ("{3}{u}, {t}: tap
/// target creature", and not the card's other abilities), else what the
/// card taps as it is cast.
fn tap_of(state: &GameState, spell: ObjId, card_text: &str) -> Option<(usize, usize)> {
    if let Some(a) = state.objects.get(spell).and_then(|o| o.ability)
        && let AbilityDef::Activated(act) = state.pool.ability(a.ability)
    {
        let own = act.text.to_lowercase();
        return tap_clause(own.split_once(": ").map_or(own.as_str(), |(_, effect)| effect));
    }
    tap_clause(card_text)
}

/// Whether the opponent's creature could be declared as an attacker in
/// the combat about to start.
fn about_to_attack(state: &GameState, id: ObjId) -> bool {
    can_attack(state, id, false) && state.characteristics(id).is_some_and(|c| !c.has(Keyword::CantAttack))
}

/// The damage a tap effect with this text takes out of the opponent's
/// coming attack: the hardest hitters that could attack, as many as it
/// taps.
fn tap_saves(state: &GameState, me: PlayerId, text: &str) -> i32 {
    let Some((n, _)) = tap_clause(text) else { return 0 };
    let mut hits: Vec<i32> = state.creatures_of(state.opponent(me)).filter(|id| about_to_attack(state, *id)).filter_map(|id| state.characteristics(id)).map(|c| hit(&c)).collect();
    hits.sort_unstable_by(|a, b| b.cmp(a));
    hits.iter().take(n).sum()
}

/// Whether a creature could be declared as an attacker this turn, as
/// far as tapping and summoning sickness go.
fn can_attack(state: &GameState, id: ObjId, haste_given: bool) -> bool {
    let Some(o) = state.objects.get(id) else { return false };
    let Some(c) = state.characteristics(id) else { return false };
    !o.tapped && !c.has(Keyword::Defender) && (o.controlled_since_turn_start || haste_given || c.has(Keyword::Haste))
}

/// The creature of `me`'s in combat that a pump of `+power/+toughness`
/// helps most, and by how much: 1000 for lethal damage, the value of the
/// creature saved and the creature killed for a fight it turns, a little
/// for extra damage from an unblocked attacker. None when it helps
/// nothing.
fn combat_pump(state: &GameState, me: PlayerId, pump: (i8, i8)) -> Option<(ObjId, f64)> {
    let combat = state.combat.as_ref()?;
    let (pp, pt) = (i32::from(pump.0), i32::from(pump.1));
    let opp = state.opponent(me);
    let left = |id: ObjId| -> Option<(i32, i32, bool, bool)> {
        let c = state.characteristics(id)?;
        let o = state.objects.get(id)?;
        Some((c.power(), c.toughness() - i32::try_from(o.damage).unwrap_or(0), c.has(Keyword::Deathtouch), c.has(Keyword::Indestructible)))
    };
    // One of ours (pumped or not) against the creatures it fights:
    // (ours dies, ours kills the first of them).
    let fight = |mine: ObjId, theirs: &[ObjId], dp: i32, dt: i32| -> Option<(bool, bool)> {
        let (p, t, death, indestructible) = left(mine)?;
        let mut taken = 0;
        let mut touched = false;
        let mut need = i32::MAX;
        for id in theirs {
            let (bp, bt, bdeath, bind) = left(*id)?;
            taken += bp.max(0);
            touched |= bdeath && bp > 0;
            if !bind {
                need = need.min(bt);
            }
        }
        let dies = !indestructible && (touched || taken >= t + dt);
        let kills = need != i32::MAX && p + dp > 0 && (death || p + dp >= need);
        Some((dies, kills))
    };
    let mut best: Option<(ObjId, f64)> = None;
    let mut consider = |id: ObjId, s: f64| {
        if best.is_none_or(|(_, b)| s > b) {
            best = Some((id, s));
        }
    };
    if state.active_player == me {
        let life = state.player(opp).life;
        let open: i32 = combat
            .attackers
            .iter()
            .filter(|a| !a.blocked && matches!(a.attacking, Target::Player(q) if q == opp))
            .filter_map(|a| state.characteristics(a.id))
            .map(|c| c.power().max(0))
            .sum();
        for a in &combat.attackers {
            if state.objects.get(a.id).is_none_or(|o| o.controller != me) {
                continue;
            }
            if !a.blocked {
                if matches!(a.attacking, Target::Player(q) if q == opp) && pp > 0 {
                    consider(a.id, if open + pp >= life { 1000.0 } else { 0.5 * f64::from(pp) });
                }
                continue;
            }
            let theirs: Vec<ObjId> = a.blockers.iter().copied().collect();
            if theirs.is_empty() {
                continue;
            }
            let (Some((dies, kills)), Some((dies2, kills2))) = (fight(a.id, &theirs, 0, 0), fight(a.id, &theirs, pp, pt)) else { continue };
            let mut gain = 0.0;
            if dies && !dies2 {
                gain += eval::permanent_value(state, a.id);
            }
            if !kills && kills2 {
                gain += theirs.iter().map(|b| eval::permanent_value(state, *b)).fold(f64::INFINITY, f64::min);
            }
            if gain > 0.0 {
                consider(a.id, 2.0 + gain);
            }
        }
    } else {
        for a in &combat.attackers {
            for b in &a.blockers {
                if state.objects.get(*b).is_none_or(|o| o.controller != me) || a.blockers.len() != 1 {
                    continue;
                }
                let (Some((dies, kills)), Some((dies2, kills2))) = (fight(*b, &[a.id], 0, 0), fight(*b, &[a.id], pp, pt)) else { continue };
                let mut gain = 0.0;
                if dies && !dies2 {
                    gain += eval::permanent_value(state, *b);
                }
                if !kills && kills2 {
                    gain += eval::permanent_value(state, a.id);
                }
                if gain > 0.0 {
                    consider(*b, 2.0 + gain);
                }
            }
        }
    }
    best
}

impl Policy {
    pub fn new() -> Self {
        Policy::default()
    }

    /// A policy for a lookahead: no history, holding its mana on
    /// `hold_turn`.
    pub fn fresh(hold_turn: u32) -> Self {
        Policy { hold_turn, ..Policy::default() }
    }

    pub fn choose(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        if d.options.len() <= 1 {
            return 0;
        }
        let c = self.pick(state, d);
        self.note(d, c);
        c
    }

    /// Record a choice made for this player (by the lookahead, say).
    pub fn note(&mut self, d: &Decision, choice: ChoiceId) {
        if let Some(c) = d.options.get(choice as usize) {
            self.guard.note(c);
            if matches!(d.kind, DecisionKind::Mulligan) && *c == Choice::Mulligan {
                self.mulligans += 1;
            }
        }
    }

    pub fn allows(&mut self, state: &GameState, c: &Choice) -> bool {
        self.guard.allows(state, c)
    }

    #[allow(clippy::too_many_lines)] // one arm per decision kind
    fn pick(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        let me = d.player;
        match d.kind {
            DecisionKind::Mulligan => self.mulligan(state, d),
            DecisionKind::Bottom => Self::bottom(state, d, self.old_hands),
            DecisionKind::PriorityAction => self.priority(state, d),
            DecisionKind::ChooseTarget { spell, index } | DecisionKind::CopyTarget { spell, index } => Self::target(state, d, spell, index),
            DecisionKind::ChooseMode { spell } => Self::mode(state, d, spell),
            DecisionKind::DeclareAttackers => Self::declare_attackers(state, d),
            DecisionKind::DeclareBlockers => Self::declare_blockers(state, d),
            DecisionKind::AssignCombatDamage { attacker } => Self::assign_damage(state, d, attacker),
            DecisionKind::ChooseAttackTarget { attacker } => self.attack_target(state, d, attacker),
            DecisionKind::Discard | DecisionKind::ChooseDiscardCost { .. } => {
                let settled = cards::after_draw(state, d);
                let (state, d) = settled.as_ref().map_or((state, d), |(s, q)| (s, q));
                self.cards.and_then(|m| cards::discard(m, state, d)).unwrap_or_else(|| Self::discard(state, d))
            }
            DecisionKind::ChooseSacrifice { .. } | DecisionKind::Edict => best_by(d, |_, c| match c {
                Choice::Sacrifice(id) => -eval::permanent_value(state, *id) - if state.def_of(*id).is_some_and(CardDef::is_land) { 3.0 } else { 0.0 },
                _ => f64::NEG_INFINITY,
            }),
            DecisionKind::ChooseCard => self.cards.and_then(|m| cards::choose_card(m, state, d)).unwrap_or_else(|| Self::choose_card(state, d)),
            DecisionKind::Scry { .. } | DecisionKind::Surveil { .. } => self.cards.and_then(|m| cards::scry(m, state, d)).unwrap_or_else(|| Self::scry(state, d)),
            DecisionKind::SearchLibrary => self.search(state, d),
            DecisionKind::YouMay { def } => Self::you_may(state, d, state.pool.get(def)),
            DecisionKind::ChooseX { spell } => Self::choose_x(state, d, spell),
            DecisionKind::ChooseType => Self::choose_type(state, d),
            DecisionKind::Gift { spell } => Self::gift(state, d, spell),
            DecisionKind::OptionalCost { spell } => {
                // Blight shrinks one of our own creatures: not by default.
                let blight = state.def_of(spell).is_some_and(|x| x.oracle_text.to_lowercase().contains("blight"));
                index_of(d, if blight { &Choice::Decline } else { &Choice::Accept }).unwrap_or(0)
            }
            DecisionKind::Bargain { .. } | DecisionKind::Casualty { .. } | DecisionKind::Kicker { .. } | DecisionKind::Buyback { .. } => {
                index_of(d, &Choice::Decline).unwrap_or(0)
            }
            DecisionKind::ChooseAdditionalCost { spell } => {
                // "Discard a card or pay 3 life": life while it is cheap.
                let text = state.def_of(spell).map(|x| x.oracle_text.to_lowercase()).unwrap_or_default();
                if text.contains("discard a card or pay 3 life") && state.player(me).life >= 10 {
                    index_of(d, &Choice::Mode(1)).unwrap_or(0)
                } else {
                    0
                }
            }
            DecisionKind::ChooseCopy => best_by(d, |_, c| match c {
                Choice::CopyOf { def, .. } => eval::creature_stats_value(&state.printed(*def)) + f64::from(state.pool.get(*def).mana_cost.mana_value()),
                Choice::NoCopy => 0.0,
                _ => f64::NEG_INFINITY,
            }),
            // The copy worth more stays; of equals, the one that has been
            // here longest (it can attack).
            DecisionKind::LegendRule => best_by(d, |i, c| match c {
                Choice::KeepLegend { obj, def, .. } => Self::legend_value(state, *obj, *def) - 0.001 * i as f64,
                _ => f64::NEG_INFINITY,
            }),
            DecisionKind::Replicate { .. } | DecisionKind::Multikicker { .. } => u32::try_from(d.options.len() - 1).unwrap_or(0),
            DecisionKind::Divide { .. } => u32::try_from(d.options.len() / 2).unwrap_or(0),
            _ => 0,
        }
    }

    /// What a legendary permanent is worth when the legend rule asks
    /// which copy stays. The question can come before the newest copy
    /// shows in the state: that one is read from its card.
    fn legend_value(state: &GameState, obj: ObjId, def: antikythera_core::card::CardRef) -> f64 {
        if state.objects.get(obj).is_some_and(|o| o.zone == Zone::Battlefield) {
            return eval::permanent_value(state, obj);
        }
        eval::printed_value(state, def)
    }

    // ----- opening hands -----

    /// A spell that does nothing without a creature of ours to put it
    /// on: a pump, a shield, a "deals damage equal to its power".
    fn needs_creature(p: Profile) -> bool {
        !p.is(pf::PERMANENT | pf::LAND) && p.is(pf::PUMP | pf::PROTECT | pf::SAC_OWN) && !p.is(pf::REMOVAL | pf::COUNTER) || p.is(pf::SAC_OWN)
    }

    /// Creatures in hand, and spells there that need one.
    fn hand_roles(state: &GameState, me: PlayerId) -> (usize, usize) {
        let mut creatures = 0;
        let mut needy = 0;
        for id in &state.player(me).hand {
            let Some(o) = state.objects.get(*id) else { continue };
            let p = pf::of(&state.pool, o.def);
            if p.is(pf::CREATURE) {
                creatures += 1;
            } else if Self::needs_creature(p) {
                needy += 1;
            }
        }
        (creatures, needy)
    }

    /// Lands in hand, cheap spells there that those lands can pay for by
    /// colour, and the size of the hand.
    fn hand_shape(state: &GameState, me: PlayerId) -> (usize, usize, usize) {
        let hand = &state.player(me).hand;
        let colors = Self::hand_land_colors(state, me, None);
        let mut lands = 0;
        let mut cheap = 0;
        for id in hand {
            if let Some(def) = state.def_of(*id) {
                if def.is_land() {
                    lands += 1;
                } else if def.mana_cost.mana_value() <= 2 && pays_card(&state.pool, def, colors) {
                    cheap += 1;
                }
            }
        }
        (lands, cheap, hand.len())
    }

    /// Colours the lands in hand make together, `without` left out. A
    /// land that fetches a basic land makes what the basic lands left in
    /// the library make.
    fn hand_land_colors(state: &GameState, me: PlayerId, without: Option<ObjId>) -> u8 {
        let held = || state.player(me).hand.iter().filter(|id| Some(**id) != without).filter_map(|id| state.objects.get(*id));
        let mut lands: Vec<&CardDef> = held().map(|o| state.pool.get(o.def)).filter(|d| d.is_land()).collect();
        if held().any(|o| pf::of(&state.pool, o.def).is(pf::FETCH)) {
            lands.extend(Self::basics_left(state, me));
        }
        pf::colors_together(lands.iter().copied())
    }

    /// The basic lands in the library: what a fetch land can find.
    fn basics_left(state: &GameState, me: PlayerId) -> impl Iterator<Item = &CardDef> {
        state.player(me).library.iter().filter_map(|id| state.def_of(*id)).filter(|d| d.is_land() && d.supertypes.contains(Supertype::Basic))
    }

    /// Colours the land makes by itself, a fetch land through the basic
    /// lands it can find.
    fn land_makes(state: &GameState, me: PlayerId, id: ObjId) -> u8 {
        let Some(o) = state.objects.get(id) else { return 0 };
        if pf::of(&state.pool, o.def).is(pf::FETCH) {
            Self::basics_left(state, me).fold(0, |c, d| c | pf::land_colors(d))
        } else {
            pf::land_colors(state.pool.get(o.def))
        }
    }

    /// Whether the lands in hand can pay for none of its spells by colour:
    /// three Plains and four red cards.
    fn off_color(state: &GameState, me: PlayerId) -> bool {
        let colors = Self::hand_land_colors(state, me, None);
        let mut spells = state.player(me).hand.iter().filter_map(|id| state.def_of(*id)).filter(|d| !d.is_land()).peekable();
        spells.peek().is_some() && spells.all(|d| !pays_card(&state.pool, d, colors))
    }

    /// Seven cards: two to four lands, or five in a land-heavy deck, and
    /// a spell those lands can pay for by colour. Six: two to five, or one
    /// with cheap spells. Five or fewer: keep.
    fn mulligan(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        let want = if Self::keeps(state, d.player, self.mulligans, self.old_hands) { Choice::Keep } else { Choice::Mulligan };
        index_of(d, &want).unwrap_or(0)
    }

    /// Whether `me` keeps the hand it holds, having taken `mulligans`.
    fn keeps(state: &GameState, me: PlayerId, mulligans: u32, old_hands: bool) -> bool {
        let (lands, cheap, size) = Self::hand_shape(state, me);
        let p = state.player(me);
        let deck = p.library.len() + p.hand.len();
        let deck_lands = p.library.iter().chain(p.hand.iter()).filter(|id| state.def_of(**id).is_some_and(CardDef::is_land)).count();
        let heavy = deck_lands * 100 >= deck * 41;
        // A hand of tricks with no creature to put them on does nothing.
        let (creatures, needy) = Self::hand_roles(state, me);
        let spells = size - lands;
        let idle = creatures == 0 && needy * 2 >= spells && needy >= 2;
        // The London mulligan always shows seven cards; the hand kept is
        // that less one for each mulligan taken.
        let keep = match size.saturating_sub(mulligans as usize) {
            7.. => !idle && !Self::off_color(state, me) && ((2..=4).contains(&lands) && (lands > 2 || cheap >= 1 || !heavy) || (lands == 5 && heavy)),
            6 => (2..=5).contains(&lands) && !(idle && needy >= 3) || (lands == 1 && cheap >= 3),
            // Five cards with no land lose to themselves: four more is
            // the better chance.
            5 => old_hands || lands >= 1,
            _ => true,
        };
        keep || mulligans >= if old_hands { 2 } else { 3 }
    }

    /// Bottom a land while the hand holds more than three (four in a
    /// hand of costly spells), otherwise the most expensive spell. Of the
    /// lands, the one whose colours the hand's spells miss least goes; of
    /// the spells, one the lands can't pay for goes sooner.
    fn bottom(state: &GameState, d: &Decision, old_hands: bool) -> ChoiceId {
        best_by(d, |_, c| {
            let Choice::Bottom(id) = c else { return f64::NEG_INFINITY };
            Self::bottom_score(state, d.player, *id, old_hands)
        })
    }

    /// How much the card should go to the bottom of a mulligan hand.
    fn bottom_score(state: &GameState, me: PlayerId, id: ObjId, old_hands: bool) -> f64 {
        let (lands, _, size) = Self::hand_shape(state, me);
        let (creatures, needy) = Self::hand_roles(state, me);
        let Some(o) = state.objects.get(id) else { return f64::NEG_INFINITY };
        let def = state.pool.get(o.def);
        let colors = Self::hand_land_colors(state, me, None);
        if def.is_land() {
            let base = if lands > 3 && lands * 2 > size { 10.0 + lands as f64 } else if lands > 4 { 9.0 } else { -10.0 };
            // Colours the hand's spells need that only this land makes.
            let lost = Self::hand_colors(state, me) & colors & !Self::hand_land_colors(state, me, Some(id));
            base - 3.0 * f64::from(lost.count_ones()) - 0.25 * f64::from(Self::land_makes(state, me, id).count_ones().min(3))
        } else {
            let p = pf::of(&state.pool, o.def);
            // What the card will be played for: a warp or evoke cost, or
            // its cheaper face, where it has one.
            let mut s = f64::from(if old_hands { def.mana_cost.mana_value() } else { pf::least_cost(state, me, o.def) });
            // Tricks go before the creatures they need; the last
            // creature in a hand of tricks stays.
            if Self::needs_creature(p) && needy > creatures {
                s += 4.0;
            }
            if p.is(pf::CREATURE) && creatures == 1 && needy > 0 {
                s -= 6.0;
            }
            let pays = pays_card(&state.pool, def, colors) || (!old_hands && def.faces.iter().map(|f| state.pool.get(*f)).any(|f| !f.is_land() && f.mana_cost.mana_value() > 0 && pays_card(&state.pool, f, colors)));
            if !pays {
                s += 2.0;
            }
            s
        }
    }

    // ----- priority -----

    fn priority(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        let me = d.player;
        let when = timing(state, me);
        let mut best = (index_of(d, &Choice::Pass).unwrap_or(0), 0.0);
        for (i, c) in d.options.iter().enumerate() {
            let s = self.option_score(state, me, when, c);
            if s > best.1 {
                best = (u32::try_from(i).unwrap_or(0), s);
            }
        }
        if matches!(d.options.get(best.0 as usize), Some(Choice::PlayLand(_))) {
            // A landfall permanent that can be cast before the land sees
            // the land enter.
            let mut first: Option<(u32, f64)> = None;
            for (i, c) in d.options.iter().enumerate() {
                let Choice::Cast(id) = c else { continue };
                let Some(o) = state.objects.get(*id) else { continue };
                let p = pf::of(&state.pool, o.def);
                if p.is(pf::LANDFALL) && p.is(pf::PERMANENT) {
                    let s = self.option_score(state, me, when, c);
                    if s > 0.0 && first.is_none_or(|(_, b)| s > b) {
                        first = Some((u32::try_from(i).unwrap_or(0), s));
                    }
                }
            }
            if let Some((i, _)) = first {
                return i;
            }
        }
        best.0
    }

    /// Whether `me` plays a control deck, and so by the control role's
    /// rules as well. A control deck wins late, with its mana open on the
    /// opponent's turn, so it is in no hurry on its own:
    ///
    /// - a sweeper cast on its own turn waits for half as much again as
    ///   another deck's would, unless the board would kill within three
    ///   attacks (`pressed`);
    /// - an instant that draws waits for the opponent's end step, once
    ///   this turn's land is played (the policy plays a land in hand
    ///   before anything else);
    /// - mana left at the opponent's end step goes into a land's ability
    ///   that finds a card for mana alone, or that makes the land a
    ///   creature for good, unless a sweeper in hand would kill it.
    ///
    /// The roles are read once a game (`read_roles`).
    fn control(&mut self, state: &GameState, me: PlayerId) -> bool {
        if self.no_role {
            return false;
        }
        self.read_roles(state);
        self.roles[me.index()] == Some(Role::Control)
    }

    /// Reads both seats' roles, once: a policy made from this one for a
    /// lookahead (`Skilled::fresh`) then has them and reads nothing.
    pub fn read_roles(&mut self, state: &GameState) {
        if self.no_role || self.roles[0].is_some() {
            return;
        }
        for p in [PlayerId(0), PlayerId(1)] {
            self.roles[p.index()] = Some(role::of(state, p));
        }
    }

    /// How much the policy wants each option of a priority decision; the
    /// pass is 0, and anything at or below it is not done.
    pub fn option_score(&mut self, state: &GameState, me: PlayerId, when: Timing, c: &Choice) -> f64 {
        let holding = self.hold_turn == state.turn_number && state.active_player == me;
        let control = self.control(state, me);
        let face = |card: ObjId, face: u8| -> Option<&CardDef> {
            let def = state.objects.get(card).map(|o| state.pool.get(o.def))?;
            def.faces.get(usize::from(face)).map(|f| state.pool.get(*f))
        };
        match c {
            Choice::Pass => 0.0,
            Choice::PlayLand(id) => 1000.0 + Self::land_score(state, me, *id),
            Choice::Cast(id) => match state.objects.get(*id) {
                Some(o) => Self::cast_score(state, me, when, holding, control, o.def),
                None => -10.0,
            },
            Choice::CastFace { card, face: f } => match (face(*card, *f), state.objects.get(*card)) {
                (Some(def), Some(o)) => {
                    if def.is_land() {
                        return 900.0;
                    }
                    Self::cast_score(state, me, when, holding, control, state.pool.get(o.def).faces[usize::from(*f)])
                }
                _ => -10.0,
            },
            Choice::CastFree(_) => 50.0,
            // `CastGraveyardWay`: flashback and the like, offered beside
            // `Cast` when a "you may play that card" permission covers the
            // card too.
            Choice::CastWarp(id)
            | Choice::CastImpending(id)
            | Choice::CastEvoke(id)
            | Choice::CastWebSlinging(id)
            | Choice::CastDisturb(id)
            | Choice::CastAlt(id)
            | Choice::CastDash(id)
            | Choice::CastGraveyardWay(id) => {
                match state.objects.get(*id) {
                    Some(o) => {
                        let s = Self::cast_score(state, me, when, holding, control, o.def);
                        // Under the full cast when both are on offer.
                        if s > 0.0 { (s - 2.5).max(1.0) } else { s }
                    }
                    None => -10.0,
                }
            }
            Choice::CastHarmonize { card, .. } => match state.objects.get(*card) {
                Some(o) => {
                    let s = Self::cast_score(state, me, when, holding, control, o.def);
                    if s > 0.0 { (s - 2.0).max(1.0) } else { s }
                }
                None => -10.0,
            },
            Choice::Plot(_) | Choice::Foretell(_) | Choice::Suspend(_) | Choice::Unlock { .. } => {
                if when == Timing::Main && !holding { 1.5 } else { -1.0 }
            }
            Choice::Activate { source, ability, .. } => {
                if !self.guard.allows(state, c) {
                    return -100.0;
                }
                Self::ability_score(state, me, when, holding, control, *source, *ability)
            }
            _ => -10.0,
        }
    }

    /// Whether a land played now enters untapped.
    fn enters_untapped(state: &GameState, me: PlayerId, card: CardRef) -> (bool, bool) {
        let (lands, _) = lands_of(state, me);
        let land = pf::land(&state.pool, card);
        // A land sacrificed for a basic brings it in tapped, unless its
        // text untaps it late in the game.
        if land.sac_for_basic {
            return (land.sac_untaps_late && lands >= 3, false);
        }
        let mine = || state.permanents_of(me).map(|id| state.objects[id].def).filter(|r| state.pool.get(*r).is_land());
        match land.entry {
            Entry::Untapped => (true, false),
            Entry::Tapped => (false, false),
            Entry::PayLife => (true, true),
            Entry::FewLands => (lands <= 2, false),
            Entry::ManyLands => (lands >= 2, false),
            Entry::WithBasic => (mine().any(|r| state.pool.get(r).supertypes.contains(Supertype::Basic)), false),
            Entry::WithType(types) => (mine().any(|r| pf::land(&state.pool, r).colors & types != 0 && !state.pool.get(r).subtypes.is_empty()), false),
            Entry::EarlyTurns => (state.player(me).turns_begun <= 3, false),
        }
    }

    /// Whether one more untapped mana changes what the hand can cast
    /// this turn.
    fn wants_mana_now(state: &GameState, me: PlayerId) -> bool {
        let (_, untapped) = lands_of(state, me);
        let hand = &state.player(me).hand;
        best_use(state, me, hand, untapped + 1) > best_use(state, me, hand, untapped)
    }

    /// Colours the lands in play make, with `extra` beside them if given.
    fn land_colors_in_play(state: &GameState, me: PlayerId, extra: Option<CardRef>) -> u8 {
        let mine: Vec<pf::Land> = state
            .permanents_of(me)
            .map(|id| state.objects[id].def)
            .filter(|r| state.pool.get(*r).is_land())
            .chain(extra)
            .map(|r| pf::land(&state.pool, r))
            .collect();
        pf::colors_of_lands(mine.iter().copied())
    }

    /// Colours the hand's spells need.
    fn hand_colors(state: &GameState, me: PlayerId) -> u8 {
        let mut need = 0u8;
        for id in &state.player(me).hand {
            if let Some(o) = state.objects.get(*id)
                && !state.pool.get(o.def).is_land() {
                    need |= cost_colors(state, o.def);
                }
        }
        need
    }

    /// Colours the hand's spells need that the lands in play don't make.
    fn missing_colors(state: &GameState, me: PlayerId) -> u8 {
        Self::hand_colors(state, me) & !Self::land_colors_in_play(state, me, None)
    }

    fn land_score(state: &GameState, me: PlayerId, id: ObjId) -> f64 {
        let Some(card) = state.objects.get(id).map(|o| o.def) else { return 0.0 };
        let (untapped, pays) = Self::enters_untapped(state, me, card);
        let now = Self::wants_mana_now(state, me);
        let mut s = 0.0;
        if now {
            if untapped {
                s += if pays { 8.0 } else { 10.0 };
            }
        } else if !untapped || pays {
            // Nothing to spend it on: the turn to play a tapped land.
            s += 6.0;
        }
        // Colours the hand needs that this land brings: its own, and any
        // it unlocks on a land already in play (an Island beside a Verge).
        let before = Self::land_colors_in_play(state, me, None);
        let after = Self::land_colors_in_play(state, me, Some(card));
        let new = after & !before & Self::hand_colors(state, me);
        s += 4.0 * f64::from(new.count_ones());
        s += 0.5 * f64::from((after & !before).count_ones().min(2));
        s += 0.25 * f64::from(pf::land(&state.pool, card).colors.count_ones().min(2));
        // A fetch land is two lands entering: twice the landfall.
        if state.objects.get(id).is_some_and(|o| pf::of(&state.pool, o.def).is(pf::FETCH)) {
            let payoffs = state.permanents_of(me).filter(|x| pf::of(&state.pool, state.objects[*x].def).is(pf::LANDFALL)).count().min(3);
            s += 4.0 * payoffs as f64;
        }
        s
    }

    /// How much casting `card` is wanted now; at or below 0 it waits. A
    /// modal spell is worth its best mode, each read as a spell of its own.
    fn cast_score(state: &GameState, me: PlayerId, when: Timing, holding: bool, control: bool, card: CardRef) -> f64 {
        match Self::mode_scores(state, me, when, holding, control, card) {
            Some(scores) => scores.into_iter().fold(-1.0, f64::max),
            None if pf::of(&state.pool, card).lends_flashback() => Self::recast_score(state, me, when, holding, control, card),
            None => Self::spell_score(state, me, when, holding, control, state.pool.get(card), pf::of(&state.pool, card), None),
        }
    }

    /// How much each mode of a modal instant or sorcery is wanted now.
    /// `None` for other cards, and for sweepers and tiers, which have
    /// rules of their own.
    fn mode_scores(state: &GameState, me: PlayerId, when: Timing, holding: bool, control: bool, card: CardRef) -> Option<Vec<f64>> {
        let def = state.pool.get(card);
        let p = pf::of(&state.pool, card);
        let modes = def.modes().filter(|m| m.len() >= 2 && !p.is(pf::PERMANENT | pf::SWEEPER) && def.tiered.is_empty())?;
        let read: Vec<(&Mode, Profile)> = modes
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let q = pf::of_mode(card, i, &m.text);
                (m, Profile { mv: p.mv, flags: q.flags | (p.flags & pf::FAST), ..q })
            })
            .collect();
        // "Destroy target artifact, or gain 3 life" is held for the
        // artifact, not cast for the life. An instant that can answer
        // something waits with its other modes until their end step.
        let main_role = read.iter().any(|(_, q)| q.is(pf::ROLES));
        let answers = pf::COUNTER | pf::REMOVAL | pf::PROTECT | pf::PUMP;
        let waits = p.is(pf::FAST) && when != Timing::TheirEnd && read.iter().any(|(_, q)| q.is(answers));
        let wanted = |m: &Mode, q: Profile| {
            if waits { q.is(answers) } else { !main_role || q.is(pf::ROLES) || m.text.to_lowercase().contains("create ") }
        };
        Some(read.iter().map(|(m, q)| if wanted(m, *q) { Self::spell_score(state, me, when, holding, control, def, *q, Some(m)) } else { -1.0 }).collect())
    }

    /// What lending flashback to one of our instants or sorceries is worth
    /// now: as much as casting the best one there is mana left for.
    fn recast_score(state: &GameState, me: PlayerId, when: Timing, holding: bool, control: bool, lender: CardRef) -> f64 {
        state
            .player(me)
            .graveyard
            .iter()
            .filter_map(|id| state.objects.get(*id).map(|o| o.def))
            .filter(|r| {
                let q = pf::of(&state.pool, *r);
                !q.is(pf::PERMANENT | pf::LAND) && !q.lends_flashback() && pays_both(state, me, lender, *r)
            })
            .map(|r| Self::cast_score(state, me, when, holding, control, r) - 1.0)
            .fold(-1.0, f64::max)
    }

    /// `cast_score` for a card, or for one mode of a modal spell with the
    /// profile of that mode.
    #[allow(clippy::too_many_lines, clippy::too_many_arguments)] // one branch per role and timing
    fn spell_score(state: &GameState, me: PlayerId, when: Timing, holding: bool, control: bool, def: &CardDef, p: Profile, mode: Option<&Mode>) -> f64 {
        let mv = f64::from(p.mv.min(8));
        let opp = state.opponent(me);
        let spell = !p.is(pf::PERMANENT);
        let text = || mode.map_or(&def.oracle_text, |m| &m.text).to_lowercase();
        // A permanent's own targets are what an Aura goes on, not what its
        // trigger removes.
        let specs = || match mode {
            _ if !spell => trigger_specs(def),
            Some(m) => m.targets.clone(),
            None => spell_specs(def),
        };
        // Counterspells: only at the opponent's spell, and only one worth it.
        if p.is(pf::COUNTER) && spell {
            if when != Timing::Respond {
                return -1.0;
            }
            let Some(top_id) = facing(state, me) else { return -1.0 };
            let Some(top) = state.objects.get(top_id) else { return -1.0 };
            let legal = || specs().iter().any(|s| state.is_legal_target(me, *s, Target::Object(top_id)));
            if top.ability.is_some() {
                // Few counterspells reach an ability; one that does goes
                // at what is aimed at our side.
                return if aimed_at_ours(state, me, |_| true) && legal() { 16.0 } else { -1.0 };
            }
            if mode.is_some() && !legal() {
                return -1.0;
            }
            let top_def = state.pool.get(top.def);
            let top_mv = state.mana_value(top);
            let worth = top_mv >= 2 || top_def.is_creature() || top_def.loyalty > 0;
            if !worth {
                return -1.0;
            }
            // "Unless its controller pays {N}": no use against open mana.
            let text = text();
            if let Some(at) = text.find("pays {") {
                let n: u32 = text[at + 6..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
                if n > 0 && lands_of(state, opp).1 >= n {
                    return -1.0;
                }
            }
            return 20.0 + f64::from(top_mv.min(8));
        }
        let targeted_removal = p.is(pf::REMOVAL) && !p.is(pf::CREATURE);
        let harm = || best_harm(state, me, &specs(), p);
        match when {
            Timing::Main => {
                if holding {
                    return -1.0;
                }
                if p.is(pf::CREATURE) {
                    return 10.0 + mv + if p.is(pf::HASTE) && state.step == Step::PrecombatMain { 1.5 } else { 0.0 };
                }
                if p.is(pf::PLANESWALKER) {
                    return 12.0 + mv;
                }
                if p.is(pf::SWEEPER) {
                    let mana = lands_of(state, me).1;
                    let g = best_sweep(state, me, def, mana);
                    if control && !pressed(state, me) && best_patient_sweep(state, me, def, mana, 1.5) < 0.0 {
                        // No hurry: they may add to the board first.
                        return -1.0;
                    }
                    return if g >= 0.0 { 15.0 + g.min(5.0) } else { -1.0 };
                }
                if p.is(pf::SAC_OWN) {
                    // Throwing a creature at something: only to end the game.
                    let reach = state.creatures_of(me).filter_map(|id| state.characteristics(id)).map(|c| c.power()).max().unwrap_or(0);
                    return if reach >= state.player(opp).life { 1000.0 } else { -1.0 };
                }
                if p.is(pf::BLINK) && spell {
                    // After combat, for a creature that could attack: it
                    // comes back too late to.
                    let now = |id: &ObjId| state.step != Step::PrecombatMain || !can_attack(state, *id, false);
                    let gain = state.creatures_of(me).filter(now).map(|id| blink_value(state, id)).fold(0.0, f64::max);
                    return if gain >= 2.0 { 7.0 + gain } else { -1.0 };
                }
                if targeted_removal {
                    let h = harm();
                    if h >= 900.0 {
                        return 1000.0;
                    }
                    if h >= 2.0 {
                        return 8.0 + mv + (h / 2.0).min(4.0);
                    }
                    if p.is(pf::BURN) && state.player(opp).life <= 6 {
                        return 3.0;
                    }
                    return -1.0;
                }
                let payoff = state.step == Step::PrecombatMain
                    && state.permanents_of(me).any(|id| pf::of(&state.pool, state.objects[id].def).is(pf::SPELL_PAYOFF));
                if p.is(pf::PUMP | pf::PROTECT) {
                    // An instant waits for combat: after blocks it wins a
                    // fight or adds damage, before them it only warns the
                    // blocker. A sorcery has no later, and wants a
                    // creature that can attack this turn.
                    if p.is(pf::FAST) || state.step != Step::PrecombatMain {
                        return -1.0;
                    }
                    let attacker = state.creatures_of(me).any(|id| can_attack(state, id, p.is(pf::HASTE)));
                    return if attacker { 9.0 + mv } else { -1.0 };
                }
                if p.is(pf::GRAVEYARD) && !p.is(pf::DRAW) && spell {
                    return -1.0;
                }
                if p.is(pf::PERMANENT) {
                    // An enchantment whose removal is a trigger wants a target.
                    if p.is(pf::REMOVAL) && state.permanents_of(opp).all(|id| state.pool.get(state.objects[id].def).is_land()) {
                        return -1.0;
                    }
                    return 9.0 + mv;
                }
                if p.is(pf::DISCARD) {
                    return if state.player(opp).hand.is_empty() { -1.0 } else { 7.0 + mv };
                }
                if p.is(pf::DRAW) {
                    // "Discard your hand, then draw two cards": only a
                    // hand smaller than what it draws. The card itself is
                    // still in it.
                    if pf::refill_of(&text()).is_some_and(|n| state.player(me).hand.len() > n) {
                        return -1.0;
                    }
                    if control && p.is(pf::FAST) && !payoff && state.player(me).lands_played_this_turn > 0 {
                        // At their end step it draws the same cards. Too
                        // late only for a land to play this turn, and
                        // that one is down.
                        return -1.0;
                    }
                    return 7.0 + 0.5 * mv + if payoff { 4.0 } else { 0.0 };
                }
                if p.is(pf::FAST) { if payoff { 5.0 } else { 3.0 } } else { 7.0 + 0.5 * mv }
            }
            Timing::TheirEnd => {
                if !p.is(pf::FAST) {
                    return -1.0;
                }
                if p.is(pf::CREATURE) {
                    return 10.0 + mv;
                }
                if targeted_removal {
                    let h = harm();
                    return if h >= 2.0 { 9.0 + (h / 2.0).min(4.0) } else { -1.0 };
                }
                if p.is(pf::SWEEPER) {
                    // What they cast after combat is in it too.
                    let g = best_sweep(state, me, def, lands_of(state, me).1);
                    return if g >= 0.0 { 9.0 + g.min(4.0) } else { -1.0 };
                }
                if p.is(pf::PUMP | pf::PROTECT | pf::BLINK) || (p.is(pf::GRAVEYARD) && !p.is(pf::DRAW)) {
                    return -1.0;
                }
                if p.is(pf::DRAW) { 8.0 } else { 2.0 }
            }
            Timing::TheirCombat => {
                // A tap before attackers are declared takes its targets
                // out of the attack.
                if !p.is(pf::FAST) {
                    return -1.0;
                }
                let saved = tap_saves(state, me, &def.oracle_text.to_lowercase());
                if saved >= 3 || (saved > 0 && saved * 4 >= state.player(me).life) { 11.0 + f64::from(saved.min(8)) } else { -1.0 }
            }
            Timing::TheirAttack => {
                if p.is(pf::FAST) && p.is(pf::SWEEPER) && !p.is(pf::CREATURE) {
                    let g = best_sweep(state, me, def, lands_of(state, me).1);
                    return if g >= 0.0 { 12.0 + g.min(4.0) } else { -1.0 };
                }
                if !p.is(pf::FAST) || !targeted_removal {
                    return -1.0;
                }
                // Removal on an attacker, before blocks.
                let attacking: Vec<ObjId> = state.combat.as_ref().map(|c| c.attackers.iter().map(|a| a.id).collect()).unwrap_or_default();
                let specs = specs();
                let best = attacking
                    .iter()
                    .filter(|id| specs.iter().any(|s| state.is_legal_target(me, *s, Target::Object(**id))))
                    .map(|id| harm_value(state, me, p, Target::Object(*id)))
                    .fold(f64::NEG_INFINITY, f64::max);
                if best >= 2.0 { 12.0 + (best / 2.0).min(4.0) } else { -1.0 }
            }
            Timing::Respond => {
                if !p.is(pf::FAST) {
                    return -1.0;
                }
                // Shield what their spell is aimed at.
                if p.is(pf::PROTECT) {
                    return if aimed_at_ours(state, me, |_| true) { 15.0 } else { -1.0 };
                }
                if p.is(pf::BLINK) {
                    return if aimed_at_ours(state, me, |id| blink_saves(state, id)) { 15.0 } else { -1.0 };
                }
                -1.0
            }
            Timing::MyCombat | Timing::TheirBlocked => {
                if !p.is(pf::FAST) {
                    return -1.0;
                }
                if p.is(pf::PUMP) && p.pump != (0, 0) {
                    return match combat_pump(state, me, p.pump) {
                        Some((_, s)) if s >= 900.0 => 1000.0,
                        Some((_, s)) => 6.0 + s,
                        None => -1.0,
                    };
                }
                // Burn that ends the game.
                if when == Timing::MyCombat && p.is(pf::BURN) && !p.is(pf::SAC_OWN) && p.damage > 0 && p.damage < 99 && i32::from(p.damage) >= state.player(opp).life {
                    return 1000.0;
                }
                -1.0
            }
            Timing::Other => -1.0,
        }
    }

    fn ability_score(state: &GameState, me: PlayerId, when: Timing, holding: bool, control: bool, source: ObjId, ability: antikythera_core::card::AbilityId) -> f64 {
        let AbilityDef::Activated(a) = state.pool.ability(ability) else { return -1.0 };
        if a.is_mana_ability() {
            return -5.0;
        }
        let Some(o) = state.objects.get(source) else { return -1.0 };
        let src = state.pool.get(o.def);
        let text = a.text.to_lowercase();
        let p = pf::of_ability(ability, &a.text);
        let main = when == Timing::Main && !holding;
        let spare = when == Timing::TheirEnd;
        if a.is_loyalty() {
            if when != Timing::Main {
                return -1.0;
            }
            if p.is(pf::REMOVAL) {
                return if best_harm(state, me, &a.targets, p) >= 2.0 { 14.0 } else { 1.0 };
            }
            return if p.is(pf::DRAW) { 12.0 } else if text.contains("create") { 11.0 } else { 10.0 };
        }
        // A land that fetches a basic: at once, on our own turn.
        if src.is_land() && text.contains("search your library for a basic land") {
            return if when == Timing::Main { 30.0 } else { -1.0 };
        }
        if src.is_land() {
            if !control || !spare {
                return -1.0;
            }
            // A control deck's mana left at their end step: a card to
            // play next turn, where mana is all it costs.
            if pf::finds_line(&text) {
                return if a.cost.sacrifice.is_none() && a.cost.discard == 0 && a.cost.life == 0 { 5.0 } else { -1.0 };
            }
            // Or the land as a creature from now on. What the land itself
            // becomes, not what the creature it becomes can do (in
            // quotes); and not into a sweeper in hand that would kill it.
            let own: String = text.split('"').step_by(2).collect();
            let stays = own.contains("becomes a") && own.contains("creature") && !own.contains("until end of turn");
            if !stays || state.characteristics(source).is_none_or(|c| c.is_creature()) {
                return -1.0;
            }
            let toughness = own.split_once("becomes a").and_then(|(_, rest)| rest.split_once('/')).and_then(|(_, t)| t.split(|c: char| !c.is_ascii_digit()).next()?.parse::<i32>().ok());
            let swept = state.player(me).hand.iter().filter_map(|id| state.objects.get(*id)).any(|o| pf::of(&state.pool, o.def).is(pf::SWEEPER) && sweeps(state.pool.get(o.def), toughness));
            return if swept { -1.0 } else { 4.0 };
        }
        // A card that returns itself from the graveyard to the
        // battlefield: as good as casting it, after the cards in hand.
        if o.zone == Zone::Graveyard && text.contains("return this card") && text.contains("to the battlefield") {
            return if main { 9.0 + f64::from(src.mana_cost.mana_value().min(8)) } else { -1.0 };
        }
        let token = o.kind == ObjKind::Token;
        let sac_self = matches!(a.cost.sacrifice, Some(antikythera_core::card::SacCost::This));
        if token && sac_self {
            if text.contains("draw a card") || text.contains("search your library for a basic land") {
                return if spare { 6.0 } else if main && state.step == Step::PostcombatMain { 2.5 } else { -1.0 };
            }
            if text.contains("+1/+1 counter") || text.contains("explores") {
                return if main && state.creatures_of(me).next().is_some() { 3.0 } else { -1.0 };
            }
            return -1.0;
        }
        if text.starts_with("equip") {
            return if main && o.attached_to.is_none() && state.creatures_of(me).next().is_some() { 4.0 } else { -1.0 };
        }
        if text.contains("+1/+1 counter on this creature") {
            return if main || spare { 4.0 } else { -1.0 };
        }
        if p.is(pf::GRAVEYARD) && a.cost.tap && text.contains("create") {
            return if main || spare { 5.0 } else { -1.0 };
        }
        if p.is(pf::DRAW) && a.cost.sacrifice.is_none() && a.cost.discard == 0 {
            return if spare && state.player(me).life > 8 { 5.0 } else { -1.0 };
        }
        -1.0
    }

    // ----- targets and modes -----

    fn target(state: &GameState, d: &Decision, spell: ObjId, index: usize) -> ChoiceId {
        let scores = Self::target_scores(state, d, spell, index);
        best_by(d, |i, _| scores[i])
    }

    /// How much the policy wants each option of a target decision.
    pub fn target_scores(state: &GameState, d: &Decision, spell: ObjId, index: usize) -> Vec<f64> {
        let me = d.player;
        let opp = state.opponent(me);
        let p = stack_profile(state, spell);
        let text = state.objects.get(spell).map(|o| state.pool.get(o.def).oracle_text.to_lowercase()).unwrap_or_default();
        let draws_first = index == 0 && text.contains("target player draws");
        // When every permanent on offer is ours, the effect is meant for us.
        let mut ours = 0;
        let mut theirs = 0;
        for c in &d.options {
            if let Choice::Target(Target::Object(id)) = c
                && let Some(o) = state.objects.get(*id)
                    && o.zone == Zone::Battlefield {
                        if o.controller == me { ours += 1 } else { theirs += 1 }
                    }
        }
        // Not when the effect reads like harm and doesn't name our side:
        // then the opponent just has nothing to aim at (Burst Lightning on
        // an empty board, The Wondrous Wasp's tap), and it goes to a
        // player, to nothing if it may, or to what we will miss least.
        let harmful = p.is(pf::REMOVAL | pf::BURN) || ["tap target", "tap up to", "stun counter", "loses all abilities"].iter().any(|w| text.contains(w));
        let names_ours = text.contains("you control") || text.contains("you own");
        let own = (ours > 0 && theirs == 0 && (names_ours || !harmful)) || (p.is(pf::OWN_TARGET) && !p.is(pf::REMOVAL));
        // A pump in combat goes where it turns a fight or adds damage;
        // before combat, on a creature that can attack.
        let pumped = if p.is(pf::PUMP) && p.pump != (0, 0) { combat_pump(state, me, p.pump).map(|(id, _)| id) } else { None };
        let precombat = state.active_player == me && state.step == Step::PrecombatMain;
        // "Deals damage equal to its power to any other target. Then
        // sacrifice it": the creature thrown, and what its power does.
        let thrown = if p.is(pf::SAC_OWN) && index >= 1 {
            state.objects.get(spell).and_then(|o| o.targets.first().copied()).and_then(|t| if let Target::Object(id) = t { state.characteristics(id) } else { None }).map(|c| c.power())
        } else {
            None
        };
        // In a fight, ours: the creature named first, or the one the Aura
        // whose trigger this is sits on (its own bonus counts already).
        let on_stack = state.objects.get(spell).filter(|_| p.is(pf::FIGHT));
        let host = on_stack.and_then(|o| o.ability).and_then(|a| state.objects.get(a.source)).and_then(|s| s.attached_to);
        let named = on_stack.and_then(|o| o.targets.first()).and_then(|t| if let Target::Object(id) = t { Some(*id) } else { None });
        let fighter = host.or(named).filter(|id| state.objects.get(*id).is_some_and(|o| o.controller == me));
        let fight_pump = if host.is_some() { (0, 0) } else { p.pump };
        let aimed_at: Vec<ObjId> = state
            .stack
            .iter()
            .filter_map(|id| state.objects.get(*id))
            .filter(|o| o.controller == opp)
            .flat_map(|o| o.targets.iter().filter_map(|t| if let Target::Object(id) = t { Some(*id) } else { None }))
            .collect();
        // A tap at the opponent's beginning of combat goes to the hardest
        // hitter that can attack. Only the targets of the tap itself: a
        // card's other targets (damage first, then a tap) and its other
        // abilities keep their own rules.
        let tap_now = state.active_player == opp
            && state.step == Step::BeginningOfCombat
            && tap_of(state, spell, &text).is_some_and(|(n, before)| (before..before + n).contains(&index));
        let score = |c: &Choice| match c {
            Choice::Done => 0.0,
            Choice::Target(Target::Player(who)) => {
                if draws_first || (p.is(pf::PUMP) && !p.is(pf::REMOVAL)) || (p.is(pf::DRAW) && !p.is(pf::BURN | pf::REMOVAL | pf::DISCARD)) {
                    if *who == me { 10.0 } else { -50.0 }
                } else if *who == opp {
                    match thrown {
                        Some(power) if power >= state.player(opp).life => 1000.0,
                        Some(_) => 0.5,
                        None => harm_value(state, me, p, Target::Player(opp)).max(0.3),
                    }
                } else {
                    -50.0
                }
            }
            Choice::Target(Target::Object(id)) => {
                let Some(o) = state.objects.get(*id) else { return -50.0 };
                match o.zone {
                    Zone::Stack => {
                        if o.controller == me { -50.0 } else { 10.0 + f64::from(state.mana_value(o)) }
                    }
                    Zone::Battlefield => {
                        if o.controller == me {
                            let v = eval::permanent_value(state, *id);
                            if !own {
                                return -50.0 - v;
                            }
                            if p.is(pf::FIGHT) {
                                // The one that fights best.
                                return 1.0 + state.creatures_of(opp).map(|foe| fight_value(state, *id, foe, p.pump)).fold(-0.9, f64::max);
                            }
                            if p.is(pf::BLINK) {
                                return blink_value(state, *id) + if aimed_at.contains(id) && blink_saves(state, *id) { 20.0 } else { 0.0 };
                            }
                            if p.is(pf::SELF_BOUNCE) {
                                // The cheapest thing to replay.
                                return 3.0 - 0.2 * v;
                            }
                            if p.is(pf::SAC_OWN) {
                                // The hardest hitter; among equals, the least missed.
                                return 10.0 + 3.0 * f64::from(state.characteristics(*id).map_or(0, |c| c.power())) - 0.1 * v;
                            }
                            let combat = state.combat.as_ref().is_some_and(|cb| cb.is_in_combat(*id));
                            let shielded = p.is(pf::PROTECT) && aimed_at.contains(id);
                            let mut s = 1.0 + v + if combat { 5.0 } else { 0.0 } + if shielded { 20.0 } else { 0.0 };
                            if pumped == Some(*id) {
                                s += 30.0;
                            }
                            if p.is(pf::PUMP) && precombat && state.combat.is_none() {
                                let c = state.characteristics(*id);
                                if can_attack(state, *id, p.is(pf::HASTE)) {
                                    s += 8.0;
                                    if c.is_some_and(|c| c.has(Keyword::Flying) || c.has(Keyword::Trample) || c.has(Keyword::Unblockable) || c.has(Keyword::Menace)) {
                                        s += 2.0;
                                    }
                                }
                            }
                            s
                        } else if own {
                            -50.0
                        } else if tap_now {
                            match state.characteristics(*id) {
                                Some(c) if c.is_creature() && about_to_attack(state, *id) => 1.0 + f64::from(hit(&c)),
                                _ => 0.1,
                            }
                        } else if let Some(power) = thrown {
                            let c = state.characteristics(*id);
                            let dies = c.is_some_and(|c| c.is_creature() && !c.has(Keyword::Indestructible) && power >= c.toughness() - i32::try_from(o.damage).unwrap_or(0));
                            if dies { eval::permanent_value(state, *id) } else { 0.2 }
                        } else if let Some(mine) = fighter {
                            fight_value(state, mine, *id, fight_pump)
                        } else {
                            harm_value(state, me, p, Target::Object(*id))
                        }
                    }
                    // To cast it again: one there is a use and mana for.
                    Zone::Graveyard if p.lends_flashback() && o.owner == me => {
                        let use_now = Self::cast_score(state, me, timing_of_cast(state, me, spell), false, false, o.def);
                        // Its own mana is still to be paid.
                        let paid = state.objects.get(spell).is_some_and(|s| pays_both(state, me, s.def, o.def));
                        0.1 * f64::from(state.mana_value(o)) + if paid { use_now.max(0.0) + 1.0 } else { 0.0 }
                    }
                    // A card in a graveyard: ours to get back, theirs to
                    // take away; the costlier the better either way.
                    _ => 1.0 + 0.2 * f64::from(state.mana_value(o)) + if o.owner == me { 0.5 } else { 0.0 },
                }
            }
            _ => f64::NEG_INFINITY,
        };
        d.options.iter().map(score).collect()
    }

    fn mode(state: &GameState, d: &Decision, spell: ObjId) -> ChoiceId {
        let me = d.player;
        let Some(o) = state.objects.get(spell) else { return 0 };
        let Some(modes) = state.modes_of(spell) else { return 0 };
        // The mode the spell was cast for.
        if o.ability.is_none()
            && let Some(scores) = Self::mode_scores(state, me, timing_of_cast(state, me, spell), false, false, o.def)
            && scores.iter().any(|s| *s > 0.0)
        {
            return best_by(d, |_, c| match c {
                Choice::Mode(i) => scores.get(*i).copied().unwrap_or(-1.0),
                Choice::Done => 0.0,
                _ => f64::NEG_INFINITY,
            });
        }
        let opp_spell = state.stack.iter().rev().filter_map(|id| state.objects.get(*id)).any(|x| x.controller != me && x.ability.is_none());
        best_by(d, |_, c| match c {
            Choice::Mode(i) => {
                let Some(m) = modes.get(*i) else { return 0.0 };
                let p = pf::of_mode(o.def, *i, &m.text);
                let text = m.text.to_lowercase();
                if p.is(pf::COUNTER) {
                    return if opp_spell { 12.0 } else { -1.0 };
                }
                if p.is(pf::SWEEPER) {
                    // The tier that kills the most for its mana; if none
                    // is worth it, the one that comes closest.
                    let extra = state.pool.get(o.def).tiered.get(*i).map_or(0, antikythera_core::mana::ManaCost::mana_value);
                    let g = sweep_gain(state, me, &text, state.pool.get(o.def).mana_cost.mana_value() + extra);
                    return if g >= 0.0 { 12.0 + g } else { -1.0 + 0.01 * g.max(-50.0) };
                }
                if p.is(pf::REMOVAL) {
                    let h = best_harm(state, me, &m.targets, p);
                    return if h >= 2.0 { 10.0 + (h / 2.0).min(5.0) } else { -1.0 };
                }
                if p.is(pf::DRAW) || text.contains("search your library") {
                    return 5.0;
                }
                if text.contains("create") {
                    return 4.0;
                }
                if p.is(pf::GRAVEYARD) {
                    return 0.5;
                }
                if p.is(pf::PUMP | pf::PROTECT) { 2.0 } else { 3.0 }
            }
            Choice::Done => 0.1,
            _ => f64::NEG_INFINITY,
        })
    }

    fn choose_x(state: &GameState, d: &Decision, spell: ObjId) -> ChoiceId {
        let me = d.player;
        let p = state.objects.get(spell).map_or(Profile::default(), |o| pf::of(&state.pool, o.def));
        let last = u32::try_from(d.options.len() - 1).unwrap_or(0);
        if !p.is(pf::SWEEPER) {
            return last;
        }
        // "Each creature with mana value X or less": no more than it takes.
        let want = state
            .creatures_of(state.opponent(me))
            .filter_map(|id| state.objects.get(id))
            .map(|o| if o.kind == ObjKind::Token { 0 } else { state.mana_value(o) })
            .max()
            .unwrap_or(0);
        let life = u32::try_from(state.player(me).life.max(0)).unwrap_or(0);
        let cap = want.min(life.saturating_sub(4));
        let mut best = 0u32;
        for (i, c) in d.options.iter().enumerate() {
            if let Choice::X(n) = c
                && *n <= cap {
                    best = u32::try_from(i).unwrap_or(0);
                }
        }
        best
    }

    fn gift(state: &GameState, d: &Decision, spell: ObjId) -> ChoiceId {
        let me = d.player;
        let text = state.def_of(spell).map(|x| x.oracle_text.to_lowercase()).unwrap_or_default();
        let accept = if text.contains("counter target creature spell") {
            // The gift widens it to any spell: needed for a noncreature one.
            state.stack.iter().rev().filter_map(|id| state.objects.get(*id)).find(|o| o.controller != me && o.ability.is_none()).is_some_and(|o| !state.pool.get(o.def).is_creature())
        } else if text.contains("return target creature an opponent controls") {
            let opp = state.opponent(me);
            let best = |creature: bool| {
                state
                    .permanents_of(opp)
                    .filter(|id| state.characteristics(*id).is_some_and(|c| c.is_creature() == creature && !c.is_land()))
                    .map(|id| eval::permanent_value(state, id))
                    .fold(0.0, f64::max)
            };
            best(false) > best(true) + 2.0
        } else {
            false
        };
        index_of(d, if accept { &Choice::Accept } else { &Choice::Decline }).unwrap_or(0)
    }

    fn you_may(state: &GameState, d: &Decision, def: &CardDef) -> ChoiceId {
        let me = d.player;
        let text = def.oracle_text.to_lowercase();
        let accept = if def.is_land() && text.contains("pay 2 life") {
            // A shock land: untapped only for mana that gets used.
            state.player(me).life > 4 && Self::wants_mana_now(state, me)
        } else if text.contains("you may sacrifice") {
            // Only something small.
            state.permanents_of(me).any(|id| {
                let o = &state.objects[id];
                o.kind == ObjKind::Token && !state.characteristics(id).is_some_and(|c| c.is_creature() && c.power() >= 2)
            })
        } else if text.contains("you may remove a +1/+1 counter") {
            state.creatures_of(me).count() >= 3
        } else if text.contains("you may remove a counter") {
            false
        } else if text.contains("you may discard two cards") {
            sweep_gain(state, me, &text, 0) >= 0.0
        } else {
            true
        };
        index_of(d, if accept { &Choice::Accept } else { &Choice::Decline }).unwrap_or(0)
    }

    // ----- combat -----

    /// Creatures the decision lets attack.
    pub fn eligible_attackers(d: &Decision) -> Vec<ObjId> {
        let mut out: Vec<ObjId> = Vec::new();
        // The full declaration, where there is one, names them all.
        if let Some(Choice::Attackers(set)) = d.options.iter().filter(|c| matches!(c, Choice::Attackers(_))).max_by_key(|c| if let Choice::Attackers(s) = c { s.len() } else { 0 }) {
            out.extend(set.iter().copied());
        }
        for c in &d.options {
            if let Choice::AddAttacker(id) = c
                && !out.contains(id) {
                    out.push(*id);
                }
        }
        out
    }

    /// The attack the policy would make with `eligible`.
    pub fn attack_set(state: &GameState, me: PlayerId, eligible: &[ObjId]) -> Vec<ObjId> {
        let opp = state.opponent(me);
        let blockers: Vec<(ObjId, Characteristics)> = state
            .creatures_of(opp)
            .filter(|id| !state.objects[*id].tapped)
            .filter_map(|id| state.characteristics(id).map(|c| (id, c)))
            .filter(|(_, c)| !c.has(Keyword::CantBlock))
            .collect();
        let attackers: Vec<(ObjId, Characteristics)> = eligible.iter().filter_map(|id| state.characteristics(*id).map(|c| (*id, c))).collect();
        if attackers.is_empty() {
            return Vec::new();
        }
        let opp_life = state.player(opp).life;
        let my_life = state.player(me).life;
        // Damage that gets through however the defender blocks.
        let through = {
            let a: Vec<&Characteristics> = attackers.iter().map(|(_, c)| c).collect();
            let b: Vec<&Characteristics> = blockers.iter().map(|(_, c)| c).collect();
            least_through(&a, &b)
        };
        if through >= opp_life {
            return eligible.to_vec();
        }
        // A race we win: everything in.
        let their_power: i32 = state.creatures_of(opp).filter_map(|id| state.characteristics(id)).map(|c| hit(&c)).sum();
        let my_clock = if through <= 0 { u32::MAX } else { (opp_life.max(1) + through - 1) as u32 / through as u32 };
        let their_clock = if their_power <= 0 { u32::MAX } else { (my_life.max(1) + their_power - 1) as u32 / their_power as u32 };
        if my_clock <= 3 && my_clock <= their_clock {
            return eligible.to_vec();
        }
        let mut out = Vec::new();
        for (id, a) in &attackers {
            if a.power() <= 0 {
                continue;
            }
            let a_damage = state.objects[*id].damage;
            let value_a = eval::permanent_value(state, *id);
            let menace_safe = a.has(Keyword::Menace) && blockers.len() < 2;
            let fine = menace_safe
                || blockers.iter().all(|(bid, b)| {
                    if evades(a, b) {
                        return true;
                    }
                    let (a_kills, b_kills) = wins_fight(a, a_damage, b, state.objects[*bid].damage);
                    // It survives, or it trades for something worth as much.
                    !b_kills || (a_kills && eval::permanent_value(state, *bid) + 0.5 >= value_a)
                });
            if fine {
                out.push(*id);
            }
        }
        // Two blockers can gang up on one attacker: the best of ours
        // stays home when that pays for the defender.
        if blockers.len() >= 2 {
            let best = out.iter().copied().max_by(|x, y| eval::permanent_value(state, *x).partial_cmp(&eval::permanent_value(state, *y)).unwrap_or(std::cmp::Ordering::Equal));
            if let Some((id, a)) = best.and_then(|id| attackers.iter().find(|(x, _)| *x == id)) {
                let able: Vec<(Characteristics, u32, f64)> =
                    blockers.iter().filter(|(_, b)| !evades(a, b)).map(|(bid, b)| (*b, state.objects[*bid].damage, eval::permanent_value(state, *bid))).collect();
                if gang_block(a, state.objects[*id].damage, eval::permanent_value(state, *id), &able).is_some() {
                    out.retain(|x| x != id);
                }
            }
        }
        out
    }

    fn declare_attackers(state: &GameState, d: &Decision) -> ChoiceId {
        let eligible = Self::eligible_attackers(d);
        let want = Self::attack_set(state, d.player, &eligible);
        Self::attack_choice(d, &want)
    }

    /// The option that declares `want`, or the next step toward it.
    pub fn attack_choice(d: &Decision, want: &[ObjId]) -> ChoiceId {
        let mut fallback = None;
        for (i, c) in d.options.iter().enumerate() {
            match c {
                Choice::Attackers(set) if same_set(set, want) => return u32::try_from(i).unwrap_or(0),
                Choice::Attackers(set) if set.is_empty() => fallback = Some(i),
                Choice::AddAttacker(id) if want.contains(id) => return u32::try_from(i).unwrap_or(0),
                Choice::Done => fallback = Some(i),
                _ => {}
            }
        }
        u32::try_from(fallback.unwrap_or(0)).unwrap_or(0)
    }

    /// What an attacker attacks where the defender has planeswalkers: one of
    /// them when the attack removes it, and the player otherwise. The
    /// planeswalkers are taken in turn, and each is given, from the attackers
    /// with no target yet, the ones that remove it for the least power,
    /// counting what is already going at it. So two small creatures go
    /// together where neither would alone, a large one stays on the player
    /// where two small ones are enough, and nothing is sent at a planeswalker
    /// the rest of the attack won't finish. All of them go at the player when
    /// the attackers no untapped creature of the defender can block are
    /// lethal on their own. Past that, who can block is not asked, as it was
    /// not for one attacker.
    fn attack_target(&self, state: &GameState, d: &Decision, attacker: ObjId) -> ChoiceId {
        let power = |id: ObjId| state.characteristics(id).map_or(0, |c| c.power().max(0));
        let loyalty = |pw: ObjId| i32::try_from(state.objects.get(pw).map_or(0, |o| o.counters(CounterKind::Loyalty))).unwrap_or(i32::MAX);
        // The attackers still to be given a target (this one first), and
        // what the ones before it were given.
        let (chosen, rest): (&[(ObjId, Target)], &[ObjId]) = match &state.flow {
            Flow::AttackTargets { chosen, remaining } if !self.lone_attackers => (chosen, remaining.get(1..).unwrap_or(&[])),
            _ => (&[], &[]),
        };
        let mut free: Vec<(ObjId, i32)> = std::iter::once(attacker).chain(rest.iter().copied().take(12)).map(|id| (id, power(id))).filter(|(_, p)| *p > 0).collect();
        // The least power among `free` that removes `need` loyalty: fewer
        // attackers on a tie, then a set with this attacker in it.
        let least = |free: &[(ObjId, i32)], need: i32| -> Option<Vec<ObjId>> {
            let mut best: Option<((i32, u32, bool), u32)> = None;
            for mask in 1u32..(1 << free.len()) {
                let of = |k: usize| mask & (1 << k) != 0;
                let total: i32 = free.iter().enumerate().filter(|(k, _)| of(*k)).map(|(_, (_, p))| *p).sum();
                if total < need {
                    continue;
                }
                let with_me = free.iter().enumerate().any(|(k, (id, _))| of(k) && *id == attacker);
                let key = (total, mask.count_ones(), !with_me);
                if best.is_none_or(|(b, _)| key < b) {
                    best = Some((key, mask));
                }
            }
            best.map(|(_, mask)| free.iter().enumerate().filter(|(k, _)| mask & (1 << k) != 0).map(|(_, (id, _))| *id).collect())
        };
        let mut mine: Option<ObjId> = None;
        for c in &d.options {
            let Choice::AttackTarget(Target::Object(pw)) = c else { continue };
            let left = loyalty(*pw) - chosen.iter().filter(|(_, t)| *t == Target::Object(*pw)).map(|(id, _)| power(*id)).sum::<i32>();
            if loyalty(*pw) <= 0 || left <= 0 {
                continue;
            }
            let Some(set) = least(&free, left) else { continue };
            if set.contains(&attacker) {
                mine = Some(*pw);
                break;
            }
            free.retain(|(id, _)| !set.contains(id));
        }
        // The attackers none of the defender's untapped creatures can
        // block end the game on their own: no planeswalker is worth more
        // than that. (A ground creature does not stop fliers.)
        let lethal = !self.lone_attackers
            && d.options.iter().any(|c| match c {
                Choice::AttackTarget(Target::Player(p)) => {
                    let blockers: Vec<Characteristics> = state
                        .permanents_of(*p)
                        .filter(|id| !state.objects[*id].tapped)
                        .filter_map(|id| state.characteristics(id))
                        .filter(|c| c.is_creature())
                        .collect();
                    let unblockable: i32 = chosen
                        .iter()
                        .map(|(id, _)| *id)
                        .chain(rest.iter().copied())
                        .chain(std::iter::once(attacker))
                        .filter(|id| state.characteristics(*id).is_some_and(|a| blockers.iter().all(|b| evades(&a, b))))
                        .map(power)
                        .sum();
                    unblockable >= state.player(*p).life
                }
                _ => false,
            });
        best_by(d, |_, c| match c {
            Choice::AttackTarget(Target::Player(_)) => 5.0,
            Choice::AttackTarget(Target::Object(pw)) => {
                if !lethal && mine == Some(*pw) { 10.0 } else { 2.0 }
            }
            _ => f64::NEG_INFINITY,
        })
    }

    /// Every (blocker, attacker) pair some option allows.
    pub fn legal_blocks(d: &Decision) -> Vec<(ObjId, ObjId)> {
        let mut out: Vec<(ObjId, ObjId)> = Vec::new();
        for c in &d.options {
            match c {
                Choice::Blocks(set) => {
                    for pair in set {
                        if !out.contains(pair) {
                            out.push(*pair);
                        }
                    }
                }
                Choice::AddBlock { blocker, attacker }
                    if !out.contains(&(*blocker, *attacker)) => {
                        out.push((*blocker, *attacker));
                    }
                _ => {}
            }
        }
        out
    }

    /// The blocks the policy would make: kill an attacker for free, trade
    /// for one worth as much, stand in front of one that can't hurt the
    /// blocker, and chump when the damage would be lethal.
    pub fn block_set(state: &GameState, me: PlayerId, legal: &[(ObjId, ObjId)]) -> Vec<(ObjId, ObjId)> {
        let Some(combat) = state.combat.as_ref() else { return Vec::new() };
        let mut attackers: Vec<(ObjId, Characteristics, bool)> = combat
            .attackers
            .iter()
            .filter_map(|a| state.characteristics(a.id).map(|c| (a.id, c, matches!(a.attacking, Target::Player(p) if p == me))))
            .collect();
        attackers.sort_by_key(|(_, c, _)| -c.power());
        let life = state.player(me).life;
        let mut used: Vec<ObjId> = Vec::new();
        let mut blocks: Vec<(ObjId, ObjId)> = Vec::new();
        let value = |id: ObjId| eval::permanent_value(state, id);
        for (aid, a, _) in &attackers {
            if a.has(Keyword::Menace) {
                continue;
            }
            let a_damage = state.objects[*aid].damage;
            let mut best: Option<(ObjId, f64)> = None;
            for (b, at) in legal {
                if at != aid || used.contains(b) {
                    continue;
                }
                let Some(bc) = state.characteristics(*b) else { continue };
                let (b_kills, a_kills) = wins_fight(&bc, state.objects[*b].damage, a, a_damage);
                let vb = value(*b);
                let score = if b_kills && !a_kills {
                    20.0 - 0.1 * vb
                } else if b_kills && a_kills {
                    if value(*aid) + 0.5 >= vb { 10.0 - 0.1 * vb } else { -1.0 }
                } else if !a_kills && a.power() > 0 && !a.has(Keyword::Trample) {
                    5.0 - 0.1 * vb
                } else {
                    -1.0
                };
                if score > 0.0 && best.is_none_or(|(_, s)| score > s) {
                    best = Some((*b, score));
                }
            }
            if let Some((b, _)) = best {
                used.push(b);
                blocks.push((b, *aid));
            }
        }
        // Two on one: together they kill what neither does alone.
        for (aid, a, _) in &attackers {
            if blocks.iter().any(|(_, x)| x == aid) {
                continue;
            }
            let able: Vec<(ObjId, Characteristics, u32, f64)> = legal
                .iter()
                .filter(|(b, at)| at == aid && !used.contains(b))
                .filter_map(|(b, _)| state.characteristics(*b).map(|c| (*b, c, state.objects[*b].damage, value(*b))))
                .collect();
            let stats: Vec<(Characteristics, u32, f64)> = able.iter().map(|(_, c, d, v)| (*c, *d, *v)).collect();
            if let Some((i, j, _)) = gang_block(a, state.objects[*aid].damage, value(*aid), &stats) {
                for k in [i, j] {
                    used.push(able[k].0);
                    blocks.push((able[k].0, *aid));
                }
            }
        }
        // Chump while the rest would kill us. A blocked trampler still
        // deals what is left over its blockers; menace takes two bodies.
        // True when what gets through in the end is less than our life.
        let toughness = |b: ObjId| state.characteristics(b).map_or(0, |c| c.toughness());
        let chump = |blocks: &mut Vec<(ObjId, ObjId)>, used: &mut Vec<ObjId>| loop {
            let incoming: i32 = attackers
                .iter()
                .filter(|(_, _, at_me)| *at_me)
                .map(|(aid, c, _)| {
                    let mine: Vec<ObjId> = blocks.iter().filter(|(_, a)| a == aid).map(|(b, _)| *b).collect();
                    if mine.is_empty() { hit(c) } else { past_blockers(c, mine.iter().map(|b| toughness(*b)).sum(), mine.len() as i32) }
                })
                .sum();
            if incoming < life {
                break true;
            }
            // The block that takes the most off, with the cheapest bodies.
            let mut pick: Option<(Vec<ObjId>, ObjId, f64)> = None;
            for (aid, a, at_me) in &attackers {
                if !*at_me || blocks.iter().any(|(_, x)| x == aid) {
                    continue;
                }
                let mut able: Vec<ObjId> = legal.iter().filter(|(b, at)| at == aid && !used.contains(b)).map(|(b, _)| *b).collect();
                let need = if a.has(Keyword::Menace) { 2 } else { 1 };
                if able.len() < need {
                    continue;
                }
                able.sort_by(|x, y| value(*x).partial_cmp(&value(*y)).unwrap_or(std::cmp::Ordering::Equal));
                // Against a trampler the toughest of the cheap bodies would
                // do more, but the cheapest is what a chump block gives up.
                able.truncate(need);
                let saved = hit(a) - past_blockers(a, able.iter().map(|b| toughness(*b)).sum(), need as i32);
                if saved <= 0 {
                    continue;
                }
                let s = f64::from(saved) * 10.0 - able.iter().map(|b| value(*b)).sum::<f64>();
                if pick.as_ref().is_none_or(|(_, _, best)| s > *best) {
                    pick = Some((able, *aid, s));
                }
            }
            match pick {
                Some((bs, a, _)) => {
                    for b in bs {
                        used.push(b);
                        blocks.push((b, a));
                    }
                }
                None => break false,
            }
        };
        if !chump(&mut blocks, &mut used) {
            // The blocks made for value leave us dead: block only to live,
            // if that works.
            let (mut alive, mut bodies) = (Vec::new(), Vec::new());
            if chump(&mut alive, &mut bodies) {
                return alive;
            }
        }
        blocks
    }

    fn declare_blockers(state: &GameState, d: &Decision) -> ChoiceId {
        let legal = Self::legal_blocks(d);
        let want = Self::block_set(state, d.player, &legal);
        Self::block_choice(d, &want)
    }

    /// The option that declares `want`, or the next step toward it.
    pub fn block_choice(d: &Decision, want: &[(ObjId, ObjId)]) -> ChoiceId {
        let mut fallback = None;
        for (i, c) in d.options.iter().enumerate() {
            match c {
                Choice::Blocks(set) if same_set(set, want) => return u32::try_from(i).unwrap_or(0),
                Choice::Blocks(set) if set.is_empty() => fallback = Some(i),
                Choice::AddBlock { blocker, attacker } if want.contains(&(*blocker, *attacker)) => return u32::try_from(i).unwrap_or(0),
                Choice::Done => fallback = Some(i),
                _ => {}
            }
        }
        u32::try_from(fallback.unwrap_or(0)).unwrap_or(0)
    }

    /// Divide a creature's combat damage: kill what it can, the most
    /// valuable first, and send the rest on to the player when it
    /// tramples. (The engine lists "everything on the first blocker"
    /// first, which wastes trample and the second blocker.)
    fn assign_damage(state: &GameState, d: &Decision, source: ObjId) -> ChoiceId {
        let touch = state.characteristics(source).is_some_and(|c| c.has(Keyword::Deathtouch));
        best_by(d, |_, c| {
            let Choice::Division(parts) = c else { return f64::NEG_INFINITY };
            let mut s = 0.0;
            for (t, amount) in parts {
                let n = i32::try_from(*amount).unwrap_or(i32::MAX);
                match t {
                    Target::Player(p) => {
                        let life = state.player(*p).life;
                        s += if n >= life { 1000.0 } else { eval::life_value(life) - eval::life_value(life - n) };
                    }
                    Target::Object(id) => {
                        let (Some(c), Some(o)) = (state.characteristics(*id), state.objects.get(*id)) else { continue };
                        if c.is_creature() {
                            let need = if touch { 1 } else { (c.toughness() - i32::try_from(o.damage).unwrap_or(0)).max(1) };
                            if n >= need && !c.has(Keyword::Indestructible) {
                                s += 1.0 + eval::permanent_value(state, *id);
                            }
                        } else if c.is_planeswalker() {
                            let loyalty = o.counters(antikythera_core::card::CounterKind::Loyalty);
                            s += if *amount >= loyalty { 1.0 + eval::permanent_value(state, *id) } else { 0.3 * f64::from(*amount) };
                        }
                    }
                }
            }
            s
        })
    }

    // ----- cards in and out of hand -----

    /// How many lands this deck wants on the battlefield: one more than
    /// the mana value seven in eight of its spells stay under, between
    /// four and seven.
    fn lands_wanted(state: &GameState, me: PlayerId) -> u32 {
        let p = state.player(me);
        // A card that makes itself cheaper counts as four at most.
        let mut costs: Vec<u32> = p
            .library
            .iter()
            .chain(p.hand.iter())
            .filter_map(|id| state.objects.get(*id))
            .filter(|o| !state.pool.get(o.def).is_land())
            .map(|o| {
                let mv = state.pool.get(o.def).mana_cost.mana_value();
                if pf::of(&state.pool, o.def).cheaper == pf::Cheaper::No { mv } else { mv.min(4) }
            })
            .collect();
        if costs.is_empty() {
            return 4;
        }
        costs.sort_unstable();
        let k = (costs.len() * 7 / 8).min(costs.len() - 1);
        (costs[k] + 1).clamp(4, 7)
    }

    fn lands_in_hand(state: &GameState, me: PlayerId) -> u32 {
        state.player(me).hand.iter().filter(|id| state.def_of(**id).is_some_and(CardDef::is_land)).count() as u32
    }

    /// How much a player with `lands` on the battlefield and `hand_lands`
    /// more in hand wants this card in hand: a land while the deck is
    /// short of them (most of all with none in hand), a spell it can cast
    /// soon, the costlier the better.
    fn want(def: &CardDef, cost: u32, lands: u32, hand_lands: u32, wanted: u32, missing: u8) -> f64 {
        let mv = f64::from(def.mana_cost.mana_value());
        if def.is_land() {
            let short = wanted.saturating_sub(lands + hand_lands);
            let need = match (short, hand_lands) {
                (0, _) => 1.0,
                (_, 0) => 13.0,
                (1, _) => 8.0,
                (2, _) => 9.5,
                _ => 11.0,
            };
            let colors = pf::land_colors(def);
            need + 4.0 * f64::from((colors & missing).count_ones()) + 0.2 * f64::from(colors.count_ones())
        } else if cost <= lands + 1 {
            6.0 + mv
        } else {
            4.0 + mv - 2.0 * f64::from(cost - (lands + 1))
        }
    }

    /// The card in hand the player wants least. When the cards on offer
    /// are another player's (Duress, Deceit), the one they want most.
    fn discard(state: &GameState, d: &Decision) -> ChoiceId {
        let me = d.player;
        let owner = d.options.iter().find_map(|c| match c {
            Choice::Discard { card, .. } => state.objects.get(*card).map(|o| o.owner),
            _ => None,
        });
        if let Some(them) = owner.filter(|p| *p != me) {
            return Self::take(state, d, them);
        }
        let (lands, _) = lands_of(state, me);
        let in_hand = Self::lands_in_hand(state, me);
        let wanted = Self::lands_wanted(state, me);
        let missing = Self::missing_colors(state, me);
        best_by(d, |_, c| {
            let Choice::Discard { def: card, .. } = c else { return f64::NEG_INFINITY };
            let def = state.pool.get(*card);
            // A land is weighed against the other lands in hand.
            -Self::want(def, pf::cost_soon(state, me, *card), lands, in_hand.saturating_sub(u32::from(def.is_land())), wanted, missing)
        })
    }

    /// The card to take from `them`'s revealed hand: the spell they could
    /// cast soonest for the most, by the lands they have in play. Only
    /// the cards shown and public zones are read.
    fn take(state: &GameState, d: &Decision, them: PlayerId) -> ChoiceId {
        let (lands, _) = lands_of(state, them);
        let shown_lands = d.options.iter().filter(|c| matches!(c, Choice::Discard { def, .. } if state.pool.get(*def).is_land())).count();
        best_by(d, |_, c| {
            let Choice::Discard { def: card, .. } = c else { return f64::NEG_INFINITY };
            let def = state.pool.get(*card);
            if def.is_land() {
                // Their only land while they are short of them.
                if lands < 3 && shown_lands == 1 { 9.0 } else { 1.0 }
            } else {
                Self::want(def, pf::cost_now(state, them, *card), lands, 0, 0, 0)
            }
        })
    }

    /// A card for an effect to act on: the least of ours to give up, the
    /// best of what we get back.
    fn choose_card(state: &GameState, d: &Decision) -> ChoiceId {
        let me = d.player;
        let theirs = d.options.iter().find_map(|c| match c {
            Choice::Discard { card, .. } => state.objects.get(*card).filter(|o| o.zone == Zone::Hand).map(|o| o.owner),
            _ => None,
        });
        if let Some(them) = theirs.filter(|p| *p != me) {
            return Self::take(state, d, them);
        }
        let (lands, _) = lands_of(state, me);
        let in_hand = Self::lands_in_hand(state, me);
        let wanted = Self::lands_wanted(state, me);
        let missing = Self::missing_colors(state, me);
        best_by(d, |_, c| match c {
            Choice::Sacrifice(id) => 5.0 - eval::permanent_value(state, *id),
            Choice::Discard { card, def: r } => {
                let def = state.pool.get(*r);
                let cost = pf::cost_soon(state, me, *r);
                if state.objects.get(*card).is_some_and(|o| o.zone == Zone::Hand) {
                    (25.0 - Self::want(def, cost, lands, in_hand.saturating_sub(u32::from(def.is_land())), wanted, missing)).max(0.5)
                } else {
                    Self::want(def, cost, lands, in_hand, wanted, missing)
                }
            }
            Choice::Done => 0.0,
            _ => 1.0,
        })
    }

    /// Whether a card on top of the library is one to keep.
    fn wanted(state: &GameState, me: PlayerId, id: ObjId) -> bool {
        let Some(def) = state.def_of(id) else { return true };
        let (lands, _) = lands_of(state, me);
        let hand_lands = Self::lands_in_hand(state, me);
        if def.is_land() {
            lands + hand_lands < Self::lands_wanted(state, me)
        } else {
            state.objects.get(id).map_or(def.mana_cost.mana_value(), |o| pf::cost_soon(state, me, o.def)) <= lands + hand_lands + 2
        }
    }

    fn scry(state: &GameState, d: &Decision) -> ChoiceId {
        let me = d.player;
        // Every card on offer, from the largest option.
        let all: Vec<ObjId> = d
            .options
            .iter()
            .filter_map(|c| match c {
                Choice::ScryBottom(v) | Choice::SurveilGraveyard(v) => Some(v),
                _ => None,
            })
            .max_by_key(|v| v.len())
            .cloned()
            .unwrap_or_default();
        let away: Vec<ObjId> = all.into_iter().filter(|id| !Self::wanted(state, me, *id)).collect();
        d.options
            .iter()
            .position(|c| matches!(c, Choice::ScryBottom(v) | Choice::SurveilGraveyard(v) if same_set(v, &away)))
            .and_then(|i| u32::try_from(i).ok())
            .unwrap_or(0)
    }

    /// A card from a search: by the strategic model when there is one and
    /// the card goes to the hand. Which land, the rules say: they know the
    /// colours.
    fn search(&self, state: &GameState, d: &Decision) -> ChoiceId {
        match self.cards.and_then(|m| cards::search(m, state, d)) {
            Some((pick, false)) => pick,
            Some((_, true)) => Self::search_library(state, d, true),
            None => Self::search_library(state, d, false),
        }
    }

    /// The rules' pick from a search; with `a_land`, their pick among the
    /// lands on offer.
    fn search_library(state: &GameState, d: &Decision, a_land: bool) -> ChoiceId {
        let me = d.player;
        let missing = Self::missing_colors(state, me);
        let (lands, _) = lands_of(state, me);
        // "Put it into your graveyard": the best thing to bring back.
        let to_graveyard = state
            .stack
            .last()
            .and_then(|id| state.def_of(*id))
            .is_some_and(|def| def.oracle_text.to_lowercase().contains("put it into your graveyard"));
        let in_hand = Self::lands_in_hand(state, me);
        let wanted = Self::lands_wanted(state, me);
        best_by(d, |_, c| match c {
            Choice::Target(Target::Object(id)) => {
                let Some(def) = state.def_of(*id) else { return 0.0 };
                if a_land && !def.is_land() {
                    return f64::NEG_INFINITY;
                }
                if to_graveyard && !def.is_land() {
                    let mv = def.mana_cost.mana_value();
                    return if def.is_creature() && mv <= 4 { 10.0 + f64::from(mv) } else { 1.0 };
                }
                let cost = state.objects.get(*id).map_or(def.mana_cost.mana_value(), |o| pf::cost_soon(state, me, o.def));
                Self::want(def, cost, lands, in_hand, wanted, missing)
            }
            Choice::Decline | Choice::Done => 0.0,
            _ => 1.0,
        })
    }

    fn choose_type(state: &GameState, d: &Decision) -> ChoiceId {
        let me = d.player;
        let p = state.player(me);
        let names: Vec<&str> = d
            .options
            .iter()
            .map(|c| match c {
                Choice::Subtype(s) => state.pool.subtype_name(*s),
                _ => "",
            })
            .collect();
        if names.contains(&"Plains") {
            // A basic land type: the colour the deck's spells ask for most
            // and the lands in play make least.
            let mut need = [0.0f64; 5];
            for id in p.hand.iter().chain(p.library.iter()) {
                let Some(card) = state.objects.get(*id).map(|o| o.def) else { continue };
                if state.pool.get(card).is_land() {
                    continue;
                }
                let colors = cost_colors(state, card);
                let in_hand = state.objects.get(*id).is_some_and(|o| o.zone == Zone::Hand);
                for (i, n) in need.iter_mut().enumerate() {
                    if colors & (1 << i) != 0 {
                        *n += if in_hand { 4.0 } else { 1.0 };
                    }
                }
            }
            let mut have = [0u32; 5];
            for id in state.permanents_of(me) {
                let def = state.pool.get(state.objects[id].def);
                if def.is_land() {
                    let colors = pf::land_colors(def);
                    for (i, h) in have.iter_mut().enumerate() {
                        if colors & (1 << i) != 0 {
                            *h += 1;
                        }
                    }
                }
            }
            return best_by(d, |i, _| {
                let k = ["Plains", "Island", "Swamp", "Mountain", "Forest"].iter().position(|t| *t == names[i]);
                k.map_or(-1.0, |k| need[k] / f64::from(1 + 2 * have[k]))
            });
        }
        // A creature type: the one most of the deck's creatures share.
        let mut counts: std::collections::HashMap<&str, u32> = std::collections::HashMap::new();
        for id in p.hand.iter().chain(p.library.iter()) {
            let Some(def) = state.def_of(*id) else { continue };
            if def.is_creature() {
                for s in &def.subtypes {
                    *counts.entry(s.as_str()).or_insert(0) += 1;
                }
            }
        }
        best_by(d, |i, _| f64::from(counts.get(names[i]).copied().unwrap_or(0)))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use antikythera_core::decision::StepResult;
    use antikythera_core::engine::Engine;

    use super::*;

    /// The position a scenario's setup lines describe (see the engine's
    /// crates/antikythera-scenario/SYNTAX.md).
    fn position(setup: &str) -> Engine {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let text = format!("scenario \"policy\" {{\n{setup}\n  run_to turn 1 end\n}}\n");
        let sc = antikythera_scenario::parse(&text).expect("scenario parses");
        antikythera_scenario::start_engine(&pool, &sc[0]).expect("engine starts")
    }

    /// Play turn 1 with the fast policy in both seats, except where
    /// `forced` answers first.
    fn play_turn(engine: &mut Engine, forced: &dyn Fn(&GameState, &Decision) -> Option<ChoiceId>) {
        let mut policies = [Policy::new(), Policy::new()];
        for _ in 0..300 {
            let d = match engine.current() {
                StepResult::Decision(d) if engine.state().turn_number == 1 => d.clone(),
                _ => return,
            };
            let c = forced(engine.state(), &d).unwrap_or_else(|| policies[d.player.index()].choose(engine.state(), &d));
            engine.step(c).expect("a legal choice");
        }
        panic!("turn 1 did not end");
    }

    fn count(state: &GameState, p: PlayerId, name: &str) -> usize {
        state.permanents_of(p).filter(|id| state.name_of(*id) == name).count()
    }

    /// The fullest declaration on offer: every attacker, or every block.
    fn all_in(d: &Decision) -> Option<ChoiceId> {
        let size = |c: &Choice| match c {
            Choice::Attackers(s) => s.len(),
            Choice::Blocks(s) => s.len(),
            _ => 0,
        };
        d.options.iter().enumerate().max_by_key(|(_, c)| size(c)).and_then(|(i, _)| u32::try_from(i).ok())
    }

    const A: PlayerId = PlayerId(0);
    const B: PlayerId = PlayerId(1);

    fn in_hand(state: &GameState, p: PlayerId, name: &str) -> ObjId {
        *state.player(p).hand.iter().find(|id| state.name_of(**id) == name).unwrap_or_else(|| panic!("no {name} in hand"))
    }

    #[test]
    fn a_hand_whose_lands_pay_for_none_of_its_spells_goes_back() {
        let hand = |lands: &str| position(&format!("  hand A: {lands}, 2 \"Shock\", \"Hill Giant\", \"Duress\"\n  library A: 20 \"Mountain\", 20 \"Swamp\", 13 \"Hill Giant\""));
        // Three lands and four spells, all red or black.
        assert!(!Policy::keeps(hand("3 \"Plains\"").state(), A, 0, false));
        assert!(Policy::keeps(hand("2 \"Plains\", \"Mountain\"").state(), A, 0, false));
        assert!(Policy::keeps(hand("3 \"Swamp\"").state(), A, 0, false));
        // After a mulligan the six are kept all the same.
        assert!(Policy::keeps(hand("3 \"Plains\"").state(), A, 1, false));
        // A hybrid symbol is paid by either colour.
        let e = position("  hand A: 3 \"Plains\", 2 \"Boros Reckoner\", 2 \"Shock\"\n  library A: 20 \"Mountain\", 20 \"Plains\", 13 \"Hill Giant\"");
        assert!(Policy::keeps(e.state(), A, 0, false));
        // A card with an adventure is paid for by either of its costs:
        // Callous Sell-Sword is black, its Burn Together red.
        let e = position("  hand A: 3 \"Mountain\", 4 \"Callous Sell-Sword\"\n  library A: 20 \"Mountain\", 33 \"Callous Sell-Sword\"");
        assert!(Policy::keeps(e.state(), A, 0, false));
        // A prepare spell is never cast from hand: Blossom-Blessed Angel
        // is white, whatever its Seed Suture costs.
        let e = position("  hand A: 3 \"Forest\", 4 \"Blossom-Blessed Angel\"\n  library A: 20 \"Forest\", 33 \"Blossom-Blessed Angel\"");
        assert!(!Policy::keeps(e.state(), A, 0, false));
    }

    #[test]
    fn mana_is_wanted_when_any_spells_fill_it() {
        // Three lands, a three-drop and two two-drops: a fourth mana casts
        // both two-drops, where the three-drop alone leaves it unused.
        let e = position("  battlefield A: 3 \"Forest\"\n  hand A: \"Centaur Courser\", 2 \"Grizzly Bears\", \"Forest\"");
        assert!(Policy::wants_mana_now(e.state(), A));
        // A three-drop and a four-drop: a fourth mana still casts one spell,
        // and a bigger one.
        let e = position("  battlefield A: 3 \"Forest\"\n  hand A: \"Centaur Courser\", \"Hill Giant\", \"Forest\"");
        assert!(Policy::wants_mana_now(e.state(), A));
        // Two three-drops: nothing more to cast with a fourth.
        let e = position("  battlefield A: 3 \"Forest\"\n  hand A: 2 \"Centaur Courser\", \"Forest\"");
        assert!(!Policy::wants_mana_now(e.state(), A));
    }

    #[test]
    fn a_land_that_fetches_a_basic_makes_that_basics_colour() {
        // Three fetch lands and four green creatures, in a deck of Forests.
        let hand = |basics: &str| position(&format!("  hand A: 3 \"Fabled Passage\", 2 \"Llanowar Elves\", 2 \"Grizzly Bears\"\n  library A: {basics}, 33 \"Grizzly Bears\""));
        assert!(Policy::keeps(hand("20 \"Forest\"").state(), A, 0, false));
        // With only Plains to find, the hand casts nothing.
        assert!(!Policy::keeps(hand("20 \"Plains\"").state(), A, 0, false));
        // Two fetch lands in a deck heavy in lands keep on a cheap spell
        // the basics they find can cast.
        let two = |basics: &str| position(&format!("  hand A: 2 \"Fabled Passage\", \"Llanowar Elves\", 4 \"Craw Wurm\"\n  library A: {basics}, 28 \"Craw Wurm\""));
        assert!(Policy::keeps(two("25 \"Forest\"").state(), A, 0, false));
        assert!(!Policy::keeps(two("25 \"Plains\"").state(), A, 0, false));
        // At the bottom a fetch land is no more spare than the Forest it
        // finds, and less so when it can find a second colour.
        let score = |basics: &str, name: &str| {
            let e = position(&format!("  hand A: 2 \"Fabled Passage\", 3 \"Forest\", \"Llanowar Elves\", \"Grizzly Bears\"\n  library A: {basics}, 33 \"Grizzly Bears\""));
            Policy::bottom_score(e.state(), A, in_hand(e.state(), A, name), false)
        };
        assert!((score("20 \"Forest\"", "Fabled Passage") - score("20 \"Forest\"", "Forest")).abs() < 1e-9);
        assert!(score("10 \"Forest\", 10 \"Plains\"", "Fabled Passage") < score("10 \"Forest\", 10 \"Plains\"", "Forest"));
    }

    #[test]
    fn two_lands_keep_on_a_cheap_spell_they_can_cast() {
        // A deck heavy in lands (27 of 60): two lands want a cheap play.
        let hand = |cheap: &str| position(&format!("  hand A: 2 \"Island\", {cheap}, 4 \"Air Elemental\"\n  library A: 25 \"Island\", 28 \"Air Elemental\""));
        assert!(Policy::keeps(hand("\"Coral Merfolk\"").state(), A, 0, false));
        assert!(!Policy::keeps(hand("\"Grizzly Bears\"").state(), A, 0, false));
    }

    /// A card goes to the bottom by what it will be played for: a warp
    /// cost or a cheap other face counts, the printed cost does not.
    #[test]
    fn a_card_with_a_cheap_way_to_play_it_is_not_the_first_to_the_bottom() {
        let e = position("  hand A: 2 \"Island\", \"Plains\", \"Quantum Riddler\", \"Air Elemental\", \"Coral Merfolk\", \"Opt\"");
        let s = e.state();
        let now = |name: &str| Policy::bottom_score(s, A, in_hand(s, A, name), false);
        let before = |name: &str| Policy::bottom_score(s, A, in_hand(s, A, name), true);
        // Both cost five as printed; Quantum Riddler warps for two.
        assert!(before("Quantum Riddler") >= before("Air Elemental"));
        assert!(now("Air Elemental") > now("Quantum Riddler") + 2.0, "{} {}", now("Air Elemental"), now("Quantum Riddler"));
    }

    /// Five cards without a land go back; with one they are kept, and any
    /// four are. (The London mulligan shows seven cards each time.)
    #[test]
    fn five_cards_without_a_land_are_not_kept() {
        let five = |cards: &str| position(&format!("  hand A: {cards}\n  library A: 24 \"Island\", 31 \"Coral Merfolk\""));
        assert!(!Policy::keeps(five("7 \"Coral Merfolk\"").state(), A, 2, false));
        assert!(Policy::keeps(five("7 \"Coral Merfolk\"").state(), A, 2, true));
        assert!(Policy::keeps(five("\"Island\", 6 \"Coral Merfolk\"").state(), A, 2, false));
        assert!(Policy::keeps(five("7 \"Coral Merfolk\"").state(), A, 3, false));
    }

    #[test]
    fn the_land_the_hand_can_spare_goes_to_the_bottom() {
        let e = position("  hand A: 4 \"Island\", \"Mountain\", \"Shock\", \"Coral Merfolk\"");
        let s = e.state();
        let score = |name: &str| Policy::bottom_score(s, A, in_hand(s, A, name), false);
        // One Island of four, never the only Mountain under the Shock.
        assert!(score("Island") > score("Mountain") + 2.0, "{} {}", score("Island"), score("Mountain"));
        assert!(score("Island") > score("Shock"));
        // With lands to keep, a spell they can't pay for goes before one they can.
        let e = position("  hand A: 3 \"Island\", \"Duress\", \"Coral Merfolk\", 2 \"Merfolk of the Pearl Trident\"");
        let s = e.state();
        let score = |name: &str| Policy::bottom_score(s, A, in_hand(s, A, name), false);
        assert!(score("Duress") > score("Coral Merfolk") && score("Coral Merfolk") > score("Island"));
    }

    #[test]
    fn a_blocked_trampler_sends_the_rest_to_the_player() {
        let mut e = position("  battlefield A: \"Colossal Dreadmaw\"\n  battlefield B: \"Grizzly Bears\"");
        play_turn(&mut e, &|_, d| if d.player == B && matches!(d.kind, DecisionKind::DeclareBlockers) { all_in(d) } else { None });
        assert_eq!(e.state().player(B).life, 16);
        assert_eq!(count(e.state(), B, "Grizzly Bears"), 0);
    }

    #[test]
    fn a_double_blocked_attacker_kills_both_blockers_when_it_can() {
        let mut e = position("  battlefield A: \"Craw Wurm\"\n  battlefield B: 2 \"Grizzly Bears\"");
        play_turn(&mut e, &|_, d| if matches!(d.kind, DecisionKind::DeclareAttackers | DecisionKind::DeclareBlockers) { all_in(d) } else { None });
        assert_eq!(count(e.state(), B, "Grizzly Bears"), 0);
        assert_eq!(count(e.state(), A, "Craw Wurm"), 0);
    }

    #[test]
    fn two_blockers_gang_up_when_it_pays() {
        // Two 2/2s kill a 3/3 that can only take one of them with it.
        let mut e = position("  battlefield A: \"Hill Giant\"\n  battlefield B: 2 \"Grizzly Bears\"");
        play_turn(&mut e, &|_, d| if matches!(d.kind, DecisionKind::DeclareAttackers) { all_in(d) } else { None });
        assert_eq!(count(e.state(), A, "Hill Giant"), 0);
        assert_eq!(count(e.state(), B, "Grizzly Bears"), 1);
        assert_eq!(e.state().player(B).life, 20);
    }

    #[test]
    fn an_attacker_stays_home_from_a_double_block() {
        let mut e = position("  battlefield A: \"Hill Giant\"\n  battlefield B: 2 \"Grizzly Bears\"");
        play_turn(&mut e, &|_, _| None);
        assert_eq!(e.state().player(B).life, 20);
        assert_eq!(count(e.state(), A, "Hill Giant"), 1);
        // One blocker can't hurt it: it attacks, and the 2/2 stays out of the way.
        let mut e = position("  battlefield A: \"Hill Giant\"\n  battlefield B: \"Grizzly Bears\"");
        play_turn(&mut e, &|_, _| None);
        assert_eq!(e.state().player(B).life, 17);
    }

    #[test]
    fn the_legend_rule_keeps_the_bigger_copy() {
        let mut e = position(
            "  battlefield A: \"Amalia Benavides Aguirre\" with 3 +1/+1, \"Plains\", \"Swamp\"\n  hand A: \"Amalia Benavides Aguirre\"\n  start turn 1 A precombat_main",
        );
        let cast = Cell::new(false);
        play_turn(&mut e, &|_, d| {
            if cast.get() || !matches!(d.kind, DecisionKind::PriorityAction) {
                return None;
            }
            let i = d.options.iter().position(|c| matches!(c, Choice::Cast(_)))?;
            cast.set(true);
            u32::try_from(i).ok()
        });
        assert!(cast.get());
        let state = e.state();
        let kept: Vec<ObjId> = state.permanents_of(A).filter(|id| state.name_of(*id) == "Amalia Benavides Aguirre").collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(state.objects[kept[0]].counters(antikythera_core::card::CounterKind::PlusOnePlusOne), 3);
    }

    fn cast_first(d: &Decision, done: &Cell<bool>) -> Option<ChoiceId> {
        if done.get() || !matches!(d.kind, DecisionKind::PriorityAction) {
            return None;
        }
        let i = d.options.iter().position(|c| matches!(c, Choice::Cast(_)))?;
        done.set(true);
        u32::try_from(i).ok()
    }

    #[test]
    fn a_card_taken_from_a_hand_is_the_one_its_owner_wants() {
        // With six lands the opponent casts the seven-drop next turn. The
        // caster's own single land says nothing about that.
        let mut e = position(
            "  battlefield A: \"Swamp\"\n  battlefield B: 6 \"Island\" tapped\n  hand A: \"Duress\"\n  hand B: \"Cancel\", \"Jeskai Revelation\"\n  start turn 1 A precombat_main",
        );
        let cast = Cell::new(false);
        play_turn(&mut e, &|_, d| if d.player == A { cast_first(d, &cast) } else { None });
        assert!(cast.get());
        let state = e.state();
        let hand: Vec<&str> = state.player(B).hand.iter().map(|id| state.name_of(*id)).collect();
        assert_eq!(hand, ["Cancel"]);
    }

    #[test]
    fn burn_is_not_aimed_at_its_own_side() {
        // The only creature in play is the caster's.
        let mut e = position("  battlefield A: \"Grizzly Bears\" tapped, \"Mountain\"\n  hand A: \"Shock\"\n  start turn 1 A precombat_main");
        let cast = Cell::new(false);
        play_turn(&mut e, &|_, d| if d.player == A { cast_first(d, &cast) } else { None });
        assert!(cast.get());
        assert_eq!(count(e.state(), A, "Grizzly Bears"), 1);
        assert_eq!(e.state().player(B).life, 18);
    }

    #[test]
    fn a_double_striker_counts_twice_for_a_chump_block() {
        // At 2 life a 1/2 double striker is lethal: the 2/1 dies in its way.
        let mut e = position("  life B 2\n  battlefield A: \"Boros Swiftblade\"\n  battlefield B: \"Savannah Lions\"");
        play_turn(&mut e, &|_, d| if matches!(d.kind, DecisionKind::DeclareAttackers) { all_in(d) } else { None });
        assert_eq!(e.state().player(B).life, 2);
        assert_eq!(count(e.state(), B, "Savannah Lions"), 0);
    }

    #[test]
    fn chump_blocks_count_what_tramples_over() {
        // 6 trample and 3 into two 2/2s at 5 life: blocking the trampler
        // alone still lets 4 + 3 through, so both attackers are blocked.
        let mut e = position("  life B 5\n  battlefield A: \"Colossal Dreadmaw\", \"Hill Giant\"\n  battlefield B: 2 \"Grizzly Bears\"");
        play_turn(&mut e, &|_, d| if matches!(d.kind, DecisionKind::DeclareAttackers) { all_in(d) } else { None });
        assert_eq!(e.state().player(B).life, 1);
    }

    #[test]
    fn a_sweeper_is_sized_to_what_it_kills() {
        // Three lands pay for the 2-damage tier of Fire Magic: both 2/2s die.
        let mut e = position("  battlefield A: 3 \"Mountain\"\n  battlefield B: 2 \"Grizzly Bears\"\n  hand A: \"Fire Magic\"\n  start turn 1 A precombat_main");
        play_turn(&mut e, &|_, _| None);
        assert_eq!(count(e.state(), B, "Grizzly Bears"), 0);
        // Nothing it can pay for kills a 6/4: the card stays in hand.
        let mut e = position("  battlefield A: 3 \"Mountain\"\n  battlefield B: \"Craw Wurm\"\n  hand A: \"Fire Magic\"\n  start turn 1 A precombat_main");
        play_turn(&mut e, &|_, _| None);
        assert_eq!(e.state().player(A).hand.len(), 1);
    }

    #[test]
    fn removal_goes_to_the_creature_that_will_grow() {
        // A 0/1 that grows with every land is the one to shoot, not the 2/2.
        let mut e = position("  battlefield A: \"Mountain\"\n  battlefield B: \"Sazh's Chocobo\", \"Grizzly Bears\"\n  hand A: \"Shock\"\n  start turn 1 A precombat_main");
        play_turn(&mut e, &|_, _| None);
        assert_eq!(count(e.state(), B, "Sazh's Chocobo"), 0);
        assert_eq!(count(e.state(), B, "Grizzly Bears"), 1);
    }

    #[test]
    fn a_flash_tapper_is_cast_before_attackers_are_declared() {
        // The 6/4 is tapped at its controller's beginning of combat and never attacks.
        let mut e = position("  battlefield A: \"Craw Wurm\"\n  battlefield B: 2 \"Island\"\n  hand B: \"Floodpits Drowner\"\n  start turn 1 A precombat_main");
        play_turn(&mut e, &|_, _| None);
        assert_eq!(count(e.state(), B, "Floodpits Drowner"), 1);
        assert_eq!(e.state().player(B).life, 20);
        // A 1/1 is not worth the card: the tapper stays in hand for now.
        let mut e = position("  battlefield A: \"Llanowar Elves\"\n  battlefield B: 2 \"Island\"\n  hand B: \"Floodpits Drowner\"\n  start turn 1 A precombat_main");
        play_turn(&mut e, &|s, d| {
            // Only the beginning of combat is under test: nothing is cast later in the turn.
            (d.player == B && s.step != Step::BeginningOfCombat && matches!(d.kind, DecisionKind::PriorityAction)).then(|| d.options.iter().position(|c| *c == Choice::Pass).and_then(|i| u32::try_from(i).ok())).flatten()
        });
        assert_eq!(count(e.state(), B, "Floodpits Drowner"), 0);
    }

    #[test]
    fn tap_clauses_from_text() {
        assert_eq!(tap_clause("flash\nthis creature enters tapped unless it's your turn.\nwhen this creature enters, tap up to two target creatures."), Some((2, 0)));
        assert_eq!(tap_clause("flash\nvigilance\nwhen this creature enters, tap target creature an opponent controls and put a stun counter on it."), Some((1, 0)));
        // The tap is the second target of the spell.
        assert_eq!(tap_clause("vibrant outburst deals 3 damage to any target. tap up to one target creature."), Some((1, 1)));
        // Not a tap, not sure to be chosen, not now, not on entering.
        assert_eq!(tap_clause("untap target creature. it gets +1/+0 and gains indestructible until end of turn."), None);
        assert_eq!(tap_clause("flash\nwhen this creature enters, choose one —\n• tap target creature.\n• untap target creature."), None);
        assert_eq!(tap_clause("{1}{u}, {t}: tap target creature."), None);
        assert_eq!(tap_clause("flash\nvaliant — whenever this creature becomes the target of a spell or ability you control for the first time each turn, tap target creature an opponent controls."), None);
        assert_eq!(tap_clause("when this creature dies, tap target creature."), None);
        // The entering trigger has a name of its own; another permanent entering is not the card being cast.
        assert_eq!(tap_clause("flash\nflying\nwasp's sting — when the wondrous wasp enters, tap up to one target creature. it loses all abilities for as long as the wondrous wasp remains on the battlefield."), Some((1, 0)));
        assert_eq!(tap_clause("flash\nlandfall — whenever a land you control enters, tap target creature an opponent controls."), None);
        assert_eq!(tap_clause("flash\nwhenever this creature or another creature you control enters, tap target creature an opponent controls."), Some((1, 0)));
        // "When you do" is part of the spell; an ability in quotes belongs to another permanent.
        assert_eq!(tap_clause("create two 1/1 blue faerie creature tokens with flying. when you do, tap target creature an opponent controls."), Some((1, 0)));
        assert_eq!(tap_clause("flash\nenchant creature\nenchanted creature has \"whenever this creature attacks, tap target creature defending player controls.\""), None);
    }

    #[test]
    fn a_tap_goes_to_the_creature_that_would_attack() {
        // The 6/4 is tapped already: the tap takes the 3/3 out of the attack.
        let mut e = position("  battlefield A: \"Craw Wurm\" tapped, \"Hill Giant\"\n  battlefield B: 2 \"Island\"\n  hand B: \"Floodpits Drowner\"\n  start turn 1 A precombat_main");
        play_turn(&mut e, &|_, _| None);
        assert_eq!(count(e.state(), B, "Floodpits Drowner"), 1);
        assert_eq!(e.state().player(B).life, 20);
    }

    #[test]
    fn a_tap_on_entering_with_a_name_of_its_own_is_cast_before_attackers() {
        // "Wasp's Sting — When The Wondrous Wasp enters, tap up to one target creature": the 6/4 never attacks.
        let mut e = position("  battlefield A: \"Craw Wurm\"\n  battlefield B: 2 \"Island\"\n  hand B: \"The Wondrous Wasp\"\n  start turn 1 A precombat_main");
        play_turn(&mut e, &|_, _| None);
        assert_eq!(count(e.state(), B, "The Wondrous Wasp"), 1);
        assert_eq!(e.state().player(B).life, 20);
    }

    #[test]
    fn an_activated_tap_goes_to_the_creature_that_would_attack() {
        // "{W}, {T}: Tap target creature." The 6/4 is tapped already, so the tap goes to the 3/3.
        let mut e = position("  battlefield A: \"Craw Wurm\" tapped, \"Hill Giant\"\n  battlefield B: \"Plains\", \"Blinding Mage\"\n  start turn 1 A precombat_main");
        play_turn(&mut e, &|s, d| {
            // The policy has no rule for using this ability (the lookahead may try it): it is forced here, and the target is the policy's.
            let tap = |c: &Choice| matches!(c, Choice::Activate { ability, .. } if matches!(s.pool.ability(*ability), AbilityDef::Activated(a) if !a.is_mana_ability()));
            (d.player == B && s.step == Step::BeginningOfCombat && s.stack.is_empty() && matches!(d.kind, DecisionKind::PriorityAction)).then(|| d.options.iter().position(tap).and_then(|i| u32::try_from(i).ok())).flatten()
        });
        assert_eq!(e.state().player(B).life, 20);
    }

    #[test]
    fn only_the_tap_of_a_card_follows_the_tap_rule() {
        // Three damage kills the 2/2 and the tap takes the 6/4 out of the attack.
        let mut e = position("  battlefield A: \"Craw Wurm\", \"Grizzly Bears\"\n  battlefield B: \"Island\", \"Mountain\"\n  hand B: \"Vibrant Outburst\"\n  start turn 1 A precombat_main");
        play_turn(&mut e, &|_, _| None);
        assert_eq!(count(e.state(), A, "Grizzly Bears"), 0);
        assert_eq!(e.state().player(B).life, 20);
    }

    #[test]
    fn card_selection_takes_a_land_when_short() {
        // Three lands, none in hand, a seven-drop to cast: Stock Up finds the land.
        let mut e = position(
            "  battlefield A: 3 \"Island\"\n  hand A: \"Stock Up\", \"Jeskai Revelation\"\n  library A: \"Sear\", \"Spell Snare\", \"Island\", \"No More Lies\", \"Fire Magic\", 10 \"Plains\"\n  start turn 1 A precombat_main",
        );
        play_turn(&mut e, &|_, _| None);
        let state = e.state();
        let in_hand = state.player(A).hand.iter().filter(|id| state.name_of(**id) == "Island").count();
        assert_eq!(count(state, A, "Island") + in_hand, 4);
    }

    /// The position after turn 1 with the fast policy in both seats.
    fn turn_1(setup: &str) -> Engine {
        let mut e = position(&format!("{setup}\n  start turn 1 A precombat_main"));
        play_turn(&mut e, &|_, _| None);
        e
    }

    #[test]
    fn a_blink_goes_to_a_creature_that_gains_by_entering_again() {
        // Read as removal, Daydream was never cast.
        let e = turn_1("  battlefield A: 3 \"Plains\", \"Grizzly Bears\", \"Llanowar Visionary\"\n  hand A: \"Cloudshift\"\n  library A: 10 \"Forest\"");
        assert_eq!(e.state().player(A).library.len(), 9, "the Visionary drew a card");
        // Nothing to gain: a vanilla creature, or the other side's.
        let e = turn_1("  battlefield A: \"Plains\", \"Grizzly Bears\"\n  battlefield B: \"Llanowar Visionary\"\n  hand A: \"Daydream\"");
        assert_eq!(e.state().player(A).hand.len(), 1);
    }

    #[test]
    fn an_aura_that_removes_is_cast_for_what_it_removes() {
        // Its own target is the creature it goes on, not what it exiles.
        let e = turn_1("  battlefield A: 2 \"Plains\", \"Grizzly Bears\"\n  battlefield B: \"Colossal Dreadmaw\"\n  hand A: \"Sheltered by Ghosts\"");
        assert_eq!(count(e.state(), A, "Sheltered by Ghosts"), 1);
        assert_eq!(count(e.state(), B, "Colossal Dreadmaw"), 0);
        // Not into an empty board.
        let e = turn_1("  battlefield A: 2 \"Plains\", \"Grizzly Bears\"\n  battlefield B: \"Forest\"\n  hand A: \"Sheltered by Ghosts\"");
        assert_eq!(e.state().player(A).hand.len(), 1);
    }

    #[test]
    fn an_edict_is_worth_the_creature_they_would_give_up() {
        for card in ["Strategic Betrayal", "Diabolic Edict"] {
            let e = turn_1(&format!("  battlefield A: 2 \"Swamp\"\n  battlefield B: \"Colossal Dreadmaw\"\n  hand A: \"{card}\""));
            assert_eq!(count(e.state(), B, "Colossal Dreadmaw"), 0, "{card}");
            // With nothing to give up it stays in hand.
            let e = turn_1(&format!("  battlefield A: 2 \"Swamp\"\n  battlefield B: \"Forest\"\n  hand A: \"{card}\""));
            assert_eq!(e.state().player(A).hand.len(), 1, "{card}");
        }
        // Beside a 1/1 the Dreadmaw stays home safe, unless the text asks
        // for the biggest.
        let e = position("  battlefield B: \"Colossal Dreadmaw\", \"Eager Cadet\"");
        let state = e.state();
        let worth = |name: &str| state.permanents_of(B).find(|id| state.name_of(*id) == name).map(|id| eval::permanent_value(state, id)).expect("in play");
        let harm = |name: &str| best_harm(state, A, &[], pf::of(&state.pool, state.pool.lookup(name).expect("card in pool")));
        assert!(worth("Eager Cadet") < worth("Colossal Dreadmaw"));
        assert_eq!(harm("Strategic Betrayal"), worth("Eager Cadet"));
        assert_eq!(harm("Extract a Confession"), worth("Eager Cadet"));
        assert_eq!(harm("Consume"), worth("Colossal Dreadmaw"));
    }

    #[test]
    fn a_draw_spell_that_counts_the_graveyard_is_a_draw_spell() {
        let e = turn_1("  battlefield A: 2 \"Island\"\n  hand A: \"Flow State\"\n  library A: 10 \"Island\"");
        assert_eq!(e.state().player(A).library.len(), 9);
    }

    #[test]
    fn a_modal_spell_is_cast_for_its_best_mode() {
        // Theorix Charm: a counterspell, a removal spell or a card.
        let charm = |theirs: &str| turn_1(&format!("  battlefield A: \"Island\", \"Swamp\"\n  battlefield B: {theirs}\n  hand A: \"Theorix Charm\"\n  library A: 10 \"Island\""));
        let e = charm("\"Grizzly Bears\"");
        assert_eq!(count(e.state(), B, "Grizzly Bears"), 0);
        // On their turn: at a sorcery, not at a creature spell.
        let answers = |spell: &str, lands: &str| {
            let mut e = position(&format!(
                "  battlefield A: 6 \"{lands}\"\n  battlefield B: \"Island\", \"Swamp\"\n  hand A: \"{spell}\"\n  hand B: \"Theorix Charm\"\n  library A: 10 \"{lands}\"\n  library B: 10 \"Island\"\n  start turn 1 A precombat_main"
            ));
            let countered = Cell::new(false);
            play_turn(&mut e, &|s, d| {
                if d.player == B && timing(s, B) == Timing::Respond && matches!(d.kind, DecisionKind::PriorityAction) {
                    let c = Policy::new().choose(s, d);
                    countered.set(countered.get() || matches!(d.options[c as usize], Choice::Cast(_)));
                }
                // Their mana is spent: nothing left to pay with.
                None
            });
            countered.get()
        };
        assert!(!answers("Craw Wurm", "Forest"));
        assert!(answers("Opportunity", "Island"));
    }

    #[test]
    fn a_lent_flashback_goes_to_the_spell_there_is_mana_for() {
        let setup = |lands: u32| format!("  battlefield A: {lands} \"Volcanic Island\"\n  hand A: \"Flashback\"\n  graveyard A: \"Divination\", \"Opportunity\"\n  library A: 20 \"Island\"");
        let e = turn_1(&setup(4));
        assert_eq!(e.state().player(A).library.len(), 18, "Divination again");
        // Not without the mana for it.
        let e = turn_1(&setup(3));
        assert_eq!(e.state().player(A).hand.len(), 1);
    }

    #[test]
    fn a_counterspell_that_reaches_triggers_saves_a_creature() {
        let setup = |creature: &str| {
            let mut e = position(&format!("  battlefield A: 4 \"Swamp\"\n  battlefield B: 2 \"Island\", \"Colossal Dreadmaw\"\n  hand A: \"{creature}\"\n  hand B: \"Spider-Sense\"\n  start turn 1 A precombat_main"));
            play_turn(&mut e, &|_, _| None);
            (count(e.state(), B, "Colossal Dreadmaw"), e.state().player(B).hand.len())
        };
        assert_eq!(setup("Ravenous Chupacabra"), (1, 0));
    }

    #[test]
    fn a_hand_is_thrown_away_only_for_more_cards() {
        let hand = |others: &str| {
            let e = turn_1(&format!("  battlefield A: 2 \"Mountain\"\n  hand A: \"Hearth Elemental\"{others}\n  library A: 10 \"Mountain\""));
            e.state().player(A).library.len()
        };
        assert_eq!(hand(""), 8, "nothing to lose");
        assert_eq!(hand(", 3 \"Craw Wurm\""), 10);
    }

    #[test]
    fn a_discard_after_a_draw_sees_the_cards_drawn() {
        // Three lands on the table, a Dreadmaw in hand and three lands
        // drawn: by the hand from before the draw a land was short and
        // the Dreadmaw went.
        let model = crate::strat::shipped();
        for cards in [None, model] {
            let mut e = position("  battlefield A: 3 \"Island\"\n  hand A: \"Catalog\", \"Wind Drake\"\n  library A: 20 \"Island\"\n  battlefield B: \"Forest\"\n  start turn 1 A precombat_main");
            let cast = Cell::new(false);
            play_turn(&mut e, &|s, d| {
                if d.player == A && matches!(d.kind, DecisionKind::Discard) {
                    let (settled, asked) = cards::after_draw(s, d).expect("two cards on offer are new");
                    assert_eq!(settled.player(A).hand.len(), 3);
                    assert_eq!(settled.player(A).library.len(), 18);
                    assert!(asked.options.iter().all(|c| matches!(c, Choice::Discard { card, .. } if settled.player(A).hand.contains(card))));
                    return Some(Policy { cards, ..Policy::new() }.choose(s, d));
                }
                if d.player == A { cast_first(d, &cast) } else { None }
            });
            assert!(cast.get());
            let bin: Vec<&str> = e.state().player(A).graveyard.iter().map(|id| e.state().name_of(*id)).collect();
            assert!(bin.contains(&"Island") && !bin.contains(&"Wind Drake"), "{bin:?}");
        }
    }

    #[test]
    fn a_fight_is_picked_that_our_creature_wins() {
        let fight = |mine: &str, theirs: &str| turn_1(&format!("  battlefield A: \"Forest\", {mine}\n  battlefield B: {theirs}\n  hand A: \"Meltstrider's Resolve\""));
        // Not a 1/1 into a 6/6, and nothing to fight in an enchantment.
        for theirs in ["\"Colossal Dreadmaw\"", "\"Sapling Nursery\""] {
            let e = fight("\"Elvish Mystic\"", theirs);
            assert_eq!(count(e.state(), A, "Elvish Mystic"), 1, "{theirs}");
            assert_eq!(e.state().player(A).hand.len(), 1, "{theirs}");
        }
        // The 6/6 fights, not the 1/1 beside it, and takes the 2/2.
        let e = fight("\"Elvish Mystic\", \"Colossal Dreadmaw\"", "\"Grizzly Bears\"");
        assert_eq!((count(e.state(), A, "Elvish Mystic"), count(e.state(), A, "Colossal Dreadmaw"), count(e.state(), B, "Grizzly Bears")), (1, 1, 0));
    }

    #[test]
    fn a_lent_flashback_leaves_the_mana_to_use_it() {
        // Three lands: one for Flashback, two for Flow State, not three
        // for Stock Up.
        let e = turn_1("  battlefield A: 3 \"Volcanic Island\"\n  hand A: \"Flashback\"\n  graveyard A: \"Flow State\", \"Stock Up\"\n  library A: 20 \"Island\"");
        let state = e.state();
        assert_eq!(state.player(A).exile.iter().filter(|id| state.name_of(**id) == "Flow State").count(), 1);
        // Nor on a blue spell with red lands.
        let e = turn_1("  battlefield A: 4 \"Mountain\"\n  hand A: \"Flashback\"\n  graveyard A: \"Divination\"\n  library A: 20 \"Mountain\"");
        assert_eq!(e.state().player(A).hand.len(), 1);
    }

    #[test]
    fn a_modal_spell_is_used_for_the_mode_it_was_cast_for() {
        // Cast to save the Dreadmaw from Murder, it saves the Dreadmaw.
        let e = turn_1("  battlefield A: 3 \"Swamp\"\n  battlefield B: 2 \"Forest\", \"Colossal Dreadmaw\"\n  hand A: \"Murder\"\n  hand B: \"Defend the Rider\"");
        assert_eq!((count(e.state(), B, "Colossal Dreadmaw"), e.state().player(B).hand.len()), (1, 0));
        // And it is not spent on a 1/1 on its own turn.
        let e = turn_1("  battlefield A: 2 \"Forest\", \"Colossal Dreadmaw\"\n  hand A: \"Defend the Rider\"");
        assert_eq!(e.state().player(A).hand.len(), 1);
        // A charm with nothing to answer on its own turn waits.
        let e = turn_1("  battlefield A: \"Island\", \"Swamp\"\n  hand A: \"Theorix Charm\"\n  library A: 10 \"Island\"");
        assert_eq!(e.state().player(A).hand.len(), 1);
    }

    #[test]
    fn a_blink_keeps_the_attack_and_the_aura() {
        // The flier attacks first and is blinked after combat.
        let e = turn_1("  battlefield A: \"Plains\", \"Cloudkin Seer\"\n  hand A: \"Daydream\"\n  library A: 10 \"Island\"");
        assert_eq!((e.state().player(B).life, e.state().player(A).hand.len()), (18, 0));
        // Sheltered by Ghosts would fall off and give the Dreadmaw back.
        let e = turn_1("  battlefield A: 3 \"Plains\", \"Llanowar Visionary\"\n  battlefield B: \"Colossal Dreadmaw\"\n  hand A: \"Sheltered by Ghosts\", \"Daydream\"\n  library A: 10 \"Wind Drake\"");
        assert_eq!((count(e.state(), A, "Sheltered by Ghosts"), count(e.state(), B, "Colossal Dreadmaw")), (1, 0));
    }

    #[test]
    fn a_discard_of_the_cards_drawn_keeps_the_rest_of_the_hand() {
        // Casting of Bones on the Bears, then Murder on them: "draw three
        // cards, then discard one of them".
        let mut e = position("  battlefield A: 6 \"Swamp\"\n  hand A: \"Casting of Bones\", \"Murder\", \"Craw Wurm\"\n  battlefield B: \"Grizzly Bears\"\n  library A: 10 \"Forest\"\n  start turn 1 A precombat_main");
        let asked = Cell::new(false);
        play_turn(&mut e, &|s, d| {
            if d.player == A && matches!(d.kind, DecisionKind::Discard) {
                let (settled, q) = cards::after_draw(s, d).expect("the cards on offer are new");
                asked.set(true);
                assert_eq!((q.options.len(), settled.player(A).hand.len()), (3, 4));
                assert!(settled.player(A).hand.iter().any(|id| settled.name_of(*id) == "Craw Wurm"));
            }
            if d.player == A && s.stack.is_empty() && matches!(d.kind, DecisionKind::PriorityAction) {
                let cast = |name: &str| d.options.iter().position(|c| matches!(c, Choice::Cast(id) if s.name_of(*id) == name));
                return cast("Casting of Bones").or_else(|| cast("Murder")).and_then(|i| u32::try_from(i).ok());
            }
            None
        });
        assert!(asked.get());
    }
}
