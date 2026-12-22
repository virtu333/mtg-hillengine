//! Diagnostics for pilots: watch one game as text, or count what each
//! deck's cards did over many games.
//!
//! `hillsim trace A.txt B.txt --seed N` prints a single game 1 (main
//! decks) turn by turn, with both hands and every choice a pilot made
//! among real alternatives. `hillsim usage A.txt B.txt --games N` plays
//! N games and prints, for each deck, how often each card was drawn,
//! cast and left in hand, how much of its mana the deck spent, and how
//! games ended. Neither is a result: they are for finding out why a
//! pilot plays a deck badly.

use std::collections::BTreeMap;
use std::sync::Arc;

use antikythera_agents::Agent;
use antikythera_core::card::{CardPool, CardRef};
use antikythera_core::decision::{Choice, DecisionKind, StepResult};
use antikythera_core::engine::{Engine, GameConfig};
use antikythera_core::event::Event;
use antikythera_core::event_text;
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::{GameResult, GameState};
use antikythera_core::turn::Step;
use rayon::prelude::*;

use crate::pilot;
use crate::search;
use crate::study::{DeckIn, MAX_DECISIONS};

fn permanent(state: &GameState, id: ObjId) -> String {
    let o = &state.objects[id];
    let mut s = state.name_of(id).to_string();
    if let Some(c) = state.characteristics(id)
        && c.is_creature() {
            s.push_str(&format!(" {}/{}", c.power, c.toughness));
            if o.damage > 0 {
                s.push_str(&format!(" ({} dmg)", o.damage));
            }
        }
    for (k, n) in &o.counters {
        s.push_str(&format!(" [{n} {k:?}]"));
    }
    if o.tapped {
        s.push_str(" (T)");
    }
    s
}

fn names(state: &GameState, ids: &[ObjId]) -> String {
    let mut m: BTreeMap<&str, u32> = BTreeMap::new();
    for id in ids {
        *m.entry(state.name_of(*id)).or_default() += 1;
    }
    m.iter().map(|(n, k)| if *k > 1 { format!("{k} {n}") } else { (*n).to_string() }).collect::<Vec<_>>().join(", ")
}

pub(crate) fn board(state: &GameState, labels: [&str; 2]) {
    for p in [PlayerId(0), PlayerId(1)] {
        let ps = state.player(p);
        let (lands, others): (Vec<ObjId>, Vec<ObjId>) =
            state.permanents_of(p).partition(|id| state.characteristics(*id).is_some_and(|c| c.is_land() && !c.is_creature()));
        let untapped = lands.iter().filter(|id| !state.objects[**id].tapped).count();
        println!(
            "    {} [{}]: life {}, library {}, graveyard {}, lands {} ({} untapped): {}",
            labels[p.index()],
            p.0 + 1,
            ps.life,
            ps.library.len(),
            ps.graveyard.len(),
            lands.len(),
            untapped,
            names(state, &lands)
        );
        println!("      board: {}", others.iter().map(|id| permanent(state, *id)).collect::<Vec<_>>().join("; "));
        println!("      hand:  {}", names(state, &ps.hand));
    }
}

/// Decision kinds worth a line in a trace when there was a real choice.
fn shown(kind: DecisionKind) -> bool {
    !matches!(kind, DecisionKind::OrderTriggers | DecisionKind::AssignCombatDamage { .. })
}

