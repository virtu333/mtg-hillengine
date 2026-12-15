//! Best-of-three studies on the fork's match crate.
//!
//! Each seed is played as two matches between the same seats, one with
//! deck A on the play in game 1 and one with deck B, so game-1 play and
//! draw are balanced exactly. After game 1 the loser chooses, and the
//! pilots always choose to play. Between games each deck sideboards by
//! its plan (`board`): a frozen workspace guide, the default plan, or
//! nothing, one configuration for the play and one for the draw.
//!
//! The unit is the match. A match is unresolved if any game hit the
//! decision cap (the match crate counts that as a drawn game; the spec
//! says it never is) or the match was aborted by an engine or pilot
//! fault.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use antikythera_agents::Agent;
use antikythera_agents::seat::Controller;
use antikythera_core::card::CardPool;
use antikythera_match::{GameEnd, MatchConfig, MatchDeck, MatchEnd, MatchRecord, MatchView, Pilot, play_match};
use rayon::prelude::*;
use sha2::{Digest, Sha256};

use crate::board::{self, Mode, Plan};
use crate::pilot;
use crate::stats::{Interval, mean_interval};
use crate::study::{BoardMeta, Control, DeckMeta, End3, GameRow, MAX_DECISIONS, Record3, Side, Study, Unresolved, study_id};
use crate::trust::Trust;

/// Pairs replayed to check the results repeat: a tenth, at most this many.
const REPLAY_PAIRS: usize = 20;

struct MatchPilot<'p> {
    name: String,
    agent: Box<dyn Agent>,
    plan: Option<&'p Plan>,
}

impl<'p> MatchPilot<'p> {
    fn new(name: &str, plan: Option<&'p Plan>) -> MatchPilot<'p> {
        MatchPilot { name: name.to_string(), agent: pilot::by_name(name, 0).expect("pilot checked"), plan }
    }
}

impl Pilot for MatchPilot<'_> {
    fn name(&self) -> String {
        self.name.clone()
    }
    fn start_game(&mut self, _view: &MatchView<'_>, seed: u64) {
        self.agent = pilot::by_name(&self.name, seed).expect("pilot checked");
    }
    fn seat(&mut self) -> &mut dyn Controller {
        &mut self.agent
    }
    fn sideboard(&mut self, view: &MatchView<'_>, _registered: &MatchDeck, current: &MatchDeck) -> MatchDeck {
        match (self.plan, board::next_on_play(view.games)) {
            (Some(p), Some(on_play)) => p.for_side(on_play == view.seat).deck.clone(),
            _ => current.clone(),
        }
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

/// One match, seats [a, b], each sideboarding by its plan (if any). An
/// escaped panic becomes an aborted record.
fn one(pool: &Arc<CardPool>, a: &Side, b: &Side, plans: [Option<&Plan>; 2], cfg: &MatchConfig) -> Result<MatchRecord, String> {
    catch_unwind(AssertUnwindSafe(|| {
        let mut pa = MatchPilot::new(a.pilot, plans[0]);
        let mut pb = MatchPilot::new(b.pilot, plans[1]);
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
                    h.update(format!(" {} {} {:?} {} {}", g.number, g.on_play, g.end, g.turns, g.decisions).as_bytes());
                    // Which seats sideboarded (left out when neither did, so
                    // unsideboarded studies keep their old digests).
                    if g.sideboarded.iter().any(|x| *x) {
                        h.update(format!(" sb {:?}", g.sideboarded).as_bytes());
                    }
                    h.update(b"\n");
                }
            }
            Err(e) => h.update(format!("{seed} panic {e}\n").as_bytes()),
        }
    }
    hex::encode(h.finalize())
}

/// Every match of `pairs` pairs, in order (each seed twice, seat 0 and then
/// seat 1 on the play in game 1), and the core-seconds they took. One match
/// per task, on the rayon pool beside whatever else is queued there.
fn play_pairs(pool: &Arc<CardPool>, a: &Side, b: &Side, plans: [Option<&Plan>; 2], base_seed: u64, pairs: u64) -> (Vec<(u64, Result<MatchRecord, String>)>, f64) {
    let timed: Vec<((u64, Result<MatchRecord, String>), f64)> = (0..2 * pairs)
        .into_par_iter()
        .map(|k| {
            let seed = base_seed + k / 2;
            crate::study::timed(|| (seed, one(pool, a, b, plans, &config(seed, Some((k % 2) as usize)))))
        })
        .collect();
    let seconds = timed.iter().map(|(_, t)| t).sum();
    (timed.into_iter().map(|(m, _)| m).collect(), seconds)
}

/// Post-board games each seat played with its play and its draw
/// configuration, and games where a seat's configuration was not the one
/// for the side it ended up on (should be none: the pilots always play).
fn board_counts(ms: &[(u64, Result<MatchRecord, String>)]) -> ([[u32; 2]; 2], u32) {
    let mut n = [[0u32; 2]; 2];
    let mut wrong = 0;
    for m in ms.iter().filter_map(|(_, m)| m.as_ref().ok()) {
        for (i, g) in m.games.iter().enumerate().skip(1) {
            let predicted = board::next_on_play(&m.games[..i]);
            if predicted != Some(g.on_play) {
                wrong += 1;
            }
            for seat in 0..2 {
                n[seat][usize::from(g.on_play != seat)] += 1;
            }
        }
    }
    (n, wrong)
}

/// Best of three between `a` and `b`. `plans` are each side's sideboard
/// plans against the other; `None` for no sideboarding.
#[allow(clippy::too_many_arguments)]
pub fn run_matchup(pool: &Arc<CardPool>, a: &Side, b: &Side, mode: Mode, plans: [Option<&Plan>; 2], base_seed: u64, pairs: u32, trust: &Trust) -> Study {
    // The study and the replay check of its first pairs, played at once.
    let k = (pairs as usize / 10).clamp(1, REPLAY_PAIRS).min(pairs as usize);
    let ((ms, seconds), (again, _)) = rayon::join(
        || play_pairs(pool, a, b, plans, base_seed, u64::from(pairs)),
        || play_pairs(pool, a, b, plans, base_seed, k as u64),
    );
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
    let mut by_pair = Vec::new();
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
        by_pair.push((scores.len() == 2).then(|| (scores[0] + scores[1]) / 2.0));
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

    let (board_n, board_wrong) = board_counts(&ms);
    let meta = |s: &Side, seat: usize| DeckMeta {
        name: s.deck.name.clone(),
        hash: s.deck.hash.clone(),
        pilot: s.pilot.to_string(),
        list: s.deck.text.clone(),
        unverified: trust.below_verified(&s.deck.names),
        board: plans[seat].map(|p| BoardMeta {
            plan: p.clone(),
            summary: p.summary(),
            games_play: board_n[seat][0],
            games_draw: board_n[seat][1],
        }),
    };
    let (am, bm) = (meta(a, 0), meta(b, 1));
    let mut caveats = vec![crate::study::PILOT_CAVEAT.to_string()];
    caveats.extend(board_caveats(&am, &bm));
    if board_wrong > 0 {
        caveats.push(format!("{board_wrong} post-board games used the other side's configuration."));
    }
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
        id: study_id(a, b, base_seed, pairs, "bo3", &board_key(pool, mode, plans)),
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
        by_pair,
    }
}

