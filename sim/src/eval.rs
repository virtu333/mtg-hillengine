//! How good a position is for one player, as a number.
//!
//! The lookahead plays a few turns ahead and then has to stop somewhere:
//! this is the score it reads there. It adds up what each side has (life,
//! permanents, cards in hand, mana, what the graveyard still offers), then
//! looks one attack ahead for lethal damage. The units are arbitrary; a
//! card in hand is about 2, a 2/2 on the battlefield about 4.5, a win 1000.
//!
//! Nothing here knows a card by name except the common tokens. A
//! permanent is worth its size and keywords, blended with what it cost,
//! which stands in for abilities the numbers don't show.

use antikythera_core::card::{CardRef, CounterKind, Keyword};
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::{Characteristics, GameObject, GameState, ObjKind};

use crate::profile;

pub const WIN: f64 = 1000.0;

/// Worth of a life total: each point matters more the fewer are left.
pub fn life_value(life: i32) -> f64 {
    if life <= 0 {
        return -50.0;
    }
    10.0 * (1.0 + f64::from(life) / 3.0).ln()
}

/// Worth of the mana a player has developed: lands, plus other permanents
/// that make mana at a discount.
pub(crate) fn mana_value(sources: f64) -> f64 {
    const TABLE: [f64; 9] = [0.0, 3.0, 6.0, 8.8, 11.3, 13.3, 14.8, 15.8, 16.5];
    let n = sources.max(0.0);
    let i = n.floor() as usize;
    if i >= TABLE.len() - 1 {
        return TABLE[TABLE.len() - 1] + 0.4 * (n - (TABLE.len() - 1) as f64);
    }
    TABLE[i] + (TABLE[i + 1] - TABLE[i]) * (n - i as f64)
}

/// Worth of a creature on the battlefield from its current size and
/// keywords.
pub fn creature_stats_value(c: &Characteristics) -> f64 {
    // Past 12 a point of power or toughness adds little: a 128/128 is not
    // worth ten 12/12s, and no board may outweigh losing the game.
    let soft = |x: i32| {
        let x = f64::from(x.max(0));
        if x <= 12.0 { x } else { 12.0 + 4.0 * (1.0 + (x - 12.0) / 4.0).ln() }
    };
    let p = soft(c.power());
    let t = soft(c.toughness());
    let mut v = 0.8 + 1.2 * p + 0.6 * t;
    if c.has(Keyword::Flying) {
        v += 0.5 + 0.25 * p;
    }
    if c.has(Keyword::Deathtouch) {
        v += 1.2;
    }
    if c.has(Keyword::Lifelink) {
        v += 0.3 * p;
    }
    if c.has(Keyword::DoubleStrike) {
        v += 0.8 * p;
    } else if c.has(Keyword::FirstStrike) {
        v += 0.4 + 0.15 * p;
    }
    if c.has(Keyword::Trample) {
        v += 0.1 * p;
    }
    if c.has(Keyword::Menace) {
        v += 0.15 * p;
    }
    if c.has(Keyword::Vigilance) {
        v += 0.3;
    }
    if c.has(Keyword::Hexproof) {
        v += 0.6;
    }
    if c.has(Keyword::Indestructible) {
        v += 2.0;
    }
    if c.has(Keyword::Reach) {
        v += 0.2;
    }
    if c.has(Keyword::Defender) || c.has(Keyword::CantAttack) {
        v -= 0.9 * p;
    }
    if c.has(Keyword::CantBlock) {
        v -= 0.4 * t;
    }
    v
}

/// Worth of a card for what it cost: a stand-in for everything about it
/// the evaluation can't read.
fn cost_value(mv: u32) -> f64 {
    1.0 + 1.5 * f64::from(mv.min(7))
}

fn token_value(name: &str) -> f64 {
    match name {
        "Treasure" => 1.1,
        "Clue" | "Lander" => 1.2,
        "Map" | "Mutagen" => 0.8,
        "Food" => 0.5,
        _ => 1.0,
    }
}

/// Worth of a permanent to its controller.
pub fn permanent_value(state: &GameState, id: ObjId) -> f64 {
    let Some(o) = state.objects.get(id) else { return 0.0 };
    let Some(c) = state.characteristics(id) else { return 0.0 };
    permanent_value_of(state, o, &c)
}