/// Play one game 1 with logging and print it.
///
/// `second` prints the second game of the study pair with this seed: the
/// decks swap seats and each keeps its pilot's seed, as in `study::game_row`.
pub fn trace(pool: &Arc<CardPool>, decks: [&DeckIn; 2], pilots: [&str; 2], seed: u64, second: bool, on_play: Option<usize>, verbose: bool) {
    let mut agent_seeds = [seed.wrapping_mul(31).wrapping_add(1), seed.wrapping_mul(31).wrapping_add(2)];
    let (decks, pilots) = if second {
        agent_seeds.swap(0, 1);
        ([decks[1], decks[0]], [pilots[1], pilots[0]])
    } else {
        (decks, pilots)
    };
    let config = GameConfig {
        decks: vec![decks[0].md.main.clone(), decks[1].md.main.clone()],
        starting_life: 20,
        seed,
        logging: true,
        starting_player: on_play.map(|s| PlayerId(u8::from(s == 1))),
        sideboards: vec![decks[0].md.sideboard.clone(), decks[1].md.sideboard.clone()],
    };
    let labels = [decks[0].name.as_str(), decks[1].name.as_str()];
    let mut engine = Engine::new(pool.clone(), &config);
    let mut agents: [Box<dyn Agent>; 2] = [
        pilot::by_name(pilots[0], agent_seeds[0]).expect("pilot checked"),
        pilot::by_name(pilots[1], agent_seeds[1]).expect("pilot checked"),
    ];
    println!("P1 = {} ({}), P2 = {} ({}), seed {seed}", labels[0], pilots[0], labels[1], pilots[1]);
    let mut from = 0usize;
    let mut steps = 0u32;
    let result = loop {
        let state = engine.state();
        for e in &state.log[from..] {
            match e {
                Event::TurnBegin { turn, player } => {
                    println!("\n=== Turn {turn}: P{} ({}) ===", player.0 + 1, labels[player.index()]);
                    board(state, labels);
                }
                Event::StepBegin { step } => {
                    if verbose || matches!(step, Step::DeclareAttackers | Step::End) {
                        println!("  [{step:?}]");
                    }
                }
                Event::Pass { .. } | Event::TappedForMana { .. } | Event::Tapped { .. } | Event::Untapped { .. } if !verbose => {}
                Event::Triggered { .. } | Event::Targeted { .. } | Event::PlayerTargeted { .. } if !verbose => {}
                e => {
                    // Seen from nobody's side: P1 and P2, hidden cards hidden.
                    if let Some(t) = event_text::describe(state, e, PlayerId(9)) {
                        println!("  {t}");
                    }
                }
            }
        }
        from = state.log.len();
        let d = match engine.current() {
            StepResult::Over(r) => break Some(*r),
            StepResult::Decision(d) => d.clone(),
        };
        if steps >= MAX_DECISIONS {
            break None;
        }
        steps += 1;
        let c = agents[d.player.index()].choose_in(&engine, &d);
        if verbose && d.options.len() == 1 {
            println!("    P{} {:?}: only {}", d.player.0 + 1, kind_name(d.kind), d.describe_option(0, engine.state()));
        }
        if d.options.len() > 1 && shown(d.kind) {
            let chosen = d.describe_option(c as usize, engine.state());
            let quiet = matches!(d.kind, DecisionKind::PriorityAction) && d.options[c as usize] == Choice::Pass;
            if verbose || !quiet {
                println!("    P{} {:?}: {} (of {})", d.player.0 + 1, kind_name(d.kind), chosen, d.options.len());
            } else if !engine.state().stack.is_empty() || d.options.len() > 1 {
                // A pass with other options: say what was declined.
                let others: Vec<String> = d
                    .describe_options(engine.state())
                    .into_iter()
                    .enumerate()
                    .filter(|(i, s)| *i != c as usize && !s.contains(": Add "))
                    .map(|(_, s)| s.chars().take(60).collect())
                    .collect();
                if !others.is_empty() {
                    println!("    P{} passes at {:?} (could: {})", d.player.0 + 1, engine.state().step, others.join(" | "));
                }
            }
        }
        if let Err(e) = engine.step(c) {
            println!("illegal choice: {e}");
            break None;
        }
    };
    println!();
    board(engine.state(), labels);
    match result {
        Some(GameResult::Win { winner }) => println!("\nP{} ({}) wins on turn {}.", winner.0 + 1, labels[winner.index()], engine.state().turn_number),
        Some(GameResult::Draw) => println!("\nDraw."),
        None => println!("\nNo result."),
    }
}

fn kind_name(k: DecisionKind) -> String {
    let s = format!("{k:?}");
    s.split([' ', '{', '(']).next().unwrap_or("").to_string()
}

#[derive(Default, Clone)]
struct CardUse {
    /// Times the card was in the opening hand or drawn.
    seen: u32,
    cast: u32,
    /// Sum of the turn numbers (the player's own turn count) it was cast on.
    cast_turn_sum: u32,
    /// Cast on the opponent's turn.
    cast_off_turn: u32,
    played_land: u32,
    /// Abilities of it activated (mana abilities excluded by the engine).
    activated: u32,
    /// In hand when the game ended.
    stuck: u32,
    countered: u32,
    /// Games with a copy in the opening hand (the hand kept, after
    /// mulligans), and how many of those the deck won.
    opened: u32,
    opened_wins: u32,
}

