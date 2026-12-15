//! Studies: one matchup played many times with seeded determinism, and
//! the identical-list controls that check the pipeline.
//!
//! Design. Each seed is played twice with the decks' seats swapped. The
//! engine flips for the play from the seed before anything else, so the
//! same seat starts both games and each deck is on the play in exactly
//! one game of the pair: play and draw are balanced exactly (the spec's
//! stratification). The pair is the sampling unit for the interval.
//!
//! Until best-of-three lands in the engine fork, every game is a game 1:
//! no sideboards, no play/draw choice, and no match points.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

use antikythera_agents::seat::{self, Controller, End, Rules};
use antikythera_agents::Agent;
use antikythera_core::card::{CardPool, CardRef};
use antikythera_core::engine::{Engine, GameConfig};
use antikythera_core::state::GameResult;
use rayon::prelude::*;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::pilot;
use crate::stats::{Interval, mean_interval, wilson};
use crate::trust::{CardStatus, Trust};

/// Not a rule: a game that takes more decisions than this is reported as
/// unfinished, never as a draw.
pub const MAX_DECISIONS: u32 = 50_000;

/// Most pairs re-run at the end of a study (a tenth of them, up to this)
/// to check the results repeat.
const REPLAY_PAIRS: usize = 50;

/// A cap on the replay check's pairs (`--replay-pairs`), below the tenth
/// of a study it replays by default. 0 skips the check.
static REPLAY_LIMIT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);

pub fn set_replay_limit(n: usize) {
    REPLAY_LIMIT.store(n, std::sync::atomic::Ordering::Relaxed);
}

/// Pairs the replay check plays again: the first tenth of `pairs`, at most
/// `most` (and at most `--replay-pairs`).
pub(crate) fn replay_pairs(pairs: u32, most: usize) -> usize {
    (pairs as usize / 10).clamp(1, most).min(pairs as usize).min(REPLAY_LIMIT.load(std::sync::atomic::Ordering::Relaxed))
}

/// The replay check's verdict on the first `k` pairs.
pub(crate) fn replay_verdict(k: usize, same: bool) -> String {
    if k == 0 {
        "skipped (--replay-pairs 0)".to_string()
    } else if same {
        format!("ok: first {k} pairs replayed identically")
    } else {
        format!("FAILED: first {k} pairs differ on replay")
    }
}

pub const ENGINE_REV: &str = env!("ENGINE_REV");

#[derive(Clone)]
pub struct DeckIn {
    pub name: String,
    /// The deck with its sideboard, for matches.
    pub md: antikythera_match::MatchDeck,
    pub text: String,
    pub main: Vec<CardRef>,
    /// The cards and their counts, whatever order the list names them in.
    pub hash: String,
    /// The order the cards go into the library in before the shuffle. The
    /// engine shuffles by position, so the same cards in another order
    /// draw other hands from the same seed: part of the study id.
    pub order: String,
    /// Distinct main-deck card names.
    pub names: Vec<String>,
}

impl DeckIn {
    /// The same deck with its main deck in another order (`compare` lays
    /// lists out slot by slot). The sideboard goes by name: its order
    /// decides no draw, so it should not tell two studies apart.
    pub fn laid_out(&self, pool: &CardPool, main: Vec<CardRef>) -> DeckIn {
        let mut d = self.clone();
        d.md.main.clone_from(&main);
        d.main = main;
        d.md.sideboard.sort_by(|x, y| (&pool.get(*x).name, x.0).cmp(&(&pool.get(*y).name, y.0)));
        d.order = order_of(pool, &d.main, &d.md.sideboard);
        d
    }

    /// The deck as a layout file: one card a line in library order under
    /// `LAYOUT_MARK`. Read back, it is this deck card for card, so `trace`
    /// and `usage` replay the games it played.
    pub fn layout_text(&self, pool: &CardPool) -> String {
        let lines = |cs: &[CardRef]| cs.iter().map(|c| format!("1 {}\n", pool.get(*c).name)).collect::<String>();
        format!("{LAYOUT_MARK}\n{}\nsideboard\n{}", lines(&self.md.main), lines(&self.md.sideboard))
    }
}

/// First line of a layout file. An ordinary list says how many of each
/// card; its reader adds up lines that name the same card, so the copies of
/// a card always sit together. A layout file says which card is in which
/// library slot, and the copies of a card may be apart.
pub const LAYOUT_MARK: &str = "# hillsim layout: one card a line, in library order";