fn permanent_value_of(state: &GameState, o: &GameObject, c: &Characteristics) -> f64 {
    let token = o.kind == ObjKind::Token;
    let mv = if token { 0 } else { state.pool.get(o.card).mana_cost.mana_value() };
    if c.is_creature() {
        let stats = creature_stats_value(c);
        // An engine is worth more than its size: it has to be answered.
        let engine = 0.1 * f64::from(profile::of(&state.pool, o.def).engine);
        if token { stats } else { 0.7 * stats + 0.3 * cost_value(mv) + engine }
    } else if c.is_land() {
        0.0
    } else if c.is_planeswalker() {
        3.0 + 1.2 * f64::from(mv.min(7)) + 0.6 * f64::from(o.counters(CounterKind::Loyalty))
    } else if token {
        token_value(&state.pool.get(o.def).name)
    } else {
        // An enchantment or artifact that pays again and again is an
        // engine too.
        1.0 + 1.3 * f64::from(mv.min(6)) + 0.1 * f64::from(profile::of(&state.pool, o.def).engine)
    }
}

/// Worth of a permanent as its card reads, before it is on the
/// battlefield.
pub fn printed_value(state: &GameState, def: CardRef) -> f64 {
    let card = state.pool.get(def);
    let mv = card.mana_cost.mana_value();
    if card.is_creature() {
        0.7 * creature_stats_value(&state.printed(def)) + 0.3 * cost_value(mv) + 0.1 * f64::from(profile::of(&state.pool, def).engine)
    } else if card.is_land() {
        0.0
    } else if card.loyalty > 0 {
        3.0 + 1.2 * f64::from(mv.min(7)) + 0.6 * f64::from(card.loyalty)
    } else {
        1.0 + 1.3 * f64::from(mv.min(6)) + 0.1 * f64::from(profile::of(&state.pool, def).engine)
    }
}

/// Worth of a hand to its owner, who has `lands` on the battlefield. A
/// land is worth most while the hand's costliest spell still needs it; a
/// spell is worth more the more it costs, less the further it is from
/// castable.
fn hand_value(state: &GameState, me: PlayerId, hand: &[ObjId], lands: u32) -> f64 {
    let cost = |id: ObjId, def: &antikythera_core::card::CardDef| state.objects.get(id).map_or(def.mana_cost.mana_value(), |o| profile::cost_soon(state, me, o.def));
    let mut hand_lands = 0u32;
    let mut top = 4u32;
    for id in hand {
        if let Some(def) = state.def_of(*id) {
            if def.is_land() {
                hand_lands += 1;
            } else {
                top = top.max(cost(*id, def).min(7));
            }
        }
    }
    let reach = lands + hand_lands.min(2) + 1;
    let mut total = 0.0;
    let mut land_i = 0u32;
    for (i, id) in hand.iter().enumerate() {
        let Some(def) = state.def_of(*id) else { continue };
        let v = if def.is_land() {
            land_i += 1;
            if lands + land_i <= top { 2.2 } else { 0.6 }
        } else {
            let mv = def.mana_cost.mana_value();
            let late = cost(*id, def).saturating_sub(reach).min(6);
            (1.5 + 0.3 * f64::from(mv.min(6))) * 0.8f64.powi(late as i32)
        };
        total += if i < 7 { v } else { 0.5 * v };
    }
    total
}