#[derive(Default, Clone)]
struct DeckUse {
    games: u32,
    wins: u32,
    turns: u64,
    cards: BTreeMap<String, CardUse>,
    /// Lands on the battlefield at the start of own turns, summed, and
    /// mana from lands spent, summed (tapped-for-mana events on own turn).
    land_turns: u64,
    mana_tapped_own: u64,
    mana_tapped_opp: u64,
    attacks: u64,
    blocks: u64,
    mulligans: u32,
    /// Damage dealt to the opponent: combat and other.
    combat_damage: u64,
    other_damage: u64,
    spells_countered_by_me: u32,
    /// How games were lost.
    lost_by: BTreeMap<String, u32>,
    hand_at_end: u64,
}

fn merge(a: &mut DeckUse, b: &DeckUse) {
    a.games += b.games;
    a.wins += b.wins;
    a.turns += b.turns;
    a.land_turns += b.land_turns;
    a.mana_tapped_own += b.mana_tapped_own;
    a.mana_tapped_opp += b.mana_tapped_opp;
    a.attacks += b.attacks;
    a.blocks += b.blocks;
    a.mulligans += b.mulligans;
    a.combat_damage += b.combat_damage;
    a.other_damage += b.other_damage;
    a.spells_countered_by_me += b.spells_countered_by_me;
    a.hand_at_end += b.hand_at_end;
    for (k, v) in &b.lost_by {
        *a.lost_by.entry(k.clone()).or_default() += v;
    }
    for (k, v) in &b.cards {
        let c = a.cards.entry(k.clone()).or_default();
        c.seen += v.seen;
        c.cast += v.cast;
        c.cast_turn_sum += v.cast_turn_sum;
        c.cast_off_turn += v.cast_off_turn;
        c.played_land += v.played_land;
        c.activated += v.activated;
        c.stuck += v.stuck;
        c.countered += v.countered;
        c.opened += v.opened;
        c.opened_wins += v.opened_wins;
    }
}

