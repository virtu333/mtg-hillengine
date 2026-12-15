//! Fit the position model (`value`) to self-play.
//!
//! Every pair of decks, mirrors included, plays a number of games. The
//! position at the first decision of each turn is kept with whether the
//! player on turn went on to win. A tenth of the games are held back to
//! check the fit. Part of the games are played with sideboard cards
//! swapped in at random, so that cards from the sideboard get weights
//! too. Nothing but game results goes in: no outside matchup data.

use std::sync::Arc;

use antikythera_core::card::{CardPool, CardRef};
use antikythera_core::decision::StepResult;
use antikythera_core::engine::Engine;
use antikythera_core::engine::GameConfig;
use antikythera_core::state::GameResult;
use rayon::prelude::*;

use crate::pilot;
use crate::study::{DeckIn, MAX_DECISIONS};
use crate::value::{self, Sample};

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The main deck with a random handful of sideboard cards swapped in for
/// nonland cards.
fn boarded(pool: &CardPool, deck: &DeckIn, seed: u64) -> Vec<CardRef> {
    let mut main = deck.md.main.clone();
    let mut side = deck.md.sideboard.clone();
    let mut rng = seed;
    let mut next = |n: usize| {
        rng = mix(rng);
        (rng % n.max(1) as u64) as usize
    };
    let swaps = next(side.len().min(8) + 1);
    for _ in 0..swaps {
        if side.is_empty() {
            break;
        }
        let spells: Vec<usize> = (0..main.len()).filter(|i| !pool.get(main[*i]).is_land()).collect();
        if spells.is_empty() {
            break;
        }
        let out = spells[next(spells.len())];
        main[out] = side.swap_remove(next(side.len()));
    }
    main
}

/// One game; the positions it went through, labelled once it is over.
fn game(pool: &Arc<CardPool>, decks: [&DeckIn; 2], pilot: &str, seed: u64, board: bool) -> Vec<Sample> {
    let lists = if board {
        vec![boarded(pool, decks[0], mix(seed ^ 0xa5)), boarded(pool, decks[1], mix(seed ^ 0x5a))]
    } else {
        vec![decks[0].md.main.clone(), decks[1].md.main.clone()]
    };
    let config = GameConfig { decks: lists, starting_life: 20, seed, logging: false, ..GameConfig::default() };
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut engine = Engine::new(pool.clone(), &config);
        let mut agents = [pilot::by_name(pilot, mix(seed ^ 1)).expect("pilot checked"), pilot::by_name(pilot, mix(seed ^ 2)).expect("pilot checked")];
        let mut seen: Vec<(u8, Sample)> = Vec::new();
        let mut last_turn = 0u32;
        let mut steps = 0u32;
        let winner = loop {
            let d = match engine.current() {
                StepResult::Over(GameResult::Win { winner }) => break Some(winner.0),
                StepResult::Over(GameResult::Draw) => break None,
                StepResult::Decision(d) => d.clone(),
            };
            if steps >= MAX_DECISIONS {
                break None;
            }
            steps += 1;
            let state = engine.state();
            if state.turn_number != last_turn && state.turn_number >= 1 {
                last_turn = state.turn_number;
                seen.push((state.active_player.0, value::sample(state)));
            }
            let c = agents[d.player.index()].choose_in(&engine, &d);
            if engine.step(c).is_err() {
                break None;
            }
        };
        let Some(w) = winner else { return Vec::new() };
        seen.into_iter()
            .map(|(active, mut s)| {
                s.won = active == w;
                s
            })
            .collect()
    }));
    run.unwrap_or_default()
}

pub struct Options<'a> {
    pub pilot: &'a str,
    pub games: u32,
    pub seed: u64,
    pub l2: f32,
    pub epochs: u32,
    pub min_seen: u32,
    /// Share of games played with sideboard cards swapped in, in percent.
    pub boarded: u32,
}

/// Play, fit, and return the weights as text with a line of results.
pub fn run(pool: &Arc<CardPool>, decks: &[DeckIn], o: &Options) -> (String, String) {
    let mut jobs: Vec<(usize, usize, u32)> = Vec::new();
    for i in 0..decks.len() {
        for j in i..decks.len() {
            for g in 0..o.games {
                jobs.push((i, j, g));
            }
        }
    }
    let games: Vec<(bool, Vec<Sample>)> = jobs
        .par_iter()
        .map(|(i, j, g)| {
            let seed = mix(o.seed ^ ((*i as u64) << 40) ^ ((*j as u64) << 20) ^ u64::from(*g));
            // Seats swap from game to game, so neither deck is always seat 0.
            let pair = if g % 2 == 0 { [&decks[*i], &decks[*j]] } else { [&decks[*j], &decks[*i]] };
            let board = mix(seed ^ 7) % 100 < u64::from(o.boarded);
            // One game in ten is held back, chosen by the seed so that the
            // held-back games have either deck in either seat.
            (mix(seed ^ 0x4845_4c44).is_multiple_of(10), game(pool, pair, o.pilot, seed, board))
        })
        .collect();
    let played = games.iter().filter(|(_, s)| !s.is_empty()).count();
    let mut train = Vec::new();
    let mut held = Vec::new();
    for (hold, samples) in games {
        if hold { held.extend(samples) } else { train.extend(samples) }
    }
    let dim = value::SCALARS + pool.len() * value::ZONES;
    let fit = value::fit(&train, &held, dim, o.l2, o.epochs, o.seed);
    let summary = format!(
        "{} decks, {} games each pairing ({played} finished), pilot {}, {}% with sideboard cards; {} positions fitted, {} held back: log loss {:.4} (always guessing the average: {:.4}), right side picked {:.1}%",
        decks.len(),
        o.games,
        o.pilot,
        o.boarded,
        train.len(),
        held.len(),
        fit.held_loss,
        fit.base_loss,
        fit.held_accuracy * 100.0
    );
    let header = format!(
        "hillsim position model, fitted by `hillsim value-fit` to self-play (see sim/README.md).\n{summary}\nseed {}, l2 {}, epochs {}, a card needs {} sightings\nColumns: s, feature, weight | c, zone, card, weight, sightings | g, zone, kind, mana value, fallback weight",
        o.seed, o.l2, o.epochs, o.min_seen
    );
    (value::write(&fit, pool, o.min_seen, &header), summary)
}

