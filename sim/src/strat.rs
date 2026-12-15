//! The strategic model: who wins from a position, from what a player
//! would look at.
//!
//! `value` reads a position as a count of what each side has, card by
//! card. This reads it as a player does when choosing a line: how much of
//! next turn's mana the hand can use, how many turns each side needs to
//! kill, whether the answers in hand have anything to answer, what a
//! sweeper would take, who is ahead if the game goes long. It has no
//! weight for any card by name, so it can't learn that a deck wins: only
//! what a position is worth.
//!
//! The inputs are for the player whose turn is starting ("my") and the
//! other player ("their"), each on its own and not as a difference, so
//! that a weight can differ by side. The weights are fitted to self-play
//! (`hillsim strat-dump`, `analysis/fit_strat.py`) and read from a file
//! (`skilled@FILE`).
//!
//! A player's hand is read as it is. In a lookahead the other player's
//! hand is one of the deals of the hidden cards, as for `eval`.

use std::sync::OnceLock;

use antikythera_core::card::{CounterKind, Keyword};
use antikythera_core::ids::PlayerId;
use antikythera_core::state::GameState;

use crate::eval;
use crate::policy;
use crate::profile as pf;

pub const N: usize = 55;

pub const NAMES: [&str; N] = [
    "on turn",
    "hand-set evaluation",
    "my life",
    "their life",
    "my creatures' worth",
    "their creatures' worth",
    "my other permanents' worth",
    "their other permanents' worth",
    "my mana",
    "their mana",
    "my spells in hand",
    "their spells in hand",
    "my lands in hand",
    "their lands in hand",
    "my graveyard's worth",
    "their graveyard's worth",
    "share of my mana my hand can use next turn",
    "share of their mana their hand can use next turn",
    "my lands short of my hand",
    "their lands short of their hand",
    "my spare lands",
    "their spare lands",
    "share of their life my attack takes",
    "share of my life their attack takes",
    "I have lethal damage on board",
    "they have lethal damage next turn",
    "turns I am ahead in the race",
    "my evasive power",
    "their evasive power",
    "my removal with a target",
    "their removal with a target",
    "my removal without a target",
    "their removal without a target",
    "worth of what my removal kills",
    "worth of what their removal kills",
    "my sweeper against their extra creatures",
    "their sweeper against my extra creatures",
    "my counterspells",
    "their counterspell with the mana open",
    "their open mana with spells in hand",
    "my engines",
    "their engines",
    "my loyalty",
    "their loyalty",
    "my creatures a sweeper of theirs would take",
    "their creatures a sweeper of mine would take",
    "my threats kept in hand against their sweepers",
    "their threats kept in hand against my sweepers",
    "my card draw in hand",
    "their card draw in hand",
    "my edge in a long game",
    "early turn",
    "I played first",
    "my creatures",
    "their creatures",
];

/// The first line of a weights file of this model.
pub const HEADER: &str = "# hillsim strategic model";

/// What one player has, counted once.
struct Sum {
    life: i32,
    lands: u32,
    untapped: u32,
    other_mana: u32,
    creatures: u32,
    evasive: i32,
    board: f64,
    other: f64,
    engines: u32,
    loyalty: u32,
    spells: u32,
    hand_lands: u32,
    /// What each removal spell in hand deals; 0 or 99 when it does not
    /// work by damage.
    removal: Vec<u8>,
    /// Each creature: the damage that kills it (no damage does when it
    /// is indestructible) and its worth.
    targets: Vec<(Option<i32>, f64)>,
    sweepers: u32,
    counters: u32,
    draw: u32,
    threats: u32,
    top_cost: u32,
    usable: u32,
    /// Cards the other player can't see: hand and library.
    hidden: u32,
    hidden_sweepers: u32,
    hidden_top: u32,
    graveyard: f64,
}

