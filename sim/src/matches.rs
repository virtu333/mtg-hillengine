//! Best-of-three studies on the fork's match crate.
//!
//! Each seed is played as two matches between the same seats, one with
//! deck A on the play in game 1 and one with deck B, so game-1 play and
//! draw are balanced exactly. After game 1 the loser chooses, and the
//! pilots always choose to play. Nobody sideboards yet: no guide is wired
//! in, so post-board games are main-deck games.
//!
//! The unit is the match. A match is unresolved if any game hit the
//! decision cap (the match crate counts that as a drawn game; the spec
//! says it never is) or the match was aborted by an engine or pilot
//! fault.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

use antikythera_agents::Agent;
use antikythera_agents::seat::Controller;
use antikythera_core::card::CardPool;
use antikythera_match::{GameEnd, MatchConfig, MatchEnd, MatchRecord, MatchView, Pilot, play_match};
use rayon::prelude::*;
use sha2::{Digest, Sha256};

use crate::pilot;
use crate::stats::{Interval, mean_interval};
use crate::study::{Control, DeckMeta, End3, GameRow, MAX_DECISIONS, Record3, Side, Study, Unresolved, study_id};
use crate::trust::Trust;

/// Pairs replayed to check the results repeat: a tenth, at most this many.
const REPLAY_PAIRS: usize = 20;

struct MatchPilot {
    name: String,
    agent: Box<dyn Agent>,
}

impl MatchPilot {
    fn new(name: &str) -> MatchPilot {
        MatchPilot { name: name.to_string(), agent: pilot::by_name(name, 0).expect("pilot checked") }
    }
}

impl Pilot for MatchPilot {
    fn name(&self) -> String {
        self.name.clone()
    }
    fn start_game(&mut self, _view: &MatchView<'_>, seed: u64) {
        self.agent = pilot::by_name(&self.name, seed).expect("pilot checked");
    }
    fn seat(&mut self) -> &mut dyn Controller {
        &mut self.agent
    }
}

fn config(seed: u64, game1_on_play: Option<usize>) -> MatchConfig {
    MatchConfig {
        seed,
        best_of: 3,
        max_games: 5,
        game1_on_play,
        max_decisions: MAX_DECISIONS,
        checkpoints: false,
        ..MatchConfig::default()
    }
}