// ----- positions for the strategic model -----

pub struct DumpOptions<'a> {
    pub pilot: &'a str,
    /// Games per pair of decks (mirrors included).
    pub games: u32,
    pub seed: u64,
    /// Percent of a player's own main-phase decisions taken at random:
    /// the games then go through positions the pilot would not choose,
    /// which is what a model has to tell apart.
    pub explore: u32,
}

/// Columns of a dumped row before the inputs: game, the deck of the
/// player on turn, the other deck, turn, whether the player on turn won.
pub const DUMP_HEAD: usize = 5;

/// One game for the strategic model: a row at the start of each turn.
fn dump_game(pool: &Arc<CardPool>, decks: [&DeckIn; 2], ids: [usize; 2], o: &DumpOptions, game: u32, seed: u64) -> Vec<f32> {
    use antikythera_core::decision::{Choice, DecisionKind};
    use antikythera_core::turn::Step;
    let config = GameConfig { decks: vec![decks[0].md.main.clone(), decks[1].md.main.clone()], starting_life: 20, seed, logging: false, ..GameConfig::default() };
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut engine = Engine::new(pool.clone(), &config);
        let mut agents = [pilot::by_name(o.pilot, mix(seed ^ 1)).expect("pilot checked"), pilot::by_name(o.pilot, mix(seed ^ 2)).expect("pilot checked")];
        let mut rows: Vec<(u8, u32, [f32; crate::strat::N])> = Vec::new();
        let mut last_turn = 0u32;
        let mut steps = 0u32;
        let mut rng = mix(seed ^ 0xe7);
        let winner = loop {
            let d = match engine.current() {
                StepResult::Over(GameResult::Win { winner }) => break Some(winner.0),
                StepResult::Over(GameResult::Draw) => break None,
                StepResult::Decision(d) => d.clone(),
            };
            if steps >= MAX_DECISIONS {
                break None;
            }
            steps += 1;
            let state = engine.state();
            if state.turn_number != last_turn && state.turn_number >= 1 {
                last_turn = state.turn_number;
                rows.push((state.active_player.0, state.turn_number, crate::strat::features(state, state.active_player)));
            }
            let own_main = d.kind == DecisionKind::PriorityAction && state.active_player == d.player && state.stack.is_empty() && matches!(state.step, Step::PrecombatMain | Step::PostcombatMain);
            rng = mix(rng);
            let c = if own_main && rng % 100 < u64::from(o.explore) {
                // Anything but a bare mana ability.
                let open: Vec<usize> = (0..d.options.len())
                    .filter(|i| !matches!(&d.options[*i], Choice::Activate { ability, .. } if matches!(state.pool.ability(*ability), antikythera_core::card::AbilityDef::Activated(a) if a.is_mana_ability())))
                    .collect();
                rng = mix(rng);
                open.get((rng % open.len().max(1) as u64) as usize).and_then(|i| u32::try_from(*i).ok()).unwrap_or(0)
            } else {
                agents[d.player.index()].choose_in(&engine, &d)
            };
            if engine.step(c).is_err() {
                break None;
            }
        };
        let Some(w) = winner else { return Vec::new() };
        let mut out = Vec::with_capacity(rows.len() * (DUMP_HEAD + crate::strat::N));
        for (active, turn, f) in rows {
            let a = usize::from(active);
            out.extend([game as f32, ids[a] as f32, ids[1 - a] as f32, turn as f32, f32::from(u8::from(active == w))]);
            out.extend(f);
        }
        out
    }));
    run.unwrap_or_default()
}

/// Play every pair of decks and return the rows (`DUMP_HEAD` columns and
/// the inputs, as f32) with a line saying what was played.
pub fn dump(pool: &Arc<CardPool>, decks: &[DeckIn], o: &DumpOptions) -> (Vec<f32>, String) {
    let mut jobs: Vec<(usize, usize, u32)> = Vec::new();
    for i in 0..decks.len() {
        for j in i..decks.len() {
            for g in 0..o.games {
                jobs.push((i, j, g));
            }
        }
    }
    let games: Vec<Vec<f32>> = jobs
        .par_iter()
        .enumerate()
        .map(|(n, (i, j, g))| {
            let seed = mix(o.seed ^ ((*i as u64) << 40) ^ ((*j as u64) << 20) ^ u64::from(*g));
            // Seats swap from game to game.
            let (a, b) = if g % 2 == 0 { (*i, *j) } else { (*j, *i) };
            // The game's number carries the run's seed so that runs can be put together.
            let id = (o.seed % 512) as u32 * 32768 + (n as u32 % 32768);
            dump_game(pool, [&decks[a], &decks[b]], [a, b], o, id, seed)
        })
        .collect();
    let width = DUMP_HEAD + crate::strat::N;
    let played = games.iter().filter(|g| !g.is_empty()).count();
    let rows: Vec<f32> = games.into_iter().flatten().collect();
    let summary = format!("{} decks, {} games each pairing ({played} finished), pilot {}, {}% of own main-phase decisions at random, seed {}; {} positions of {} columns", decks.len(), o.games, o.pilot, o.explore, o.seed, rows.len() / width, width);
    (rows, summary)
}