/// One game, counted for both seats.
fn usage_game(pool: &Arc<CardPool>, decks: [&DeckIn; 2], pilots: [&str; 2], seed: u64, on_play: usize) -> Option<[DeckUse; 2]> {
    let config = GameConfig {
        decks: vec![decks[0].md.main.clone(), decks[1].md.main.clone()],
        starting_life: 20,
        seed,
        logging: true,
        starting_player: Some(PlayerId(u8::from(on_play == 1))),
        sideboards: vec![decks[0].md.sideboard.clone(), decks[1].md.sideboard.clone()],
    };
    let mut engine = Engine::new(pool.clone(), &config);
    let mut agents: [Box<dyn Agent>; 2] = [
        pilot::by_name(pilots[0], seed.wrapping_mul(31).wrapping_add(1)).expect("pilot checked"),
        pilot::by_name(pilots[1], seed.wrapping_mul(31).wrapping_add(2)).expect("pilot checked"),
    ];
    let mut steps = 0u32;
    // The hands kept: what each player holds at the first decision after
    // the mulligans.
    let mut kept: Option<[Vec<String>; 2]> = None;
    let result = loop {
        let d = match engine.current() {
            StepResult::Over(r) => break *r,
            StepResult::Decision(d) => d.clone(),
        };
        if steps >= MAX_DECISIONS {
            return None;
        }
        steps += 1;
        if kept.is_none() && !matches!(d.kind, DecisionKind::Mulligan | DecisionKind::Bottom) {
            let s = engine.state();
            kept = Some([0, 1].map(|i| s.players[i].hand.iter().map(|id| s.name_of(*id).to_string()).collect()));
        }
        let c = agents[d.player.index()].choose_in(&engine, &d);
        engine.step(c).ok()?;
    };
    let state = engine.state();
    let mut out = [DeckUse::default(), DeckUse::default()];
    for (i, u) in out.iter_mut().enumerate() {
        u.games = 1;
        u.turns = u64::from(state.turn_number);
        u.wins = u32::from(matches!(result, GameResult::Win { winner } if winner.index() == i));
        if let Some(kept) = &kept {
            let names: std::collections::BTreeSet<&String> = kept[i].iter().collect();
            for name in names {
                let c = u.cards.entry(name.clone()).or_default();
                c.opened = 1;
                c.opened_wins = u.wins;
            }
        }
        u.mulligans = u32::from(state.players[i].mulligans_taken);
        u.hand_at_end = state.players[i].hand.len() as u64;
        for id in &state.players[i].hand {
            u.cards.entry(state.name_of(*id).to_string()).or_default().stuck += 1;
        }
        // Seen: every card of the deck no longer in the library (drawn,
        // milled or searched for).
        for r in &decks[i].md.main {
            u.cards.entry(pool.get(*r).name.clone()).or_default().seen += 1;
        }
        for id in &state.players[i].library {
            if let Some(c) = u.cards.get_mut(state.name_of(*id)) {
                c.seen = c.seen.saturating_sub(1);
            }
        }
    }
    let mut active = PlayerId(0);
    let mut own_turn = [0u32; 2];
    let name = |def: antikythera_core::card::CardRef| pool.get(def).name.clone();
    // Opening hands: the first seven (less mulligans) are not Draw events,
    // so count hand cards at the first turn from zone changes instead.
    for e in &state.log {
        match e {
            Event::TurnBegin { player, .. } => {
                active = *player;
                own_turn[player.index()] += 1;
            }
            Event::Cast { player, def, .. } => {
                let c = out[player.index()].cards.entry(name(*def)).or_default();
                c.cast += 1;
                c.cast_turn_sum += own_turn[player.index()];
                if *player != active {
                    c.cast_off_turn += 1;
                }
            }
            Event::LandPlayed { player, land, .. } => {
                out[player.index()].cards.entry(state.name_of_or_lki(*land).to_string()).or_default().played_land += 1;
            }
            Event::Activated { source, def, .. } => {
                let who = state.objects.get(*source).map(|o| o.controller).or_else(|| state.lki.get(source).map(|l| l.object.controller));
                if let Some(p) = who {
                    out[p.index()].cards.entry(name(*def)).or_default().activated += 1;
                }
            }
            Event::Countered { def, spell } => {
                // A countered spell has usually left no trace of whose it
                // was: fall back on which deck plays the card.
                let card = name(*def);
                let owner = state.objects.get(*spell).map(|o| o.owner).or_else(|| state.lki.get(spell).map(|l| l.object.owner)).or_else(|| {
                    match (decks[0].names.contains(&card), decks[1].names.contains(&card)) {
                        (true, false) => Some(PlayerId(0)),
                        (false, true) => Some(PlayerId(1)),
                        _ => None,
                    }
                });
                if let Some(p) = owner {
                    out[p.index()].cards.entry(name(*def)).or_default().countered += 1;
                    out[1 - p.index()].spells_countered_by_me += 1;
                }
            }
            Event::TappedForMana { obj } => {
                let who = state.objects.get(*obj).map(|o| o.controller).or_else(|| state.lki.get(obj).map(|l| l.object.controller));
                if let Some(p) = who {
                    if p == active {
                        out[p.index()].mana_tapped_own += 1;
                    } else {
                        out[p.index()].mana_tapped_opp += 1;
                    }
                }
            }
            Event::Attack { .. } => out[active.index()].attacks += 1,
            Event::Block { .. } => out[1 - active.index()].blocks += 1,
            Event::Damage { target: antikythera_core::state::Target::Player(p), amount, combat, .. } => {
                let u = &mut out[1 - p.index()];
                if *combat {
                    u.combat_damage += u64::from(*amount);
                } else {
                    u.other_damage += u64::from(*amount);
                }
            }
            Event::PlayerLost { player, reason } => {
                *out[player.index()].lost_by.entry(format!("{reason:?}")).or_default() += 1;
            }
            _ => {}
        }
    }
    // Lands available: count lands at the end times own turns is too
    // rough; replay the land plays instead.
    let mut lands = [0u64; 2];
    let mut active = PlayerId(0);
    for e in &state.log {
        match e {
            Event::TurnBegin { player, .. } => {
                active = *player;
            }
            Event::StepBegin { step: Step::End } => out[active.index()].land_turns += lands[active.index()],
            Event::LandPlayed { player, .. } => lands[player.index()] += 1,
            _ => {}
        }
    }
    Some(out)
}