fn sum(state: &GameState, p: PlayerId) -> Sum {
    let player = state.player(p);
    let mut s = Sum {
        life: player.life,
        lands: 0,
        untapped: 0,
        other_mana: 0,
        creatures: 0,
        evasive: 0,
        board: 0.0,
        other: 0.0,
        engines: 0,
        loyalty: 0,
        spells: 0,
        hand_lands: 0,
        removal: Vec::new(),
        targets: Vec::new(),
        sweepers: 0,
        counters: 0,
        draw: 0,
        threats: 0,
        top_cost: 0,
        usable: 0,
        hidden: 0,
        hidden_sweepers: 0,
        hidden_top: 0,
        graveyard: 0.0,
    };
    for id in state.permanents_of(p) {
        let o = &state.objects[id];
        let Some(c) = state.characteristics(id) else { continue };
        let prof = pf::of(&state.pool, o.def);
        if c.is_land() {
            s.lands += 1;
            if !o.tapped {
                s.untapped += 1;
            }
        } else {
            s.other_mana += u32::from(prof.mana);
        }
        let worth = eval::permanent_value(state, id);
        if c.is_creature() {
            s.creatures += 1;
            s.board += worth;
            let left = c.toughness() - i32::try_from(o.damage).unwrap_or(0);
            s.targets.push(((!c.has(Keyword::Indestructible)).then_some(left), worth));
            if c.has(Keyword::Flying) || c.has(Keyword::Unblockable) || c.has(Keyword::Menace) || c.has(Keyword::Trample) {
                s.evasive += c.power().max(0);
            }
        } else if !c.is_land() {
            s.other += worth;
            if c.is_planeswalker() {
                s.loyalty += o.counters(CounterKind::Loyalty);
            }
        }
        s.engines += u32::from(prof.engine);
    }
    for id in &player.hand {
        let Some(o) = state.objects.get(*id) else { continue };
        let prof = pf::of(&state.pool, o.def);
        if prof.is(pf::LAND) {
            s.hand_lands += 1;
            continue;
        }
        s.spells += 1;
        s.top_cost = s.top_cost.max(pf::cost_soon(state, p, o.def).min(8));
        if prof.is(pf::SWEEPER) {
            s.sweepers += 1;
        } else if prof.is(pf::REMOVAL) {
            s.removal.push(prof.damage);
        }
        if prof.is(pf::COUNTER) {
            s.counters += 1;
        }
        if prof.is(pf::DRAW) {
            s.draw += 1;
        }
        if prof.is(pf::CREATURE) || prof.is(pf::PLANESWALKER) {
            s.threats += 1;
        }
    }
    let next = s.lands + s.hand_lands.min(1);
    s.usable = policy::best_use(state, p, &player.hand, next);
    for id in player.hand.iter().chain(player.library.iter()) {
        let Some(o) = state.objects.get(*id) else { continue };
        let prof = pf::of(&state.pool, o.def);
        s.hidden += 1;
        if prof.is(pf::SWEEPER) {
            s.hidden_sweepers += 1;
        }
        if !prof.is(pf::LAND) && (prof.is(pf::DRAW) || prof.mv >= 5) {
            s.hidden_top += 1;
        }
    }
    s.graveyard = eval::graveyard_value(state, p, s.lands);
    s
}

fn share(part: u32, of: u32) -> f32 {
    if of == 0 { 0.0 } else { part.min(of) as f32 / of as f32 }
}