/// Worth of the graveyards to a player with `lands` on the battlefield.
/// A card its own text lets them use again (flashback, harmonize) counts
/// about half a card in hand, less the further its cost is off. And while
/// they hold a card that brings creature cards back, copies them or
/// recasts spells, the best card in the graveyard that it can take is
/// worth a third of what it would be on the battlefield or in hand, less
/// the further the card that digs is from castable. A graveyard is not
/// hidden, so both sides are read alike.
pub(crate) fn graveyard_value(state: &GameState, me: PlayerId, lands: u32) -> f64 {
    let player = state.player(me);
    let mut total = 0.0;
    for id in &player.graveyard {
        let Some(o) = state.objects.get(*id) else { continue };
        let again = profile::of(&state.pool, o.def).again;
        if again > 0 {
            let cost = u32::from(again - 1);
            let late = cost.saturating_sub(lands + 1).min(6);
            total += 0.5 * (1.5 + 0.3 * f64::from(cost.min(6))) * 0.8f64.powi(late as i32);
        }
    }
    // A digger in hand, or one on the battlefield that digs again and
    // again: what it takes, the most mana value it takes, and how near
    // it is.
    let mut diggers: Vec<(u8, u8, f64)> = Vec::new();
    for id in &player.hand {
        if let Some(o) = state.objects.get(*id) {
            let p = profile::of(&state.pool, o.def);
            if p.digs != 0 {
                let late = profile::cost_soon(state, me, o.def).saturating_sub(lands + 1).min(6);
                diggers.push((p.digs, p.dig_cap, 0.8f64.powi(late as i32)));
            }
        }
    }
    for id in state.permanents_of(me) {
        let p = profile::of(&state.pool, state.objects[id].def);
        if p.digs & profile::DIG_REPEATS != 0 {
            diggers.push((p.digs, p.dig_cap, 1.0));
        }
    }
    let theirs = &state.player(state.opponent(me)).graveyard;
    let mut creature = 0.0f64;
    let mut spell = 0.0f64;
    for (digs, cap, near) in diggers {
        // Each digger reaches its own graveyards and its own sizes.
        let cards = || {
            player
                .graveyard
                .iter()
                .chain(theirs.iter().filter(|_| digs & profile::DIG_ANY != 0))
                .filter_map(|id| state.objects.get(*id))
                .filter(|o| cap == 0 || state.pool.get(o.def).mana_cost.mana_value() <= u32::from(cap))
        };
        if digs & profile::DIG_CREATURE != 0 {
            let best = cards().filter(|o| state.pool.get(o.def).is_creature()).map(|o| printed_value(state, o.def)).fold(0.0, f64::max);
            creature = creature.max(near * best);
        }
        if digs & profile::DIG_SPELL != 0 {
            let best = cards()
                .map(|o| state.pool.get(o.def))
                .filter(|d| d.is_instant() || d.is_sorcery())
                .map(|d| 1.5 + 0.3 * f64::from(d.mana_cost.mana_value().min(6)))
                .fold(0.0, f64::max);
            spell = spell.max(near * best);
        }
    }
    total + 0.35 * (creature + spell)
}

/// One side's creatures as an attack or a defence sees them.
#[derive(Clone, Copy)]
struct Fighter {
    power: i32,
    flying: bool,
    /// Flying or reach.
    stops_fliers: bool,
    unblockable: bool,
    menace: bool,
    attacks: bool,
    blocks: bool,
}

struct Side {
    total: f64,
    life: i32,
    fighters: Vec<Fighter>,
}

fn side(state: &GameState, p: PlayerId) -> Side {
    let player = state.player(p);
    let mut board = 0.0;
    let mut lands = 0u32;
    let mut other_mana = 0u32;
    let mut fighters = Vec::new();
    for id in state.permanents_of(p) {
        let o = &state.objects[id];
        let Some(c) = state.characteristics(id) else { continue };
        if c.is_land() {
            lands += 1;
            if c.is_creature() {
                board += 0.5;
            }
        } else if o.kind == ObjKind::Token && state.pool.get(o.def).name == "Treasure" {
            other_mana += 1;
        } else {
            // A permanent that taps for two counts twice.
            other_mana += u32::from(profile::of(&state.pool, o.def).mana);
        }
        board += permanent_value_of(state, o, &c);
        if c.is_creature() {
            fighters.push(Fighter {
                power: c.power().max(0),
                flying: c.has(Keyword::Flying),
                stops_fliers: c.has(Keyword::Flying) || c.has(Keyword::Reach),
                unblockable: c.has(Keyword::Unblockable),
                menace: c.has(Keyword::Menace),
                attacks: !c.has(Keyword::Defender) && !c.has(Keyword::CantAttack),
                blocks: !o.tapped && !c.has(Keyword::CantBlock),
            });
        }
    }
    let hand = hand_value(state, p, &player.hand, lands);
    let mana = mana_value(f64::from(lands) + 0.7 * f64::from(other_mana));
    let library = if player.library.len() <= 2 { -6.0 } else { 0.0 };
    let yard = graveyard_value(state, p, lands);
    Side {
        total: life_value(player.life) + board + hand + mana + library + yard,
        life: player.life,
        fighters,
    }
}