/// Play `games` game 1s (alternating who is on the play) and print each
/// deck's card usage. With `overrules`, also where each deck's lookahead
/// chose something else than its rule policy would have.
pub fn usage(pool: &Arc<CardPool>, decks: [&DeckIn; 2], pilots: [&str; 2], base_seed: u64, games: u32, overrules: bool) {
    if overrules {
        search::take_overrules();
        search::TALLY.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let all: Vec<Option<[DeckUse; 2]>> = (0..u64::from(games))
        .into_par_iter()
        .map(|i| {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| usage_game(pool, decks, pilots, base_seed + i, (i % 2) as usize)));
            r.ok().flatten()
        })
        .collect();
    let mut tot = [DeckUse::default(), DeckUse::default()];
    let mut failed = 0;
    for g in &all {
        match g {
            Some(g) => {
                merge(&mut tot[0], &g[0]);
                merge(&mut tot[1], &g[1]);
            }
            None => failed += 1,
        }
    }
    if failed > 0 {
        println!("{failed} games had no result and are left out");
    }
    for (i, u) in tot.iter().enumerate() {
        let g = f64::from(u.games.max(1));
        println!(
            "\n{} ({}): won {:.1}% of {} games; {:.1} turns; mulligans {:.2}/game; hand at end {:.1}",
            decks[i].name,
            pilots[i],
            100.0 * f64::from(u.wins) / g,
            u.games,
            u.turns as f64 / g,
            f64::from(u.mulligans) / g,
            u.hand_at_end as f64 / g
        );
        println!(
            "  attacks {:.1}/game, blocks {:.1}/game; damage to opponent {:.1} combat + {:.1} other; countered {:.2} spells/game",
            u.attacks as f64 / g,
            u.blocks as f64 / g,
            u.combat_damage as f64 / g,
            u.other_damage as f64 / g,
            f64::from(u.spells_countered_by_me) / g
        );
        println!("  lost by: {:?}", u.lost_by);
        println!(
            "  {:34} {:>6} {:>6} {:>6} {:>7} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6}",
            "card", "seen", "cast", "cast%", "avgturn", "offtrn", "land", "activ", "stuck%", "opened", "won%"
        );
        for (name, c) in &u.cards {
            if c.seen == 0 && c.cast == 0 && c.activated == 0 {
                continue;
            }
            let seen = f64::from(c.seen.max(1));
            println!(
                "  {:34} {:>6} {:>6} {:>5.0}% {:>7.1} {:>6} {:>6} {:>6} {:>5.0}% {:>6} {:>6}{}",
                name,
                c.seen,
                c.cast,
                100.0 * f64::from(c.cast) / seen,
                if c.cast > 0 { f64::from(c.cast_turn_sum) / f64::from(c.cast) } else { 0.0 },
                c.cast_off_turn,
                c.played_land,
                c.activated,
                100.0 * f64::from(c.stuck) / seen,
                c.opened,
                if c.opened > 0 { format!("{:.0}%", 100.0 * f64::from(c.opened_wins) / f64::from(c.opened)) } else { "-".to_string() },
                if c.countered > 0 { format!("  countered {}", c.countered) } else { String::new() }
            );
        }
    }
    if overrules {
        search::TALLY.store(false, std::sync::atomic::Ordering::Relaxed);
        print_overrules(&search::take_overrules(), decks);
    }
}

/// A card of a deck that is hardly ever cast (`uncast`).
pub struct Uncast {
    pub deck: String,
    pub card: String,
    pub seen: u32,
    pub cast: u32,
}