/// The cards of a layout file slot by slot: main deck, then sideboard.
/// `refs` are the same list's cards as the ordinary reader resolved them.
fn slots(text: &str, deck: &antikythera_formats::Deck, refs: [&[CardRef]; 2]) -> Result<[Vec<CardRef>; 2], String> {
    use antikythera_formats::Deck;
    use std::collections::HashMap;
    let by_name = |entries: &[antikythera_formats::Entry], refs: &[CardRef]| -> HashMap<String, CardRef> {
        let mut at = 0;
        entries
            .iter()
            .map(|e| {
                let r = refs[at];
                at += e.count as usize;
                (e.name.clone(), r)
            })
            .collect()
    };
    let known = [by_name(&deck.main, refs[0]), by_name(&deck.sideboard, refs[1])];
    let mut out = [Vec::new(), Vec::new()];
    let mut section = 0;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.eq_ignore_ascii_case("sideboard") {
            section = 1;
            continue;
        }
        // One line through the ordinary reader, for the name as it reads it.
        let one = Deck::parse(line).map_err(|e| e.to_string())?;
        let [e] = one.main.as_slice() else { return Err(format!("layout file: can't read the line {line:?}")) };
        let r = known[section].get(&e.name).ok_or_else(|| format!("layout file: can't place {line:?}"))?;
        out[section].extend(std::iter::repeat_n(*r, e.count as usize));
    }
    if out[0].len() != refs[0].len() || out[1].len() != refs[1].len() {
        return Err("layout file: the slots don't add up to the list".to_string());
    }
    Ok(out)
}

/// Hash of the cards in the order they are played in.
pub fn order_of(pool: &CardPool, main: &[CardRef], side: &[CardRef]) -> String {
    let names = |cs: &[CardRef]| cs.iter().map(|c| pool.get(*c).name.as_str()).collect::<Vec<_>>().join("\n");
    sha_hex(&format!("{}\nsideboard\n{}", names(main), names(side)))[..12].to_string()
}

/// Read a deck file (Arena/MTGO text with an optional Sideboard section).
pub fn load_deck(pool: &CardPool, path: &std::path::Path) -> Result<DeckIn, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.file_stem().map_or_else(|| "deck".into(), |s| s.to_string_lossy().into_owned());
    deck_from_text(pool, &name, &text).map_err(|e| format!("{}: {e}", path.display()))
}

/// A deck from the text of a list.
pub fn deck_from_text(pool: &CardPool, name: &str, text: &str) -> Result<DeckIn, String> {
    use antikythera_formats::{Deck, LegalityTable, resolve};
    let deck = Deck::parse(text).map_err(|e| e.to_string())?;
    let resolved = resolve(&deck, pool, Some(LegalityTable::builtin())).map_err(|problems| {
        let list: Vec<String> = problems.iter().map(ToString::to_string).collect();
        list.join("; ")
    })?;
    let mut canon: Vec<String> = deck.main.iter().map(|e| format!("{} {}", e.count, e.name)).collect();
    canon.sort();
    let mut side: Vec<String> = deck.sideboard.iter().map(|e| format!("{} {}", e.count, e.name)).collect();
    side.sort();
    let hash = sha_hex(&format!("{}\nsideboard\n{}", canon.join("\n"), side.join("\n")))[..12].to_string();
    let mut names: Vec<String> = deck.main.iter().map(|e| e.name.clone()).collect();
    names.sort();
    names.dedup();
    let mut md = antikythera_match::MatchDeck::parse(name, text, pool)?;
    let mut main = resolved.main;
    if text.lines().next().map(str::trim) == Some(LAYOUT_MARK) {
        let [m, _] = slots(text, &deck, [&main, &resolved.sideboard])?;
        let [mm, ms] = slots(text, &deck, [&md.main, &md.sideboard])?;
        (main, md.main, md.sideboard) = (m, mm, ms);
    }
    let order = order_of(pool, &md.main, &md.sideboard);
    Ok(DeckIn { name: name.to_string(), md, text: text.to_string(), main, hash, order, names })
}

pub(crate) fn sha_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum End3 {
    /// Seat 0 won.
    Seat0,
    Seat1,
    Draw,
    /// Hit the decision cap.
    Unfinished,
    /// The engine panicked.
    EngineError,
}