/// One match, seats [a, b]. An escaped panic becomes an aborted record.
fn one(pool: &Arc<CardPool>, a: &Side, b: &Side, cfg: &MatchConfig) -> Result<MatchRecord, String> {
    catch_unwind(AssertUnwindSafe(|| {
        let mut pa = MatchPilot::new(a.pilot);
        let mut pb = MatchPilot::new(b.pilot);
        play_match(pool, [&a.deck.md, &b.deck.md], [&mut pa, &mut pb], cfg)
    }))
    .map_err(|p| {
        p.downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_string()))
            .unwrap_or_else(|| "panic".into())
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Res {
    W,
    L,
    D,
}

fn add(r: &mut Record3, x: Res) {
    match x {
        Res::W => r.w += 1,
        Res::L => r.l += 1,
        Res::D => r.d += 1,
    }
}

/// The match from seat 0's side, or why it has no result.
fn classify(m: &Result<MatchRecord, String>) -> Result<Res, (bool, String)> {
    let m = match m {
        Ok(m) => m,
        Err(e) => return Err((false, e.clone())),
    };
    if m.games.iter().any(|g| g.end == GameEnd::DecisionLimit) {
        return Err((true, "a game hit the decision cap".into()));
    }
    match &m.end {
        MatchEnd::Win { winner: 0 } => Ok(Res::W),
        MatchEnd::Win { .. } => Ok(Res::L),
        MatchEnd::Draw => Ok(Res::D),
        MatchEnd::Aborted { reason } => {
            let detail = m
                .games
                .iter()
                .find_map(|g| match &g.end {
                    GameEnd::Panic { message } => Some(message.clone()),
                    GameEnd::SeatError { message, .. } => Some(message.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            Err((false, format!("{reason}: {detail}")))
        }
    }
}

fn game_res(end: &GameEnd) -> Option<Res> {
    match end {
        GameEnd::Win { winner: 0 } => Some(Res::W),
        GameEnd::Win { .. } => Some(Res::L),
        GameEnd::Draw => Some(Res::D),
        _ => None,
    }
}

fn digest_of(ms: &[(u64, Result<MatchRecord, String>)]) -> String {
    let mut h = Sha256::new();
    for (seed, m) in ms {
        match m {
            Ok(m) => {
                h.update(format!("{seed} {:?} {:?}\n", m.game1_on_play, m.end).as_bytes());
                for g in &m.games {
                    h.update(format!(" {} {} {:?} {} {}\n", g.number, g.on_play, g.end, g.turns, g.decisions).as_bytes());
                }
            }
            Err(e) => h.update(format!("{seed} panic {e}\n").as_bytes()),
        }
    }
    hex::encode(h.finalize())
}

fn play_pairs(pool: &Arc<CardPool>, a: &Side, b: &Side, base_seed: u64, pairs: u64) -> Vec<(u64, Result<MatchRecord, String>)> {
    (0..pairs)
        .into_par_iter()
        .flat_map_iter(|i| {
            let seed = base_seed + i;
            [Some(0), Some(1)].map(|p| (seed, one(pool, a, b, &config(seed, p))))
        })
        .collect()
}

pub fn run_matchup(pool: &Arc<CardPool>, a: &Side, b: &Side, base_seed: u64, pairs: u32, trust: &Trust) -> Study {
    let start = Instant::now();
    let ms = play_pairs(pool, a, b, base_seed, u64::from(pairs));
    let seconds = start.elapsed().as_secs_f64();

    let k = (pairs as usize / 10).clamp(1, REPLAY_PAIRS).min(pairs as usize);
    let again = play_pairs(pool, a, b, base_seed, k as u64);
    let replay_check = if digest_of(&again) == digest_of(&ms[..2 * k]) {
        format!("ok: first {k} pairs replayed identically")
    } else {
        format!("FAILED: first {k} pairs differ on replay")
    };

    let mut matches = Record3::default();
    let (mut games, mut game1, mut post) = (Record3::default(), Record3::default(), Record3::default());
    let (mut on_play, mut on_draw) = (Record3::default(), Record3::default());
    let mut unresolved = Unresolved::default();
    let mut pair_scores = Vec::new();
    let mut half_pairs = 0u32;
    let mut turns = (0u64, 0u64);
    let mut rows = Vec::new();
    for pair in ms.chunks(2) {
        let mut scores = Vec::new();
        for (seed, m) in pair {
            match classify(m) {
                Ok(r) => {
                    add(&mut matches, r);
                    scores.push(match r {
                        Res::W => 1.0,
                        Res::D => 0.5,
                        Res::L => 0.0,
                    });
                }
                Err((cap, why)) => {
                    if cap {
                        unresolved.unfinished += 1;
                    } else {
                        unresolved.engine_errors += 1;
                    }
                    if unresolved.samples.len() < 5 {
                        let first = m.as_ref().ok().and_then(|m| m.game1_on_play).map_or(String::new(), |s| {
                            format!(" (seat {s} on the play in game 1)")
                        });
                        unresolved.samples.push((*seed, format!("{why}{first}")));
                    }
                    // Its games stay out of the game records too, so every
                    // record covers the same matches.
                    continue;
                }
            }
            if let Ok(m) = m {
                for g in &m.games {
                    rows.push(GameRow {
                        seed: g.seed,
                        a_seat: 0,
                        a_on_play: g.on_play == 0,
                        end: match &g.end {
                            GameEnd::Win { winner: 0 } => End3::Seat0,
                            GameEnd::Win { .. } => End3::Seat1,
                            GameEnd::Draw => End3::Draw,
                            GameEnd::DecisionLimit => End3::Unfinished,
                            _ => End3::EngineError,
                        },
                        turns: g.turns,
                        decisions: g.decisions,
                    });
                    let Some(r) = game_res(&g.end) else { continue };
                    add(&mut games, r);
                    add(if g.number == 1 { &mut game1 } else { &mut post }, r);
                    add(if g.on_play == 0 { &mut on_play } else { &mut on_draw }, r);
                    turns.0 += u64::from(g.turns);
                    turns.1 += 1;
                }
            }
        }
        if scores.len() == 2 {
            pair_scores.push((scores[0] + scores[1]) / 2.0);
        } else if !scores.is_empty() {
            half_pairs += 1;
        }
    }
    let total = f64::from(matches.n() + unresolved.total());
    let unresolved_range = if total > 0.0 {
        (matches.score() / total, (matches.score() + f64::from(unresolved.total())) / total)
    } else {
        (0.0, 1.0)
    };
    let match_points = if matches.n() > 0 {
        Some((3.0 * f64::from(matches.w) + f64::from(matches.d)) / f64::from(matches.n()))
    } else {
        None
    };

    let meta = |s: &Side| DeckMeta {
        name: s.deck.name.clone(),
        hash: s.deck.hash.clone(),
        pilot: s.pilot.to_string(),
        list: s.deck.text.clone(),
        unverified: trust.below_verified(&s.deck.names),
    };
    let (am, bm) = (meta(a), meta(b));
    let mut caveats = vec![
        "Pilots are level-1 heuristics, not yet measured against people.".to_string(),
        "Nobody sideboards yet: post-board games are main-deck games.".to_string(),
    ];
    let unverified = am.unverified.len() + bm.unverified.len();
    if unverified > 0 {
        caveats.push(if trust.is_empty() {
            "No card-correctness results loaded: every card counts as unverified.".to_string()
        } else {
            format!("{unverified} cards across the two decks are not verified.")
        });
    }
    if unresolved.total() > 0 {
        caveats.push(format!(
            "{} matches ended without a result; {half_pairs} pairs with one such match are left out of the interval.",
            unresolved.total()
        ));
    }
    let win_rate: Interval = mean_interval(&pair_scores);
    Study {
        id: study_id(a, b, base_seed, pairs, "bo3"),
        a: am,
        b: bm,
        base_seed,
        pairs,
        unit: "bo3",
        games,
        win_rate,
        unresolved_range,
        on_play,
        on_draw,
        game1,
        post_board: Some(post),
        matches: Some(matches),
        match_points,
        unresolved,
        mean_turns: turns.0 as f64 / (turns.1.max(1) as f64),
        label: "exploratory simulation",
        caveats,
        digest: digest_of(&ms),
        replay_check,
        seconds,
        rows,
    }
}

/// The deck against itself in best-of-three, game 1 by coin flip. Seat 0
/// should win half the matches.
pub fn run_control(pool: &Arc<CardPool>, side: &Side, base_seed: u64, matches: u32) -> Control {
    let ms: Vec<(u64, Result<MatchRecord, String>)> = (0..u64::from(matches))
        .into_par_iter()
        .map(|i| {
            let seed = base_seed + i;
            (seed, one(pool, side, side, &config(seed, None)))
        })
        .collect();
    let (mut seat0, mut on_play) = (Record3::default(), Record3::default());
    let mut unresolved = Unresolved::default();
    for (seed, m) in &ms {
        match classify(m) {
            Ok(r) => {
                add(&mut seat0, r);
                // From the side of whoever was on the play in game 1.
                let g1_seat0 = m.as_ref().ok().and_then(|m| m.games.first()).is_some_and(|g| g.on_play == 0);
                let flip = match r {
                    Res::W => Res::L,
                    Res::L => Res::W,
                    Res::D => Res::D,
                };
                add(&mut on_play, if g1_seat0 { r } else { flip });
            }
            Err((cap, why)) => {
                if cap {
                    unresolved.unfinished += 1;
                } else {
                    unresolved.engine_errors += 1;
                }
                if unresolved.samples.len() < 5 {
                    unresolved.samples.push((*seed, why));
                }
            }
        }
    }
    let seat0_rate = seat0.interval();
    Control {
        deck: side.deck.name.clone(),
        hash: side.deck.hash.clone(),
        pilot: side.pilot.to_string(),
        unit: "bo3",
        games: matches,
        seat0,
        pass: seat0.n() > 0 && unresolved.total() * 10 <= matches && seat0_rate.lo <= 0.5 && 0.5 <= seat0_rate.hi,
        seat0_rate,
        on_play,
        on_play_rate: on_play.interval(),
        unresolved,
        digest: digest_of(&ms),
    }
}