/// The nonland cards of each deck, and the other faces of its cards, that
/// `pilot` casts at most `below` percent of the times it sees them, over
/// `games` game 1s of every two decks. A copy seen is one that left the
/// library, so a card cast at the usual rate stands near 50% or more.
pub fn uncast(pool: &Arc<CardPool>, decks: &[DeckIn], pilot: &str, base_seed: u64, games: u32, below: f64) -> Vec<Uncast> {
    let pairs: Vec<(usize, usize)> = (0..decks.len()).flat_map(|i| (i + 1..decks.len()).map(move |j| (i, j))).collect();
    let played: Vec<(usize, usize, [DeckUse; 2])> = pairs
        .into_par_iter()
        .flat_map_iter(|(i, j)| (0..u64::from(games)).map(move |g| (i, j, g)))
        .filter_map(|(i, j, g)| {
            let play = || usage_game(pool, [&decks[i], &decks[j]], [pilot, pilot], base_seed + g, (g % 2) as usize);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(play)).ok().flatten().map(|u| (i, j, u))
        })
        .collect();
    let mut total: Vec<DeckUse> = vec![DeckUse::default(); decks.len()];
    for (i, j, u) in &played {
        merge(&mut total[*i], &u[0]);
        merge(&mut total[*j], &u[1]);
    }
    let mut out = Vec::new();
    for (deck, used) in decks.iter().zip(&total) {
        let mut cards = deck.main.clone();
        cards.sort_unstable_by_key(|r| r.0);
        cards.dedup();
        for r in cards {
            let def = pool.get(r);
            let seen = used.cards.get(&def.name).map_or(0, |c| c.seen);
            let faces = def.faces.iter().map(|f| pool.get(*f));
            for face in std::iter::once(def).chain(faces).filter(|d| !d.is_land()) {
                let cast = used.cards.get(&face.name).map_or(0, |c| c.cast);
                if f64::from(cast) <= below / 100.0 * f64::from(seen) {
                    let card = if face.name == def.name { def.name.clone() } else { format!("{} ({})", face.name, def.name) };
                    out.push(Uncast { deck: deck.name.clone(), card, seen, cast });
                }
            }
        }
    }
    out
}

/// Where the lookahead chose something else than the rule policy would
/// have, per deck: the pairs seen most often. A pair that comes up again
/// and again is a rule the policy lacks.
fn print_overrules(rows: &[search::Overrule], decks: [&DeckIn; 2]) {
    use std::collections::HashMap;
    // An ability reads as its whole text: keep what names it.
    let short = |text: &str| -> String {
        let t = match text.split_once(": ") {
            Some((head, _)) if head.starts_with("activate ") => head,
            _ => text,
        };
        t.chars().take(44).collect()
    };
    for (seat, deck) in decks.iter().enumerate() {
        let mine: Vec<&search::Overrule> = rows.iter().filter(|r| r.seat == seat).collect();
        let changed = mine.iter().filter(|r| !r.pick.is_empty()).count();
        println!("\n{}: the lookahead chose something else than the policy at {} of {} priority decisions it looked at", deck.name, changed, mine.len());
        if changed == 0 {
            continue;
        }
        let mut pairs: HashMap<(String, String, String), (u32, f64, u32)> = HashMap::new();
        for r in mine.iter().filter(|r| !r.pick.is_empty()) {
            let e = pairs.entry((format!("{:?}", r.when), short(&r.policy), short(&r.pick))).or_insert((0, 0.0, 0));
            e.0 += 1;
            if r.margin.is_finite() {
                e.1 += r.margin;
                e.2 += 1;
            }
        }
        let mut list: Vec<_> = pairs.into_iter().collect();
        list.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
        println!("  {:>5}  {:12} {:44}    {:44} {:>7}", "times", "when", "the policy alone", "the lookahead", "margin");
        for ((when, policy, pick), (n, sum, k)) in list.into_iter().take(25) {
            let margin = if k > 0 { format!("{:7.1}", sum / f64::from(k)) } else { "      -".to_string() };
            println!("  {n:>5}  {when:12} {policy:44} -> {pick:44} {margin}");
        }
    }
}