#[derive(Clone, Debug)]
pub struct Played {
    pub end: End3,
    pub starting_seat: u8,
    pub turns: u32,
    pub decisions: u32,
    pub error: Option<String>,
}

/// One game. `pilots[i]` and `agent_seeds[i]` belong to seat `i`.
pub fn play_game(
    pool: &Arc<CardPool>,
    decks: [&Vec<CardRef>; 2],
    pilots: [&str; 2],
    agent_seeds: [u64; 2],
    seed: u64,
) -> Played {
    let config = GameConfig {
        decks: vec![decks[0].clone(), decks[1].clone()],
        starting_life: 20,
        seed,
        logging: false,
        ..GameConfig::default()
    };
    let mut engine = Engine::new(pool.clone(), &config);
    let starting_seat = engine.state().starting_player.0;
    let mut a: Box<dyn Agent> = pilot::by_name(pilots[0], agent_seeds[0]).expect("pilot checked");
    let mut b: Box<dyn Agent> = pilot::by_name(pilots[1], agent_seeds[1]).expect("pilot checked");
    let mut notes = Vec::new();
    let run = catch_unwind(AssertUnwindSafe(|| {
        let mut seats: [&mut dyn Controller; 2] = [&mut a, &mut b];
        seat::play(&mut engine, &mut seats, &Rules::limit(MAX_DECISIONS), &mut notes)
            .map(|p| p.end)
            .map_err(|e| e.to_string())
    }));
    let (end, error) = match run {
        Ok(Ok(End::Over(GameResult::Win { winner }))) => {
            (if winner.0 == 0 { End3::Seat0 } else { End3::Seat1 }, None)
        }
        Ok(Ok(End::Over(GameResult::Draw))) => (End3::Draw, None),
        Ok(Ok(End::Stopped | End::DecisionLimit)) => (End3::Unfinished, None),
        Ok(Err(e)) => (End3::EngineError, Some(format!("pilot error: {e}"))),
        Err(payload) => {
            let msg = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_string()))
                .unwrap_or_else(|| "panic".into());
            (End3::EngineError, Some(msg))
        }
    };
    Played {
        end,
        starting_seat,
        turns: engine.state().turn_number,
        decisions: u32::try_from(engine.history().len()).unwrap_or(u32::MAX),
        error,
    }
}

/// Wins, losses and draws from one deck's side.
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Record3 {
    pub w: u32,
    pub l: u32,
    pub d: u32,
}