/// The deck against itself in best-of-three, game 1 by coin flip, both
/// seats sideboarding by the same mirror plan. Seat 0 should win half the
/// matches.
pub fn run_control(pool: &Arc<CardPool>, side: &Side, plan: Option<&Plan>, base_seed: u64, matches: u32) -> Control {
    let ms: Vec<(u64, Result<MatchRecord, String>)> = (0..u64::from(matches))
        .into_par_iter()
        .map(|i| {
            let seed = base_seed + i;
            (seed, one(pool, side, side, [plan, plan], &config(seed, None)))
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
        board: plan.map(Plan::summary),
        digest: digest_of(&ms),
    }
}

/// The sideboarding part of a study id: nothing when nobody sideboards,
/// else the mode, both plans and the order of the cards in each plan's
/// decks. The mode is in it because the workspace files a study under its
/// mode: `--board guides` without a fitting guide plays the same games as
/// `--board default`, but they are different studies. The order is in it
/// because a post-board deck is shuffled by position like any other, and
/// `compare` lays plans' decks out again across its lists.
fn board_key(pool: &CardPool, mode: Mode, plans: [Option<&Plan>; 2]) -> String {
    if mode == Mode::None || plans.iter().all(|p| p.is_none_or(|p| p.source == "none")) {
        return String::new();
    }
    let h = |p: Option<&Plan>| {
        p.map_or("-".to_string(), |p| {
            let order = |c: &crate::board::Config| crate::study::order_of(pool, &c.deck.main, &c.deck.sideboard);
            format!("{} {} {}", p.hash, order(&p.play), order(&p.draw))
        })
    };
    format!(" board {} {} {}", mode.label(), h(plans[0]), h(plans[1]))
}

/// What the report says about sideboarding.
fn board_caveats(a: &DeckMeta, b: &DeckMeta) -> Vec<String> {
    let (Some(x), Some(y)) = (&a.board, &b.board) else {
        return vec!["Nobody sideboards: post-board games are main-deck games.".to_string()];
    };
    if x.plan.source == "none" && y.plan.source == "none" {
        return vec!["Nobody sideboards: post-board games are main-deck games.".to_string()];
    }
    let mut v = vec![format!("Sideboarding: {} {}; {} {}.", a.name, x.summary, b.name, y.summary)];
    if [x, y].iter().any(|m| m.plan.source == "default") {
        v.push("Default plans are guesses from card text and see the opponent's whole main deck.".to_string());
    }
    for (d, m) in [(a, x), (b, y)] {
        if let Some(n) = &m.plan.note {
            v.push(format!("{}: {n}.", d.name));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{plan, tests::{library, meta}};

    /// The same plan with its cards in another order is another study: a
    /// post-board deck is shuffled by position too.
    #[test]
    fn the_order_of_a_plans_deck_is_in_the_study_id() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let (c, g) = (meta(&pool, "4c-control"), meta(&pool, "mono-green-landfall"));
        let lib = crate::board::Library::load(&[]).unwrap();
        let (pa, pb) = (plan(&pool, &lib, Mode::Default, crate::board::DEFAULT_CORE_OUTS, &c, &g), plan(&pool, &lib, Mode::Default, crate::board::DEFAULT_CORE_OUTS, &g, &c));
        assert_eq!(pa.source, "default");
        let key = |p: &Plan| board_key(&pool, Mode::Default, [Some(p), Some(&pb)]);
        let mut turned = pa.clone();
        turned.draw.deck.main.reverse();
        assert_eq!(turned.hash, pa.hash);
        assert_ne!(key(&turned), key(&pa));
        assert_eq!(key(&pa.clone()), key(&pa));
        // Nobody sideboards: nothing to add to the id.
        assert_eq!(board_key(&pool, Mode::None, [Some(&pa), Some(&pb)]), "");
    }

    /// Every post-board game is played with the configuration for the side
    /// the seat ended up on, and the records say which.
    #[test]
    fn post_board_games_use_the_plan_for_their_side() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let (dm, ac) = (meta(&pool, "dimir-midrange"), meta(&pool, "azorius-control"));
        let lib = library(&pool, &dm, &ac, serde_json::json!([]));
        let (pa, pb) = (plan(&pool, &lib, Mode::Guides, crate::board::DEFAULT_CORE_OUTS, &dm, &ac), plan(&pool, &lib, Mode::Guides, crate::board::DEFAULT_CORE_OUTS, &ac, &dm));
        let (sa, sb) = (Side { deck: &dm, pilot: "pilot" }, Side { deck: &ac, pilot: "pilot" });
        let sorted = |v: Vec<String>| {
            let mut v = v;
            v.sort();
            v
        };
        let names = |d: &MatchDeck| sorted(d.main.iter().map(|c| pool.get(*c).name.clone()).collect());
        let mut post = 0;
        for seed in 1..=12 {
            let m = one(&pool, &sa, &sb, [Some(&pa), Some(&pb)], &config(seed, Some((seed % 2) as usize))).unwrap();
            for g in &m.games {
                let played = |seat: usize| sorted(g.record.decks[seat].clone());
                if g.number == 1 {
                    assert_eq!(played(0), names(&dm.md));
                    assert!(!g.sideboarded[0]);
                    continue;
                }
                post += 1;
                assert_eq!(played(0), names(&pa.for_side(g.on_play == 0).deck), "seed {seed} game {}", g.number);
                assert_eq!(played(1), names(&pb.for_side(g.on_play == 1).deck), "seed {seed} game {}", g.number);
                assert!(g.sideboarded[0]);
            }
        }
        assert!(post >= 12);
        // The study reports the plans and the games each one was played in.
        let s = run_matchup(&pool, &sa, &sb, Mode::Guides, [Some(&pa), Some(&pb)], 1, 6, &Trust::default());
        let b = s.a.board.as_ref().unwrap();
        assert_eq!(b.plan.source, "guide");
        assert!(b.games_play + b.games_draw > 0);
        assert!(s.replay_check.starts_with("ok"), "{}", s.replay_check);
        assert!(s.caveats.iter().any(|c| c.starts_with("Sideboarding: dimir-midrange guide Dimir Midrange v3")), "{:?}", s.caveats);
        assert!(!s.caveats.iter().any(|c| c.contains("other side's configuration")));
        let plain = run_matchup(&pool, &sa, &sb, Mode::None, [None, None], 1, 6, &Trust::default());
        assert_ne!(s.id, plain.id);
        let default = run_matchup(&pool, &sa, &sb, Mode::Default, [Some(&pa), Some(&pb)], 1, 6, &Trust::default());
        assert_ne!(s.id, default.id);
    }
}