/// Every distinct card in `decks` (main and sideboard), one line each:
/// which decks play it, cost, types, size, and rules text.
pub fn cards(pool: &CardPool, decks: &[DeckIn]) {
    use std::collections::BTreeMap;
    // The role the skilled pilot reads each list as (`role`).
    for d in decks {
        let (role, creatures, nonland, mv) = crate::role::of_list(pool, &d.main);
        println!("{}: {} ({creatures} creatures among {nonland} nonland cards, mean mana value {mv:.1})", d.name, role.name());
    }
    println!();
    let mut seen: BTreeMap<String, (CardRef, Vec<String>)> = BTreeMap::new();
    for d in decks {
        let mut refs: Vec<CardRef> = d.main.clone();
        refs.extend(d.md.sideboard.iter().copied());
        for r in refs {
            let def = pool.get(r);
            let e = seen.entry(def.name.clone()).or_insert((r, Vec::new()));
            if !e.1.contains(&d.name) {
                e.1.push(d.name.clone());
            }
        }
    }
    for (name, (r, users)) in &seen {
        let def = pool.get(*r);
        if def.is_land() && def.supertypes.contains(antikythera_core::card::Supertype::Basic) {
            continue;
        }
        let size = match (def.power, def.toughness) {
            (Some(p), Some(t)) => format!(" {p}/{t}"),
            _ if def.loyalty > 0 => format!(" L{}", def.loyalty),
            _ => String::new(),
        };
        let faces: Vec<String> = def
            .faces
            .iter()
            .map(|f| {
                let fd = pool.get(*f);
                format!(" // {} {} [{}] {}", fd.name, fd.mana_cost, type_line(fd), fd.oracle_text.replace('\n', " / "))
            })
            .collect();
        println!(
            "{name} | {} | {}{size} | {} | {}{}",
            def.mana_cost,
            type_line(def),
            users.join(","),
            def.oracle_text.replace('\n', " / "),
            faces.join("")
        );
    }
}

fn type_line(def: &antikythera_core::card::CardDef) -> String {
    let mut out = format!("{:?}", def.types);
    if !def.subtypes.is_empty() {
        out.push_str(" - ");
        out.push_str(&def.subtypes.join(" "));
    }
    out
}

/// Timing of the pieces a lookahead is built from (a diagnostic).
pub fn bench(pool: &Arc<CardPool>, decks: [&DeckIn; 2], seed: u64) {
    use std::time::Instant;
    let config = GameConfig {
        decks: vec![decks[0].md.main.clone(), decks[1].md.main.clone()],
        starting_life: 20,
        seed,
        logging: false,
        ..GameConfig::default()
    };
    let mut engine = Engine::new(pool.clone(), &config);
    let mut agents: [Box<dyn Agent>; 2] = [pilot::by_name("pilot", 1).expect("pilot"), pilot::by_name("pilot", 2).expect("pilot")];
    let mut n = 0u32;
    loop {
        let d = match engine.current() {
            StepResult::Over(_) => break,
            StepResult::Decision(d) => d.clone(),
        };
        n += 1;
        if n.is_multiple_of(60) {
            let t = Instant::now();
            for _ in 0..2000 {
                std::hint::black_box(engine.clone());
            }
            let clone_us = t.elapsed().as_secs_f64() * 1e6 / 2000.0;
            let t = Instant::now();
            for i in 0..500 {
                let mut e = engine.clone();
                e.determinize(d.player, i);
                std::hint::black_box(&e);
            }
            let det_us = t.elapsed().as_secs_f64() * 1e6 / 500.0;
            // Rollouts of 60 decisions with the legacy pilot.
            let t = Instant::now();
            let mut steps = 0u32;
            for i in 0..200 {
                let mut e = engine.clone();
                e.determinize(d.player, i);
                let mut ag: [Box<dyn Agent>; 2] = [pilot::by_name("pilot", 1).expect("pilot"), pilot::by_name("pilot", 2).expect("pilot")];
                for _ in 0..60 {
                    let dd = match e.current() {
                        StepResult::Over(_) => break,
                        StepResult::Decision(x) => x.clone(),
                    };
                    let c = ag[dd.player.index()].choose_in(&e, &dd);
                    if e.step(c).is_err() {
                        break;
                    }
                    steps += 1;
                }
            }
            let roll_us = t.elapsed().as_secs_f64() * 1e6 / 200.0;
            println!(
                "decision {n} turn {} objects {}: clone {clone_us:.1} us, clone+determinize {det_us:.1} us, 60-decision rollout {roll_us:.0} us ({:.1} us/step)",
                engine.state().turn_number,
                engine.state().objects.len(),
                roll_us / (f64::from(steps) / 200.0)
            );
        }
        let c = agents[d.player.index()].choose_in(&engine, &d);
        if engine.step(c).is_err() {
            break;
        }
    }
}