impl Record3 {
    pub fn n(&self) -> u32 {
        self.w + self.l + self.d
    }
    pub fn score(&self) -> f64 {
        f64::from(self.w) + f64::from(self.d) / 2.0
    }
    pub fn interval(&self) -> Interval {
        wilson(self.score(), f64::from(self.n()))
    }
    fn add(&mut self, r: Option<Res>) {
        match r {
            Some(Res::W) => self.w += 1,
            Some(Res::L) => self.l += 1,
            Some(Res::D) => self.d += 1,
            None => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Res {
    W,
    L,
    D,
}

/// Games that ended without a result under the rules. Never dropped and
/// never counted as draws.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Unresolved {
    pub unfinished: u32,
    pub engine_errors: u32,
    /// Up to five (seed, message) samples, to reproduce.
    pub samples: Vec<(u64, String)>,
}

impl Unresolved {
    pub fn total(&self) -> u32 {
        self.unfinished + self.engine_errors
    }
}

/// One game, from deck A's side.
#[derive(Clone, Debug, Serialize)]
pub struct GameRow {
    pub seed: u64,
    /// Seat deck A sat in.
    pub a_seat: u8,
    pub a_on_play: bool,
    pub end: End3,
    pub turns: u32,
    pub decisions: u32,
}

impl GameRow {
    fn a_result(&self) -> Option<Res> {
        match (&self.end, self.a_seat) {
            (End3::Seat0, 0) | (End3::Seat1, 1) => Some(Res::W),
            (End3::Seat0, _) | (End3::Seat1, _) => Some(Res::L),
            (End3::Draw, _) => Some(Res::D),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct DeckMeta {
    pub name: String,
    pub hash: String,
    pub pilot: String,
    /// The list as read, so the workspace can match it to a registered version.
    pub list: String,
    /// Cards in the main deck not marked verified, with their status.
    pub unverified: Vec<CardStatus>,
    /// Sideboarding in games 2 and 3 (best of three only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board: Option<BoardMeta>,
}

/// A side's sideboard plan and how often each configuration was played.
#[derive(Clone, Debug, Serialize)]
pub struct BoardMeta {
    #[serde(flatten)]
    pub plan: crate::board::Plan,
    /// One-line description for people.
    pub summary: String,
    /// Post-board games played with the play and the draw configuration.
    pub games_play: u32,
    pub games_draw: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Study {
    /// Hash of everything that determines the result.
    pub id: String,
    pub a: DeckMeta,
    pub b: DeckMeta,
    pub base_seed: u64,
    pub pairs: u32,
    /// "game1" until best-of-three exists; then "bo3".
    pub unit: &'static str,
    /// All games, from A's side. Resolved games only.
    pub games: Record3,
    /// A's win rate (draws half) in the study's unit, paired-seed interval.
    pub win_rate: Interval,
    /// The range A's win rate could take if every unresolved game or match went
    /// one way or the other.
    pub unresolved_range: (f64, f64),
    pub on_play: Record3,
    pub on_draw: Record3,
    pub game1: Record3,
    /// Empty until best-of-three exists.
    pub post_board: Option<Record3>,
    pub matches: Option<Record3>,
    /// Match points per round (3 a win, 1 a draw), the spec's primary
    /// endpoint. Best of three only.
    pub match_points: Option<f64>,
    pub unresolved: Unresolved,
    pub mean_turns: f64,
    pub label: &'static str,
    pub caveats: Vec<String>,
    /// sha-256 over every game row: a rerun must reproduce it.
    pub digest: String,
    pub replay_check: String,
    /// Core-seconds spent on the study's games, replay check left out.
    /// Studies of one run share the cores, so this is not wall time.
    pub seconds: f64,
    #[serde(skip)]
    pub rows: Vec<GameRow>,
    /// A's score in each seed pair, in seed order: the mean of its two
    /// games or matches, `None` when either had no result.
    #[serde(skip)]
    pub by_pair: Vec<Option<f64>>,
}

/// Said of every study until a pilot passes `analysis/calibrate.py` on
/// held-out matchups.
pub const PILOT_CAVEAT: &str = "No pilot passes the calibration check against public matchup results yet: read win rates as rough.";

pub struct Side<'a> {
    pub deck: &'a DeckIn,
    pub pilot: &'a str,
}

fn digest(rows: &[GameRow]) -> String {
    let mut h = Sha256::new();
    for r in rows {
        h.update(format!("{},{},{:?},{},{}\n", r.seed, r.a_seat, r.end, r.turns, r.decisions).as_bytes());
    }
    hex::encode(h.finalize())
}

/// Game `k` of the pairs starting at `base_seed`: pair `k / 2`, with deck A
/// in seat `k % 2`. Games are scheduled one by one so a long game ties up
/// one thread, not its pair's partner too.
fn game_row(pool: &Arc<CardPool>, a: &Side, b: &Side, base_seed: u64, k: u64) -> GameRow {
    let seed = base_seed + k / 2;
    let a_seat = (k % 2) as u8;
    let ds = [seed.wrapping_mul(31).wrapping_add(1), seed.wrapping_mul(31).wrapping_add(2)];
    let g = if a_seat == 0 {
        play_game(pool, [&a.deck.main, &b.deck.main], [a.pilot, b.pilot], ds, seed)
    } else {
        play_game(pool, [&b.deck.main, &a.deck.main], [b.pilot, a.pilot], [ds[1], ds[0]], seed)
    };
    GameRow {
        seed,
        a_seat,
        a_on_play: g.starting_seat == a_seat,
        end: if g.error.is_some() { End3::EngineError } else { g.end },
        turns: g.turns,
        decisions: g.decisions,
    }
}

/// `f` and the seconds it took.
pub(crate) fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let t = Instant::now();
    let out = f();
    (out, t.elapsed().as_secs_f64())
}

/// Every game of `pairs` pairs, in order, and the core-seconds they took.
/// Runs on the rayon pool beside whatever else is queued there, so studies
/// started together share the cores to the end instead of each waiting for
/// its slowest game.
fn play_rows(pool: &Arc<CardPool>, a: &Side, b: &Side, base_seed: u64, pairs: u64) -> (Vec<GameRow>, f64) {
    let timed_rows: Vec<(GameRow, f64)> = (0..2 * pairs).into_par_iter().map(|k| timed(|| game_row(pool, a, b, base_seed, k))).collect();
    let seconds = timed_rows.iter().map(|(_, t)| t).sum();
    (timed_rows.into_iter().map(|(r, _)| r).collect(), seconds)
}

fn errors_of(pool: &Arc<CardPool>, a: &Side, b: &Side, rows: &[GameRow]) -> Vec<(u64, String)> {
    // Re-run a few failed games to capture their messages (cheap: few).
    rows.iter()
        .filter(|r| r.end == End3::EngineError)
        .take(5)
        .map(|r| {
            let (s0, s1) = if r.a_seat == 0 { (a, b) } else { (b, a) };
            let ds = [r.seed.wrapping_mul(31).wrapping_add(1), r.seed.wrapping_mul(31).wrapping_add(2)];
            let ds = if r.a_seat == 0 { ds } else { [ds[1], ds[0]] };
            let g = play_game(pool, [&s0.deck.main, &s1.deck.main], [s0.pilot, s1.pilot], ds, r.seed);
            (r.seed, g.error.unwrap_or_default())
        })
        .collect()
}

/// `board` names the sideboard plans (empty when nobody sideboards, so
/// older study ids are unchanged in meaning). A pilot counts by its name
/// and by the content of any weights file in the name (`pilot::identity`).
pub fn study_id(pool: &CardPool, a: &Side, b: &Side, base_seed: u64, pairs: u32, unit: &str, board: &str) -> String {
    sha_hex(&format!(
        "hillsim {} {} engine {ENGINE_REV} cards {} a {} {} {} b {} {} {} seed {base_seed} pairs {pairs} unit {unit} cap {MAX_DECISIONS}{board}",
        env!("CARGO_PKG_VERSION"),
        env!("HILLSIM_SOURCE"),
        antikythera_dsl::card_db_hash(),
        a.deck.hash,
        a.deck.order,
        pilot::identity(a.pilot, pool),
        b.deck.hash,
        b.deck.order,
        pilot::identity(b.pilot, pool)
    ))[..16]
        .to_string()
}

pub fn run_matchup(pool: &Arc<CardPool>, a: &Side, b: &Side, base_seed: u64, pairs: u32, trust: &Trust) -> Study {
    // The study and the replay check of its first pairs, played at once.
    let k = replay_pairs(pairs, REPLAY_PAIRS);
    let ((rows, seconds), (again, _)) = rayon::join(
        || play_rows(pool, a, b, base_seed, u64::from(pairs)),
        || play_rows(pool, a, b, base_seed, k as u64),
    );
    let replay_check = replay_verdict(k, digest(&again) == digest(&rows[..2 * k]));

    let mut games = Record3::default();
    let (mut on_play, mut on_draw) = (Record3::default(), Record3::default());
    let mut unresolved = Unresolved::default();
    let mut pair_scores = Vec::with_capacity(pairs as usize);
    let mut by_pair = Vec::with_capacity(pairs as usize);
    let mut half_pairs = 0u32;
    for pair in rows.chunks(2) {
        let mut s = 0.0;
        let mut n = 0.0;
        for r in pair {
            let res = r.a_result();
            games.add(res);
            if r.a_on_play { on_play.add(res) } else { on_draw.add(res) }
            match res {
                Some(Res::W) => { s += 1.0; n += 1.0 }
                Some(Res::D) => { s += 0.5; n += 1.0 }
                Some(Res::L) => n += 1.0,
                None => match r.end {
                    End3::Unfinished => unresolved.unfinished += 1,
                    _ => unresolved.engine_errors += 1,
                },
            }
        }
        // Only whole pairs: a pair missing one game would measure only the
        // play or only the draw. Its resolved game still counts in the
        // records, and the unresolved range covers the rest.
        by_pair.push((n == 2.0).then_some(s / n));
        if n == 2.0 {
            pair_scores.push(s / n);
        } else if n > 0.0 {
            half_pairs += 1;
        }
    }
    if unresolved.engine_errors > 0 {
        unresolved.samples = errors_of(pool, a, b, &rows);
    }
    let total = f64::from(games.n() + unresolved.total());
    let unresolved_range = if total > 0.0 {
        (games.score() / total, (games.score() + f64::from(unresolved.total())) / total)
    } else {
        (0.0, 1.0)
    };
    let resolved_turns: Vec<u32> = rows.iter().filter(|r| r.a_result().is_some()).map(|r| r.turns).collect();
    let mean_turns = resolved_turns.iter().map(|t| f64::from(*t)).sum::<f64>() / (resolved_turns.len().max(1) as f64);

    let meta = |s: &Side| DeckMeta {
        name: s.deck.name.clone(),
        hash: s.deck.hash.clone(),
        pilot: pilot::identity(s.pilot, pool),
        list: s.deck.text.clone(),
        unverified: trust.below_verified(&s.deck.names),
        board: None,
    };
    let (am, bm) = (meta(a), meta(b));
    let mut caveats = vec![
        PILOT_CAVEAT.to_string(),
        "Game 1 only: no sideboards and no match points.".to_string(),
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
            "{} games ended without a result; {half_pairs} pairs with one such game are left out of the interval.",
            unresolved.total()
        ));
    }
    Study {
        id: study_id(pool, a, b, base_seed, pairs, "game1", ""),
        a: am,
        b: bm,
        base_seed,
        pairs,
        unit: "game1",
        games,
        win_rate: mean_interval(&pair_scores),
        unresolved_range,
        on_play,
        on_draw,
        game1: games,
        post_board: None,
        matches: None,
        match_points: None,
        unresolved,
        mean_turns,
        label: "exploratory simulation",
        caveats,
        digest: digest(&rows),
        replay_check,
        seconds,
        rows,
        by_pair,
    }
}

/// An identical-list control: the deck against itself, seats not
/// swapped. Seat 0 should win half the games; an edge outside the
/// interval is a pipeline bug, not a finding.
#[derive(Clone, Debug, Serialize)]
pub struct Control {
    pub deck: String,
    pub hash: String,
    pub pilot: String,
    /// "game1" or "bo3": what `games` counts.
    pub unit: &'static str,
    pub games: u32,
    /// From seat 0's side.
    pub seat0: Record3,
    pub seat0_rate: Interval,
    /// The player on the play, from their side. Information, not a check.
    pub on_play: Record3,
    pub on_play_rate: Interval,
    pub unresolved: Unresolved,
    /// Seat 0's interval contains 50%.
    pub pass: bool,
    /// How both seats sideboarded, best of three.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    pub digest: String,
}

pub fn run_control(pool: &Arc<CardPool>, side: &Side, base_seed: u64, games: u32) -> Control {
    let played: Vec<(u64, Played)> = (0..u64::from(games))
        .into_par_iter()
        .map(|i| {
            let seed = base_seed + i;
            let ds = [seed.wrapping_mul(31).wrapping_add(1), seed.wrapping_mul(31).wrapping_add(2)];
            (seed, play_game(pool, [&side.deck.main, &side.deck.main], [side.pilot, side.pilot], ds, seed))
        })
        .collect();
    let (mut seat0, mut on_play) = (Record3::default(), Record3::default());
    let mut unresolved = Unresolved::default();
    let rows: Vec<GameRow> = played
        .iter()
        .map(|(seed, g)| GameRow {
            seed: *seed,
            a_seat: 0,
            a_on_play: g.starting_seat == 0,
            end: g.end.clone(),
            turns: g.turns,
            decisions: g.decisions,
        })
        .collect();
    for (seed, g) in &played {
        let r0 = match g.end {
            End3::Seat0 => Some(Res::W),
            End3::Seat1 => Some(Res::L),
            End3::Draw => Some(Res::D),
            End3::Unfinished => {
                unresolved.unfinished += 1;
                None
            }
            End3::EngineError => {
                unresolved.engine_errors += 1;
                if unresolved.samples.len() < 5 {
                    unresolved.samples.push((*seed, g.error.clone().unwrap_or_default()));
                }
                None
            }
        };
        seat0.add(r0);
        let flip = |r: Res| match r {
            Res::W => Res::L,
            Res::L => Res::W,
            Res::D => Res::D,
        };
        on_play.add(if g.starting_seat == 0 { r0 } else { r0.map(flip) });
    }
    let seat0_rate = seat0.interval();
    Control {
        deck: side.deck.name.clone(),
        hash: side.deck.hash.clone(),
        pilot: pilot::identity(side.pilot, pool),
        unit: "game1",
        games,
        seat0,
        // A control with most games unresolved checks nothing.
        pass: seat0.n() > 0
            && unresolved.total() * 10 <= games
            && seat0_rate.lo <= 0.5
            && 0.5 <= seat0_rate.hi,
        seat0_rate,
        on_play,
        on_play_rate: on_play.interval(),
        unresolved,
        board: None,
        digest: digest(&rows),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck(pool: &CardPool, name: &str) -> DeckIn {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/decks").join(name);
        load_deck(pool, &path).unwrap()
    }

    /// A layout file says which card is in which slot; an ordinary list
    /// only how many of each.
    #[test]
    fn a_layout_file_reads_slot_for_slot() {
        let pool = antikythera_dsl::builtin_pool();
        let names = |cs: &[CardRef]| cs.iter().map(|c| pool.get(*c).name.clone()).collect::<Vec<_>>();
        let lines = "2 Island\n1 Mountain\n1 Island\n2x Mountain\n\nsideboard\n1 Forest\n1 Island\n1 Forest\n";
        let plain = deck_from_text(&pool, "d", lines).unwrap();
        assert_eq!(names(&plain.main), ["Island", "Island", "Island", "Mountain", "Mountain", "Mountain"]);
        let laid = deck_from_text(&pool, "d", &format!("{LAYOUT_MARK}\n{lines}")).unwrap();
        assert_eq!(names(&laid.main), ["Island", "Island", "Mountain", "Island", "Mountain", "Mountain"]);
        assert_eq!(names(&laid.md.main), names(&laid.main));
        assert_eq!(names(&laid.md.sideboard), ["Forest", "Island", "Forest"]);
        // The same cards, another order: one list, two studies.
        assert_eq!(plain.hash, laid.hash);
        assert_ne!(plain.order, laid.order);
        // Written and read again, it is the same deck.
        let back = deck_from_text(&pool, "d", &laid.layout_text(&pool)).unwrap();
        assert_eq!((&back.main, &back.md.sideboard, &back.order), (&laid.main, &laid.md.sideboard, &laid.order));
        // The mark counts only on the first line.
        let late = deck_from_text(&pool, "d", &format!("{lines}{LAYOUT_MARK}\n")).unwrap();
        assert_eq!(late.main, plain.main);
    }

    /// The control that found greedy's seat bias, fixed in the fork (run
    /// with --release).
    #[test]
    fn azorius_control_passes_for_pilot_and_greedy() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let d = deck(&pool, "azorius-momo-a.txt");
        let games = if cfg!(debug_assertions) { 60 } else { 1000 };
        let pilot = run_control(&pool, &Side { deck: &d, pilot: "pilot" }, 1, games);
        assert!(pilot.pass, "{:?}", pilot.seat0_rate);
        if !cfg!(debug_assertions) {
            let greedy = run_control(&pool, &Side { deck: &d, pilot: "greedy" }, 1, games);
            assert!(greedy.pass, "{:?}", greedy.seat0_rate);
        }
    }

    /// Seat swapping puts each deck on the play exactly once per pair, and
    /// the digest repeats.
    #[test]
    fn pairs_balance_play_and_draw_and_repeat() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let (a, b) = (deck(&pool, "azorius-momo-a.txt"), deck(&pool, "mono-green-landfall.txt"));
        let (sa, sb) = (Side { deck: &a, pilot: "pilot" }, Side { deck: &b, pilot: "pilot" });
        let pairs = if cfg!(debug_assertions) { 10 } else { 100 };
        let s = run_matchup(&pool, &sa, &sb, 7, pairs, &Trust::default());
        let m = crate::matches::run_matchup(&pool, &sa, &sb, crate::board::Mode::None, [None, None], 7, pairs / 2, &Trust::default());
        assert!(m.replay_check.starts_with("ok"), "{}", m.replay_check);
        assert!(m.rows.iter().filter(|r| r.a_on_play).count() > 0);
        let mm = m.matches.unwrap();
        assert_eq!(mm.n() + m.unresolved.total(), pairs);
        let on_play = s.rows.iter().filter(|r| r.a_on_play).count();
        assert_eq!(on_play, pairs as usize);
        assert!(s.rows.chunks(2).all(|p| p[0].a_on_play != p[1].a_on_play));
        assert!(s.replay_check.starts_with("ok"), "{}", s.replay_check);
        let again = run_matchup(&pool, &sa, &sb, 7, pairs, &Trust::default());
        assert_eq!(s.digest, again.digest);
    }
}