/// The inputs for `me`, the player whose turn is starting.
pub fn features(state: &GameState, me: PlayerId) -> [f32; N] {
    let op = state.opponent(me);
    let a = sum(state, me);
    let b = sum(state, op);
    let (value, (mine, theirs)) = eval::evaluate_with_threats(state, me);
    let cap = |x: u32, at: u32, over: f32| x.min(at) as f32 / over;
    let capf = |x: f64, at: f64, over: f64| (x.min(at) / over) as f32;
    let mana = |s: &Sum| (eval::mana_value(f64::from(s.lands) + 0.7 * f64::from(s.other_mana)) / 10.0) as f32;
    let next = |s: &Sum| s.lands + s.hand_lands.min(1);
    let short = |s: &Sum| if s.spells == 0 { 0.0 } else { cap(s.top_cost.saturating_sub(s.lands + s.hand_lands), 4, 4.0) };
    let spare = |s: &Sum| cap((s.lands + s.hand_lands).saturating_sub(s.top_cost.max(5)), 4, 4.0);
    let hit = |dmg: i32, life: i32| (dmg.max(0) as f32 / life.max(1) as f32).min(1.0);
    // Attacks each side needs to kill, 9 when it has no clock.
    let clock = |dmg: i32, life: i32| if dmg <= 0 { 9 } else { ((life.max(1) + dmg - 1) / dmg).min(9) };
    let my_clock = clock(mine, b.life);
    let their_clock = clock(theirs, a.life);
    // Whether removal that deals `dmg` kills a creature that `left` kills.
    // Removal that does not work by damage is taken to kill anything: the
    // card roles don't tell destroying from exiling, so an indestructible
    // creature counts as a target for it.
    let kills = |dmg: u8, left: Option<i32>| dmg == 0 || dmg == 99 || left.is_some_and(|l| i32::from(dmg) >= l);
    // Removal in `s`'s hand that kills a creature of `o`'s, no more spells
    // than creatures; and the worth of the best creature any of it kills.
    let with_target = |s: &Sum, o: &Sum| (s.removal.iter().filter(|d| o.targets.iter().any(|(left, _)| kills(**d, *left))).count() as u32).min(o.creatures);
    let prize = |s: &Sum, o: &Sum| o.targets.iter().filter(|(left, _)| s.removal.iter().any(|d| kills(*d, *left))).map(|(_, w)| *w).fold(0.0, f64::max);
    let removal = |s: &Sum| s.removal.len() as u32;
    // Creatures a sweeper takes from the other side beyond one's own.
    let sweep = |s: &Sum, o: &Sum| if s.sweepers > 0 { cap(o.creatures.saturating_sub(s.creatures), 4, 4.0) } else { 0.0 };
    // How likely the other side is to find a sweeper: its share of their
    // hidden cards, full at one in ten.
    let density = |o: &Sum| (10.0 * share(o.hidden_sweepers, o.hidden)).min(1.0);
    let exposed = |s: &Sum, o: &Sum| if o.lands >= 3 { cap(s.creatures.saturating_sub(2), 4, 4.0) * density(o) } else { 0.0 };
    let top = |s: &Sum| share(s.hidden_top, s.hidden);
    let turn = state.turn_number;
    let own_turn = turn.div_ceil(2);
    [
        1.0,
        (value / 20.0).clamp(-3.0, 3.0) as f32,
        (eval::life_value(a.life) / 10.0) as f32,
        (eval::life_value(b.life) / 10.0) as f32,
        capf(a.board, 40.0, 10.0),
        capf(b.board, 40.0, 10.0),
        capf(a.other, 30.0, 10.0),
        capf(b.other, 30.0, 10.0),
        mana(&a),
        mana(&b),
        cap(a.spells, 7, 4.0),
        cap(b.spells, 7, 4.0),
        cap(a.hand_lands, 3, 3.0),
        cap(b.hand_lands, 3, 3.0),
        capf(a.graveyard, 10.0, 5.0),
        capf(b.graveyard, 10.0, 5.0),
        share(a.usable, next(&a)),
        share(b.usable, next(&b)),
        short(&a),
        short(&b),
        spare(&a),
        spare(&b),
        hit(mine, b.life),
        hit(theirs, a.life),
        f32::from(u8::from(b.life > 0 && mine >= b.life)),
        f32::from(u8::from(a.life > 0 && theirs >= a.life)),
        ((their_clock - my_clock) as f32 / 4.0).clamp(-1.0, 1.0),
        (a.evasive.clamp(0, 12) as f32) / 8.0,
        (b.evasive.clamp(0, 12) as f32) / 8.0,
        cap(with_target(&a, &b), 3, 3.0),
        cap(with_target(&b, &a), 3, 3.0),
        cap(removal(&a) - with_target(&a, &b), 3, 3.0),
        cap(removal(&b) - with_target(&b, &a), 3, 3.0),
        capf(prize(&a, &b), 12.0, 6.0),
        capf(prize(&b, &a), 12.0, 6.0),
        sweep(&a, &b),
        sweep(&b, &a),
        cap(a.counters, 2, 2.0),
        f32::from(u8::from(b.counters > 0 && b.untapped >= 2)),
        if b.spells > 0 { cap(b.untapped, 6, 6.0) } else { 0.0 },
        cap(a.engines, 100, 50.0),
        cap(b.engines, 100, 50.0),
        cap(a.loyalty, 12, 6.0),
        cap(b.loyalty, 12, 6.0),
        exposed(&a, &b),
        exposed(&b, &a),
        cap(a.threats, 3, 3.0) * density(&b),
        cap(b.threats, 3, 3.0) * density(&a),
        cap(a.draw, 2, 2.0),
        cap(b.draw, 2, 2.0),
        4.0 * (top(&a) - top(&b)) * (turn.min(16) as f32 / 16.0),
        6u32.saturating_sub(own_turn) as f32 / 6.0,
        f32::from(u8::from(turn % 2 == 1)),
        cap(a.creatures, 8, 4.0),
        cap(b.creatures, 8, 4.0),
    ]
}