/// Damage `attackers` get through `blockers` in one attack if the
/// defender blocks the biggest attackers it can. `tapped_block` counts
/// tapped creatures as blockers too (they will have untapped by then).
fn unblocked(attackers: &[Fighter], blockers: &[Fighter], tapped_block: bool) -> i32 {
    let mut air = 0u32;
    let mut ground = 0u32;
    for b in blockers {
        if b.blocks || tapped_block {
            if b.stops_fliers { air += 1 } else { ground += 1 }
        }
    }
    let mut atk: Vec<&Fighter> = attackers.iter().filter(|a| a.attacks && a.power > 0).collect();
    atk.sort_by_key(|a| -a.power);
    let mut through = 0;
    for a in atk {
        let need = if a.menace { 2 } else { 1 };
        let blocked = if a.unblockable {
            false
        } else if a.flying {
            if air >= need {
                air -= need;
                true
            } else {
                false
            }
        } else if ground >= need {
            ground -= need;
            true
        } else if ground + air >= need {
            air -= need - ground;
            ground = 0;
            true
        } else {
            false
        };
        if !blocked {
            through += a.power;
        }
    }
    through
}

/// The position from `me`'s side. Meant for the start of `me`'s turn (the
/// lookahead's horizon), where `me` attacks next.
pub fn evaluate(state: &GameState, me: PlayerId) -> f64 {
    evaluate_with_threats(state, me).0
}

