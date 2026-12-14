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