/// Fitted weights.
pub struct Model {
    w: [f32; N],
}

/// The weights shipped with hillsim, which the skilled pilot chooses
/// cards by (`cards`). The file sits with the sources so that a study's
/// id changes when the weights do (`build.rs`).
pub const SHIPPED: &str = include_str!("strat_weights.tsv");

static MODEL: OnceLock<Option<Model>> = OnceLock::new();

/// The shipped model, read once per process. None when the shipped file
/// holds no weights.
pub fn shipped() -> Option<&'static Model> {
    MODEL
        .get_or_init(|| {
            if SHIPPED.lines().all(|l| l.starts_with('#') || l.trim().is_empty()) {
                return None;
            }
            match Model::parse(SHIPPED) {
                Ok(m) => Some(m),
                Err(e) => {
                    eprintln!("hillsim: {e}; cards are chosen by the rules");
                    None
                }
            }
        })
        .as_ref()
}

impl Model {
    /// Read `name<TAB>weight` lines; every input must be there once.
    pub fn parse(text: &str) -> Result<Model, String> {
        let mut w = [0.0f32; N];
        let mut seen = [false; N];
        for (n, line) in text.lines().enumerate() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let bad = || format!("strategic weights line {}: {line}", n + 1);
            let (name, weight) = line.split_once('\t').ok_or_else(bad)?;
            let i = NAMES.iter().position(|x| *x == name).ok_or_else(bad)?;
            if seen[i] {
                return Err(bad());
            }
            w[i] = weight.trim().parse().map_err(|_| bad())?;
            seen[i] = true;
        }
        match seen.iter().position(|s| !s) {
            Some(i) => Err(format!("strategic weights: no weight for \"{}\"", NAMES[i])),
            None => Ok(Model { w }),
        }
    }

    /// The chance that `me` wins from here, as the model sees it.
    pub fn win_probability(&self, state: &GameState, me: PlayerId) -> f64 {
        let on_turn = state.active_player;
        let logit: f32 = features(state, on_turn).iter().zip(&self.w).map(|(x, w)| x * w).sum();
        let p = 1.0 / (1.0 + f64::from(-logit).exp());
        if on_turn == me { p } else { 1.0 - p }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn position(setup: &str) -> antikythera_core::engine::Engine {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let text = format!("scenario \"s\" {{\n{setup}\n  run_to turn 1\n}}\n");
        let sc = antikythera_scenario::parse(&text).expect("parses");
        antikythera_scenario::start_engine(&pool, &sc[0]).expect("engine starts")
    }

    fn get(f: &[f32; N], name: &str) -> f32 {
        f[NAMES.iter().position(|n| *n == name).unwrap_or_else(|| panic!("no input {name}"))]
    }

    #[test]
    fn names_are_distinct_and_weights_read_back() {
        for (i, a) in NAMES.iter().enumerate() {
            assert!(!NAMES[..i].contains(a), "{a} twice");
        }
        let text: String = std::iter::once(format!("{HEADER}\n")).chain(NAMES.iter().enumerate().map(|(i, n)| format!("{n}\t{}\n", i as f32 * 0.5))).collect();
        let m = Model::parse(&text).expect("reads");
        assert_eq!(m.w[4], 2.0);
        assert!(Model::parse(&text.replace("my life\t", "my lief\t")).is_err());
        assert!(Model::parse(&text.lines().take(10).collect::<Vec<_>>().join("\n")).is_err());
    }

    /// The shipped file is empty or has a weight for every input, so a
    /// changed input list can't ship with weights fitted to the old one.
    #[test]
    fn shipped_weights_read() {
        if SHIPPED.lines().any(|l| !l.starts_with('#') && !l.trim().is_empty()) {
            assert_eq!(SHIPPED.lines().next().map(str::trim), Some(HEADER));
            Model::parse(SHIPPED).expect("the shipped weights read");
        }
    }

    /// The inputs say what a player would: a sweeper in hand against
    /// three creatures, removal with nothing to kill, a hand the lands
    /// can't use, a race.
    #[test]
    fn inputs_read_the_position() {
        let e = position(
            "  life A 6\n  battlefield A: 4 \"Plains\"\n  hand A: \"Day of Judgment\", \"Murder\", \"Murder\", \"Colossal Dreadmaw\"\n  library A: 20 \"Plains\", 4 \"Day of Judgment\", 16 \"Murder\"\n  battlefield B: 3 \"Grizzly Bears\", 3 \"Forest\"\n  hand B: \"Grizzly Bears\", \"Giant Growth\"\n  library B: 20 \"Forest\", 20 \"Grizzly Bears\"\n  start turn 9 A precombat_main",
        );
        let f = features(e.state(), PlayerId(0));
        assert_eq!(get(&f, "my sweeper against their extra creatures"), 0.75);
        assert_eq!(get(&f, "their sweeper against my extra creatures"), 0.0);
        assert_eq!(get(&f, "my removal with a target"), 2.0 / 3.0);
        assert_eq!(get(&f, "my removal without a target"), 0.0);
        assert!(get(&f, "worth of what my removal kills") > 0.0);
        assert_eq!(get(&f, "worth of what their removal kills"), 0.0);
        // Three Bears attack into no blockers: six damage a turn at 6 life.
        assert_eq!(get(&f, "they have lethal damage next turn"), 1.0);
        assert_eq!(get(&f, "share of my life their attack takes"), 1.0);
        assert!(get(&f, "turns I am ahead in the race") < 0.0);
        // Four lands cast Day of Judgment exactly; the Dreadmaw is two lands away.
        assert_eq!(get(&f, "share of my mana my hand can use next turn"), 1.0);
        assert_eq!(get(&f, "my lands short of my hand"), 0.5);
        // Their three creatures past two are exposed to the sweepers in my deck.
        assert!(get(&f, "their creatures a sweeper of mine would take") > 0.2);
        assert_eq!(get(&f, "my creatures a sweeper of theirs would take"), 0.0);
        // The same position from the other side swaps the pairs.
        let g = features(e.state(), PlayerId(1));
        assert_eq!(get(&g, "their sweeper against my extra creatures"), 0.75);
        assert_eq!(get(&g, "my creatures"), get(&f, "their creatures"));
    }

    /// Removal that works by damage has a target only when the damage
    /// kills something.
    #[test]
    fn burn_needs_a_creature_it_kills() {
        let against = |creature: &str| {
            let e = position(&format!(
                "  battlefield A: 2 \"Mountain\"\n  hand A: \"Shock\", \"Murder\"\n  library A: 20 \"Mountain\"\n  battlefield B: \"{creature}\"\n  library B: 20 \"Forest\"\n  start turn 9 A precombat_main"
            ));
            features(e.state(), PlayerId(0))
        };
        let small = against("Grizzly Bears");
        let big = against("Colossal Dreadmaw");
        // One creature: one spell has it as a target, the other is spare.
        assert_eq!(get(&small, "my removal with a target"), 1.0 / 3.0);
        assert_eq!(get(&big, "my removal with a target"), 1.0 / 3.0);
        assert!(get(&big, "worth of what my removal kills") > get(&small, "worth of what my removal kills"));
        let shock_only = |creature: &str| {
            let e = position(&format!(
                "  battlefield A: 2 \"Mountain\"\n  hand A: \"Shock\"\n  library A: 20 \"Mountain\"\n  battlefield B: \"{creature}\"\n  library B: 20 \"Forest\"\n  start turn 9 A precombat_main"
            ));
            features(e.state(), PlayerId(0))
        };
        assert_eq!(get(&shock_only("Grizzly Bears"), "my removal with a target"), 1.0 / 3.0);
        assert_eq!(get(&shock_only("Colossal Dreadmaw"), "my removal with a target"), 0.0);
        assert_eq!(get(&shock_only("Colossal Dreadmaw"), "my removal without a target"), 1.0 / 3.0);
        assert_eq!(get(&shock_only("Colossal Dreadmaw"), "worth of what my removal kills"), 0.0);
    }
}