/// `evaluate`, and with it the damage `me` threatens with one attack into
/// the opponent's untapped blockers and the damage the opponent threatens
/// back once everything of theirs has untapped. The models read all
/// three, and the two sides are costly to read twice.
pub fn evaluate_with_threats(state: &GameState, me: PlayerId) -> (f64, (i32, i32)) {
    let opp = state.opponent(me);
    let a = side(state, me);
    let b = side(state, opp);
    let mut v = a.total - b.total;
    let mine = unblocked(&a.fighters, &b.fighters, false);
    let theirs = unblocked(&b.fighters, &a.fighters, true);
    if b.life > 0 && mine >= b.life {
        v += 12.0;
    }
    if a.life > 0 && theirs >= a.life {
        v -= 8.0;
    }
    let pressure = |dmg: i32, life: i32| (f64::from(dmg) / f64::from(life.max(1))).min(1.0);
    v += 3.0 * pressure(mine, b.life) - 3.0 * pressure(theirs, a.life);
    // A game still going is never as good as a win or as bad as a loss.
    (v.clamp(-0.9 * WIN, 0.9 * WIN), (mine, theirs))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use antikythera_core::engine::Engine;

    use super::*;

    /// The position a scenario's setup lines describe.
    fn position(setup: &str) -> Engine {
        // One pool for every position of the tests: building it is slow.
        static POOL: std::sync::LazyLock<Arc<antikythera_core::card::CardPool>> = std::sync::LazyLock::new(|| Arc::new(antikythera_dsl::builtin_pool()));
        let pool = Arc::clone(&POOL);
        let text = format!("scenario \"eval\" {{\n{setup}\n  run_to turn 1 end\n}}\n");
        let sc = antikythera_scenario::parse(&text).expect("scenario parses");
        antikythera_scenario::start_engine(&pool, &sc[0]).expect("engine starts")
    }

    const A: PlayerId = PlayerId(0);

    #[test]
    fn an_enchantment_that_pays_again_and_again_is_worth_more_than_its_cost() {
        // Sapling Nursery makes a 3/4 with every land. A plain permanent of
        // its cost is worth 1 + 1.3 a mana, counted up to six.
        let e = position("  battlefield A: \"Sapling Nursery\"");
        let state = e.state();
        let id = state.permanents_of(A).next().expect("the enchantment");
        let plain = 1.0 + 1.3 * 6.0;
        assert!(permanent_value(state, id) > plain);
        assert!(printed_value(state, state.objects[id].def) > plain);
    }

    #[test]
    fn a_mana_rock_counts_for_what_one_tap_makes() {
        // Two artifacts of the same cost: one taps for one mana, the other for two.
        let one = position("  battlefield A: \"Manalith\"");
        let two = position("  battlefield A: \"Worn Powerstone\"");
        let gain = side(two.state(), A).total - side(one.state(), A).total;
        assert!((gain - (mana_value(1.4) - mana_value(0.7))).abs() < 1e-9, "{gain}");
    }

    #[test]
    fn a_graveyard_is_worth_what_can_still_be_used_from_it() {
        let total = |setup: &str| side(position(setup).state(), A).total;
        let lands = "  battlefield A: 3 \"Plains\"";
        // A sorcery with flashback against one without: half of what a
        // card in hand of the flashback's cost is worth.
        let again = total(&format!("{lands}\n  graveyard A: \"Practiced Offense\"")) - total(&format!("{lands}\n  graveyard A: \"Divination\""));
        assert!((again - 0.5 * (1.5 + 0.3 * 2.0)).abs() < 1e-9, "{again}");
        // Out of reach it is worth less: Wild Ride's harmonize costs five.
        let near = total("  battlefield A: 5 \"Mountain\"\n  graveyard A: \"Wild Ride\"") - total("  battlefield A: 5 \"Mountain\"");
        let far = total("  battlefield A: \"Mountain\"\n  graveyard A: \"Wild Ride\"") - total("  battlefield A: \"Mountain\"");
        assert!(near > far && far > 0.0, "{near} {far}");

        // A big creature in the graveyard counts once a card in hand can
        // copy it, from either graveyard, and not otherwise.
        let six = "  battlefield A: 6 \"Swamp\"\n";
        let with = |hand: &str, yard: &str| total(&format!("{six}  hand A: \"{hand}\"\n  graveyard {yard}: \"Craw Wurm\"")) - total(&format!("{six}  hand A: \"{hand}\""));
        let mine = with("Superior Spider-Man", "A");
        assert!(mine > 2.0, "{mine}");
        assert!((with("Superior Spider-Man", "B") - mine).abs() < 1e-9);
        assert!(with("Hill Giant", "A").abs() < 1e-9);
        // Overlord of the Balemurk returns only its controller's own.
        assert!(with("Overlord of the Balemurk", "A") > 2.0);
        assert!(with("Overlord of the Balemurk", "B").abs() < 1e-9);
        // A spell to recast, for a card that recasts spells.
        let spell = total("  battlefield A: \"Island\"\n  hand A: \"Flashback\"\n  graveyard A: \"Divination\"") - total("  battlefield A: \"Island\"\n  hand A: \"Flashback\"");
        assert!((spell - 0.35 * (1.5 + 0.3 * 3.0)).abs() < 1e-9, "{spell}");

        // Each card that digs reaches its own graveyards: the Overlord
        // takes creatures from its controller's, Mnemonic Deluge spells
        // from either, and neither a creature from the other side's.
        let both = "  battlefield A: 6 \"Swamp\"\n  hand A: \"Overlord of the Balemurk\", \"Mnemonic Deluge\"";
        let gain = |yard: &str| total(&format!("{both}\n  graveyard {yard}")) - total(both);
        assert!(gain("B: \"Craw Wurm\"").abs() < 1e-9);
        assert!(gain("B: \"Divination\"") > 0.0);
        // On the battlefield a card counts while it can dig again: the
        // Overlord with every attack, Superior Spider-Man only as he enters.
        let board = |card: &str| total(&format!("  battlefield A: \"{card}\"\n  graveyard A: \"Craw Wurm\"")) - total(&format!("  battlefield A: \"{card}\""));
        assert!(board("Overlord of the Balemurk") > 2.0);
        assert!(board("Superior Spider-Man").abs() < 1e-9);
        // Two cards that dig count the best of what either takes, once.
        let two = total(&format!("{six}  hand A: 2 \"Superior Spider-Man\"\n  graveyard A: \"Craw Wurm\"")) - total(&format!("{six}  hand A: 2 \"Superior Spider-Man\""));
        assert!((two - mine).abs() < 1e-9, "{two} {mine}");
        // A limit in mana value: Lively Dirge returns four mana of
        // creatures, so a Craw Wurm is beyond it.
        let dirge = |card: &str| total(&format!("{six}  hand A: \"Lively Dirge\"\n  graveyard A: \"{card}\"")) - total(&format!("{six}  hand A: \"Lively Dirge\""));
        assert!(dirge("Craw Wurm").abs() < 1e-9);
        assert!(dirge("Hill Giant") > 0.0);
        // The card that digs counts for less while it is far from castable.
        let reach = |lands: &str| total(&format!("{lands}  hand A: \"Superior Spider-Man\"\n  graveyard A: \"Craw Wurm\"")) - total(&format!("{lands}  hand A: \"Superior Spider-Man\""));
        let (near, far) = (reach("  battlefield A: 4 \"Island\"\n"), reach(""));
        assert!(near > far && far > 0.0, "{near} {far}");
    }
}
