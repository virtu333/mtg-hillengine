//! `hillsim eval`: one scorecard for any player.
//!
//! A player is a pilot name: a built-in pilot, a trained one, or another
//! program (`ext:COMMAND`, see `ext`). The scorecard has two halves, and
//! both go through the same seat a study's pilot sits in.
//!
//! Graded decisions: the test positions (`positions/README.md`), each a
//! board with the play a strong player makes there. The score is the mean
//! share of seeds passed, by principle.
//!
//! Full games: the player pilots each deck of a small set against each
//! pilot of a fixed ladder, every ordered pair of decks, seat-swapped seed
//! pairs. The player holds each side of every pairing equally often, so a
//! deck's strength cancels and a player as good as the ladder pilot it
//! faces scores 50%. A rating puts the results against the whole ladder on
//! one scale (`eval/README.md`).
//!
//! Only development decks and public positions are scored here. Positions
//! from a held-out seat are scored with `--held`, once a round for each
//! player, as summary lines only; a ledger beside them keeps the rule.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use antikythera_agents::Agent;
use antikythera_core::card::CardPool;
use antikythera_core::decision::StepResult;
use antikythera_core::engine::{Engine, GameConfig};
use antikythera_core::state::GameResult;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::positions::{self, Agreed, Seat};
use crate::stats::{Interval, mean_interval};
use crate::study::{DeckIn, ENGINE_REV, MAX_DECISIONS};
use crate::{ext, pilot};

/// The decks of the full games when none are named: four development
/// decks, one of each way to play (creatures, tempo, midrange, control).
pub const DECKS: [&str; 4] = ["mono-green-landfall", "izzet-prowess", "dimir-midrange", "4c-control"];

/// Held out for calibration (`README.md`, "Calibration"): never a deck of
/// an eval's games.
pub const HELD_OUT: [&str; 6] = ["azorius-control", "dimir-control", "izzet-mission", "jund-sacrifice", "4c-sacrifice", "mono-red-aggro"];

/// Every seed an eval plays is below this. The self-play trainer sets bit
/// 63 of each training seed, so the two never meet.
pub const SEED_LIMIT: u64 = 1 << 40;

/// Elo points for one unit of log odds.
const ELO: f64 = 400.0 / std::f64::consts::LN_10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Win,
    Loss,
    Draw,
    Unfinished,
    Error,
}

/// One game with the player in `seat`. The log is kept when a seat is
/// another program, which is shown the events it may see.
fn game(pool: &Arc<CardPool>, decks: [&DeckIn; 2], pilots: [&str; 2], seat: usize, seed: u64) -> End {
    let config = GameConfig {
        decks: vec![decks[0].main.clone(), decks[1].main.clone()],
        starting_life: 20,
        seed,
        logging: pilots.iter().any(|p| p.starts_with("ext:")),
        ..GameConfig::default()
    };
    let agent_seeds = [seed.wrapping_mul(31).wrapping_add(1), seed.wrapping_mul(31).wrapping_add(2)];
    let run = catch_unwind(AssertUnwindSafe(|| {
        let mut engine = Engine::new(pool.clone(), &config);
        let mut agents: Vec<Box<dyn Agent>> = vec![pilot::by_name(pilots[0], agent_seeds[0]).expect("pilot checked"), pilot::by_name(pilots[1], agent_seeds[1]).expect("pilot checked")];
        let mut steps = 0u32;
        loop {
            let d = match engine.current() {
                StepResult::Over(r) => return Some(*r),
                StepResult::Decision(d) => d.clone(),
            };
            steps += 1;
            if steps > MAX_DECISIONS {
                return None;
            }
            let c = agents[d.player.index()].choose_in(&engine, &d);
            if engine.step(c).is_err() {
                panic!("illegal choice");
            }
        }
    }));
    match run {
        Ok(Some(GameResult::Win { winner })) => {
            if winner.index() == seat {
                End::Win
            } else {
                End::Loss
            }
        }
        Ok(Some(GameResult::Draw)) => End::Draw,
        Ok(None) => End::Unfinished,
        Err(_) => End::Error,
    }
}

/// The player's results against one ladder pilot.
#[derive(Serialize, Clone, Debug)]
pub struct Versus {
    pub opponent: String,
    pub games: u32,
    pub wins: u32,
    pub losses: u32,
    pub draws: u32,
    /// Games that hit the decision cap or broke: in no rate.
    pub unfinished: u32,
    pub errors: u32,
    /// Share of games won (a draw is half), with a 95% range over seed
    /// pairs.
    pub rate: Interval,
    /// The same on each deck the player piloted.
    pub by_deck: Vec<(String, u32, f64)>,
    /// Every game, in the order of its pairing, seed pair and seat.
    #[serde(rename = "game_list")]
    pub games_played: Vec<GameLine>,
    #[serde(skip)]
    pair_scores: Vec<f64>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Rating {
    /// Elo points, `random` at 0.
    pub elo: f64,
    pub lo: f64,
    pub hi: f64,
    /// The ladder's ratings the player's was fitted against.
    pub ladder: Vec<(String, f64)>,
    pub note: String,
}

#[derive(Serialize)]
pub struct Matches {
    pub decks: Vec<String>,
    pub pairs: u32,
    pub seed: u64,
    pub versus: Vec<Versus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<Rating>,
}

/// A ladder's ratings, fitted once from its own round robin
/// (`hillsim eval --fit-ladder`).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LadderFile {
    pub engine: String,
    pub decks: Vec<String>,
    pub pairs: u32,
    pub seed: u64,
    /// Elo points, the first pilot at 0.
    pub ratings: Vec<(String, f64)>,
    /// Row pilot's share of games won against the column pilot.
    pub rates: Vec<(String, String, f64, u32)>,
}

struct Cell {
    opponent: usize,
    a: usize,
    b: usize,
}

/// One game of a scorecard, for comparing two players deal by deal.
#[derive(Serialize, Clone, Debug)]
pub struct GameLine {
    /// The deck the player piloted, and the one it faced.
    pub deck: String,
    pub against: String,
    pub seed: u64,
    /// The player's seat, 0 or 1.
    pub seat: u8,
    /// `win`, `loss`, `draw`, `unfinished` or `error`, for the player.
    pub end: &'static str,
}

/// `player` against each of `opponents`: every ordered pair of decks, the
/// player on the first, `pairs` seat-swapped seed pairs. With `split`
/// above 0 the first `split` decks are one group and the rest another,
/// and only a deck of one against a deck of the other is played (both
/// ways round).
pub fn versus(pool: &Arc<CardPool>, player: &str, opponents: &[String], decks: &[DeckIn], split: usize, pairs: u32, seed: u64) -> Vec<Versus> {
    let n = decks.len();
    let mut cells = Vec::new();
    for o in 0..opponents.len() {
        for a in 0..n {
            for b in 0..n {
                if split == 0 || (a < split) != (b < split) {
                    cells.push(Cell { opponent: o, a, b });
                }
            }
        }
    }
    let jobs: Vec<(usize, u64)> = (0..cells.len()).flat_map(|c| (0..u64::from(pairs) * 2).map(move |k| (c, k))).collect();
    let ends: Vec<(usize, u64, End)> = jobs
        .par_iter()
        .map(|&(c, k)| {
            let cell = &cells[c];
            // Each opponent and each pairing of decks has its own run of
            // seeds: a player that remembers a game learns nothing about
            // the deals of another.
            let s = seed + ((cell.opponent as u64) << 30) + (((cell.a * n + cell.b) as u64) << 20) + k / 2;
            let seat = (k % 2) as usize;
            let end = if seat == 0 {
                game(pool, [&decks[cell.a], &decks[cell.b]], [player, &opponents[cell.opponent]], 0, s)
            } else {
                game(pool, [&decks[cell.b], &decks[cell.a]], [&opponents[cell.opponent], player], 1, s)
            };
            // A run with a slow player can be read while it plays.
            if let Ok(path) = std::env::var("HILLSIM_EVAL_LOG") {
                use std::io::Write as _;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                    let _ = writeln!(f, "{}", serde_json::json!({"player": player, "opponent": opponents[cell.opponent], "deck": decks[cell.a].name, "against": decks[cell.b].name, "seed": s, "seat": seat, "end": format!("{end:?}")}));
                }
            }
            (c, k, end)
        })
        .collect();
    opponents
        .iter()
        .enumerate()
        .map(|(o, name)| {
            let mut v = Versus { opponent: name.clone(), games: 0, wins: 0, losses: 0, draws: 0, unfinished: 0, errors: 0, rate: Interval::default(), by_deck: Vec::new(), games_played: Vec::new(), pair_scores: Vec::new() };
            let mut deck_scores: Vec<(f64, u32)> = vec![(0.0, 0); n];
            let score = |e: End| match e {
                End::Win => Some(1.0),
                End::Draw => Some(0.5),
                End::Loss => Some(0.0),
                End::Unfinished | End::Error => None,
            };
            for (c, cell) in cells.iter().enumerate().filter(|(_, cell)| cell.opponent == o) {
                let of: Vec<&(usize, u64, End)> = ends.iter().filter(|(cc, _, _)| *cc == c).collect();
                for pair in 0..u64::from(pairs) {
                    let two: Vec<Option<f64>> = of.iter().filter(|(_, k, _)| k / 2 == pair).map(|(_, _, e)| score(*e)).collect();
                    for (_, k, e) in of.iter().filter(|(_, k, _)| k / 2 == pair) {
                        v.games += 1;
                        v.games_played.push(GameLine {
                            deck: decks[cell.a].name.clone(),
                            against: decks[cell.b].name.clone(),
                            seed: seed + ((cell.opponent as u64) << 30) + (((cell.a * n + cell.b) as u64) << 20) + pair,
                            seat: (k % 2) as u8,
                            end: match e {
                                End::Win => "win",
                                End::Loss => "loss",
                                End::Draw => "draw",
                                End::Unfinished => "unfinished",
                                End::Error => "error",
                            },
                        });
                        match e {
                            End::Win => v.wins += 1,
                            End::Loss => v.losses += 1,
                            End::Draw => v.draws += 1,
                            End::Unfinished => v.unfinished += 1,
                            End::Error => v.errors += 1,
                        }
                        if let Some(s) = score(*e) {
                            deck_scores[cell.a].0 += s;
                            deck_scores[cell.a].1 += 1;
                        }
                    }
                    if two.len() == 2 && two.iter().all(Option::is_some) {
                        v.pair_scores.push(two.iter().flatten().sum::<f64>() / 2.0);
                    }
                }
            }
            v.rate = mean_interval(&v.pair_scores);
            v.by_deck = decks.iter().zip(&deck_scores).map(|(d, (s, g))| (d.name.clone(), *g, if *g == 0 { f64::NAN } else { 100.0 * s / f64::from(*g) })).collect();
            v
        })
        .collect()
}

/// Bradley-Terry strengths of a round robin, as Elo points with the first
/// pilot at 0. `wins[i][j]` is what `i` scored against `j` in `games[i][j]`
/// games. Half a win and half a loss are added to every pairing, so a
/// pilot that never wins still gets a finite rating.
fn fit_round_robin(wins: &[Vec<f64>], games: &[Vec<f64>]) -> Vec<f64> {
    let n = wins.len();
    let mut r = vec![0.0f64; n];
    for _ in 0..20_000 {
        let mut next = r.clone();
        for i in 1..n {
            // Newton step on the log-likelihood in r[i].
            let (mut grad, mut hess) = (0.0, 0.0);
            for j in 0..n {
                if i == j || games[i][j] <= 0.0 {
                    continue;
                }
                let p = 1.0 / (1.0 + ((r[j] - r[i]) / ELO).exp());
                let g = games[i][j] + 1.0;
                grad += (wins[i][j] + 0.5 - g * p) / ELO;
                hess += g * p * (1.0 - p) / (ELO * ELO);
            }
            if hess > 0.0 {
                next[i] = r[i] + (grad / hess).clamp(-200.0, 200.0);
            }
        }
        let moved = next.iter().zip(&r).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        r = next;
        if moved < 1e-6 {
            break;
        }
    }
    r
}

/// The rating at which the player's results against the ladder are most
/// likely, the ladder's ratings fixed, with a 95% range from the
/// likelihood's curvature. Half a win and half a loss against each ladder
/// pilot are added, as in the ladder's own fit.
fn fit_player(versus: &[Versus], ladder: &[(String, f64)]) -> Option<(f64, f64)> {
    let rows: Vec<(f64, f64, f64)> = versus
        .iter()
        .filter_map(|v| {
            let anchor = ladder.iter().find(|(n, _)| *n == v.opponent)?.1;
            let n = f64::from(v.wins + v.losses + v.draws);
            (n > 0.0).then(|| (anchor, f64::from(v.wins) + 0.5 * f64::from(v.draws) + 0.5, n + 1.0))
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let mut r = rows.iter().map(|x| x.0).sum::<f64>() / rows.len() as f64;
    let mut hess = 0.0;
    for _ in 0..500 {
        let mut grad = 0.0;
        hess = 0.0;
        for (anchor, w, g) in &rows {
            let p = 1.0 / (1.0 + ((anchor - r) / ELO).exp());
            grad += (w - g * p) / ELO;
            hess += g * p * (1.0 - p) / (ELO * ELO);
        }
        if hess <= 0.0 {
            break;
        }
        let step = (grad / hess).clamp(-200.0, 200.0);
        r += step;
        if step.abs() < 1e-6 {
            break;
        }
    }
    let half = if hess > 0.0 { 1.96 / hess.sqrt() } else { f64::INFINITY };
    Some((r, half))
}

/// Play the ladder's round robin and fit its ratings.
pub fn fit_ladder(pool: &Arc<CardPool>, ladder: &[String], decks: &[DeckIn], pairs: u32, seed: u64) -> Result<LadderFile, String> {
    if pairs == 0 || ladder.len() < 2 || decks.is_empty() {
        return Err("fitting a ladder needs --pairs above 0, two or more pilots and a deck".into());
    }
    let n = ladder.len();
    let mut wins = vec![vec![0.0; n]; n];
    let mut games = vec![vec![0.0; n]; n];
    let mut rates = Vec::new();
    for i in 0..n {
        // Each pilot against those after it: the pairing's other half is
        // the same games seen from the other side.
        let later: Vec<String> = ladder[i + 1..].to_vec();
        if later.is_empty() {
            continue;
        }
        for (k, v) in versus(pool, &ladder[i], &later, decks, 0, pairs, seed).into_iter().enumerate() {
            let j = i + 1 + k;
            let g = f64::from(v.wins + v.losses + v.draws);
            let w = f64::from(v.wins) + 0.5 * f64::from(v.draws);
            wins[i][j] = w;
            wins[j][i] = g - w;
            games[i][j] = g;
            games[j][i] = g;
            if g <= 0.0 {
                return Err(format!("{} against {} finished no game: no ladder was written", ladder[i], ladder[j]));
            }
            rates.push((ladder[i].clone(), ladder[j].clone(), w / g, v.games));
        }
    }
    let r = fit_round_robin(&wins, &games);
    Ok(LadderFile { engine: ENGINE_REV.to_string(), decks: decks.iter().map(|d| d.name.clone()).collect(), pairs, seed, ratings: ladder.iter().cloned().zip(r).collect(), rates })
}

#[derive(Serialize)]
pub struct Decisions {
    pub positions: usize,
    pub seeds: u32,
    /// Mean share of seeds passed, in percent.
    pub score: f64,
    pub always: usize,
    pub sometimes: usize,
    pub never: usize,
    pub by_principle: Vec<(String, usize, f64)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub agreement: Vec<(String, usize, Agreed)>,
    /// Each position's name, seeds passed and seeds played. Left out for a
    /// held-out set.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<(String, u32, u32)>,
    pub errors: usize,
}

fn decisions(report: &positions::Report, rows: bool) -> Decisions {
    Decisions {
        positions: report.positions,
        seeds: report.seeds,
        score: report.score,
        always: report.always,
        sometimes: report.sometimes,
        never: report.never,
        by_principle: report.by_principle.clone(),
        agreement: report.agreement.clone(),
        rows: if rows { report.rows.iter().map(|r| (r.name.clone(), r.passes, r.runs)).collect() } else { Vec::new() },
        errors: report.rows.iter().filter(|r| r.error.is_some()).count(),
    }
}

#[derive(Serialize)]
pub struct Faults {
    /// Decisions another program was asked, and the answers that were
    /// late, unreadable or out of range (the first option was taken).
    pub asked: u64,
    pub faults: u64,
}

#[derive(Serialize)]
pub struct Scorecard {
    pub tool: &'static str,
    pub engine: &'static str,
    pub player: String,
    /// The player's name with the hash of any weights it reads.
    pub identity: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decisions: Option<Decisions>,
    /// Positions from recorded games (development seats).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded: Option<Decisions>,
    /// Positions of a held-out seat: summary only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<Decisions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matches: Option<Matches>,
    pub faults: Faults,
    pub seconds: f64,
}

pub struct Options<'a> {
    pub player: &'a str,
    pub positions: &'a [PathBuf],
    pub recorded: &'a [PathBuf],
    pub held: &'a [PathBuf],
    pub round: Option<&'a str>,
    pub foe: &'a str,
    pub seeds: u32,
    pub decks: &'a [DeckIn],
    /// Above 0: the first `split` decks only play the others (`versus`).
    pub split: usize,
    pub ladder: &'a [String],
    pub ladder_file: Option<&'a Path>,
    pub pairs: u32,
    pub seed: u64,
}

fn load(pool: &Arc<CardPool>, paths: &[PathBuf]) -> Result<Vec<positions::Position>, String> {
    let all = positions::load(paths)?;
    positions::validate(pool, &all)?;
    Ok(all)
}

/// One line of the ledger of held-out scorings.
#[derive(Serialize, Deserialize)]
struct HeldLine {
    round: String,
    identity: String,
    positions: usize,
    /// Not a number in the line written as a scoring starts.
    #[serde(deserialize_with = "nan_if_null")]
    score: f64,
    /// False in the line written as a scoring starts.
    #[serde(default)]
    done: bool,
}

fn nan_if_null<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(f64::NAN))
}

fn ledger_path(held: &[PathBuf]) -> PathBuf {
    let first = &held[0];
    let dir = if first.is_dir() { first.clone() } else { first.parent().map(Path::to_path_buf).unwrap_or_default() };
    dir.join("eval-ledger.jsonl")
}

/// Refuse a second scoring of the held-out positions by the same player
/// in the same round.
fn held_allowed(held: &[PathBuf], round: &str, identity: &str) -> Result<(), String> {
    let path = ledger_path(held);
    let Ok(text) = std::fs::read_to_string(&path) else { return Ok(()) };
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let l: HeldLine = serde_json::from_str(line).map_err(|e| format!("{}: {e}", path.display()))?;
        if l.round == round && l.identity == identity {
            let what = if l.done { format!("{:.0}%", l.score) } else { "a scoring that was started".to_string() };
            return Err(format!("{identity} was already scored on these held-out positions in round \"{round}\" ({what}, {}): once a round", path.display()));
        }
    }
    Ok(())
}

pub fn run(pool: &Arc<CardPool>, o: &Options) -> Result<Scorecard, String> {
    let started = std::time::Instant::now();
    pilot::check(o.player, pool)?;
    pilot::check(o.foe, pool)?;
    for p in o.ladder {
        pilot::check(p, pool)?;
    }
    for d in o.decks {
        if HELD_OUT.contains(&d.name.as_str()) {
            return Err(format!("{} is held out for calibration: an eval plays development decks only", d.name));
        }
    }
    if o.decks.len() > 16 || o.ladder.len() > 512 {
        return Err("an eval takes at most 16 decks and 512 ladder pilots".into());
    }
    if o.seed.saturating_add(1 << 39) >= SEED_LIMIT {
        return Err(format!("--seed is too high: an eval's seeds stay below {SEED_LIMIT}, apart from training seeds"));
    }
    let identity = pilot::identity(o.player, pool);
    let seat = Seat::Pilot(o.player);
    let graded = |paths: &[PathBuf], rows: bool| -> Result<Option<Decisions>, String> {
        if paths.is_empty() {
            return Ok(None);
        }
        let all = load(pool, paths)?;
        Ok(Some(decisions(&positions::run(pool, &all, &seat, o.foe, o.seeds, o.seed), rows)))
    };
    let held = if o.held.is_empty() {
        None
    } else {
        let round = o.round.ok_or("--held needs --round NAME: held-out positions are scored once a round")?;
        let same = |a: &PathBuf, b: &PathBuf| a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y || x.starts_with(&y) || y.starts_with(&x));
        if o.held.iter().any(|h| o.positions.iter().chain(o.recorded).any(|p| same(h, p))) {
            return Err("held-out positions can't also be given as --positions or --recorded: those print each position".into());
        }
        held_allowed(o.held, round, &identity)?;
        // The scoring is written down before it starts: a player has seen
        // the positions once it has played them, whether or not the run
        // finished. The score is appended after it.
        let append = |line: &HeldLine| -> Result<(), String> {
            use std::io::Write as _;
            let path = ledger_path(o.held);
            let text = serde_json::to_string(line).map_err(|e| e.to_string())?;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            writeln!(f, "{text}").map_err(|e| format!("{}: {e}", path.display()))
        };
        append(&HeldLine { round: round.to_string(), identity: identity.clone(), positions: 0, score: f64::NAN, done: false })?;
        let d = graded(o.held, false)?.expect("paths given");
        append(&HeldLine { round: round.to_string(), identity: identity.clone(), positions: d.positions, score: d.score, done: true })?;
        Some(d)
    };
    let decisions = graded(o.positions, true)?;
    let recorded = graded(o.recorded, true)?;
    let matches = if o.pairs == 0 || o.ladder.is_empty() || o.decks.is_empty() {
        None
    } else {
        let versus = versus(pool, o.player, o.ladder, o.decks, o.split, o.pairs, o.seed);
        let rating = match o.ladder_file {
            None => None,
            Some(path) => {
                let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
                let file: LadderFile = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
                let names: Vec<String> = o.decks.iter().map(|d| d.name.clone()).collect();
                let note = if file.decks == names { String::new() } else { format!("the ladder was rated on other decks ({}): read the rating as rough", file.decks.join(", ")) };
                fit_player(&versus, &file.ratings).map(|(elo, half)| Rating { elo, lo: elo - half, hi: elo + half, ladder: file.ratings.clone(), note })
            }
        };
        Some(Matches { decks: o.decks.iter().map(|d| d.name.clone()).collect(), pairs: o.pairs, seed: o.seed, versus, rating })
    };
    let (asked, faults) = ext::counts();
    Ok(Scorecard { tool: concat!("hillsim ", env!("CARGO_PKG_VERSION")), engine: ENGINE_REV, player: o.player.to_string(), identity, decisions, recorded, held, matches, faults: Faults { asked, faults }, seconds: started.elapsed().as_secs_f64() })
}

fn print_decisions(title: &str, d: &Decisions) {
    println!("{title}: {:.0}% ({} positions, {} seeds each: {} always, {} sometimes, {} never)", d.score, d.positions, d.seeds, d.always, d.sometimes, d.never);
    for (name, n, mean) in &d.by_principle {
        println!("  {name:<32} {n:>3} positions  {mean:>5.0}%");
    }
    for (name, n, a) in &d.agreement {
        println!("  against the plays made, {name} ({n}): {}", a.told());
    }
    if d.errors > 0 {
        println!("  {} positions had a run that broke (counted as not passed)", d.errors);
    }
}

pub fn print(s: &Scorecard) {
    println!("Scorecard for {} (engine {})", s.identity, s.engine);
    println!();
    if let Some(d) = &s.decisions {
        print_decisions("Graded decisions", d);
        println!();
    }
    if let Some(d) = &s.recorded {
        print_decisions("Recorded games", d);
        println!();
    }
    if let Some(d) = &s.held {
        print_decisions("Held-out positions (this round's one scoring)", d);
        println!();
    }
    if let Some(m) = &s.matches {
        println!("Full games on {} ({} seed pairs a pairing of decks, both sides of each):", m.decks.join(", "), m.pairs);
        for v in &m.versus {
            let broke = if v.unfinished + v.errors > 0 { format!(", {} unfinished, {} broke", v.unfinished, v.errors) } else { String::new() };
            println!("  vs {:<14} {:>5.1}%  ({:.1} to {:.1})  {}-{}-{} in {} games{broke}", v.opponent, 100.0 * v.rate.p, 100.0 * v.rate.lo, 100.0 * v.rate.hi, v.wins, v.losses, v.draws, v.games);
        }
        if let Some(r) = &m.rating {
            println!("  rating {:.0} ({:.0} to {:.0}); ladder: {}", r.elo, r.lo, r.hi, r.ladder.iter().map(|(n, e)| format!("{n} {e:.0}")).collect::<Vec<_>>().join(", "));
            if !r.note.is_empty() {
                println!("  note: {}", r.note);
            }
        }
        println!();
    }
    if s.faults.asked > 0 {
        println!("The program was asked {} decisions and gave {} unusable answers (first option taken).", s.faults.asked, s.faults.faults);
    }
    println!("{:.0} s", s.seconds);
}

pub fn print_ladder(l: &LadderFile) {
    println!("Ladder on {} ({} seed pairs a pairing):", l.decks.join(", "), l.pairs);
    for (name, elo) in &l.ratings {
        println!("  {name:<14} {elo:>6.0}");
    }
    for (a, b, rate, games) in &l.rates {
        println!("  {a} vs {b}: {:.1}% of {games} games", 100.0 * rate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(opponent: &str, wins: u32, losses: u32) -> Versus {
        Versus { opponent: opponent.into(), games: wins + losses, wins, losses, draws: 0, unfinished: 0, errors: 0, rate: Interval::default(), by_deck: Vec::new(), games_played: Vec::new(), pair_scores: Vec::new() }
    }

    #[test]
    fn a_player_even_with_an_anchor_gets_its_rating() {
        let ladder = vec![("weak".to_string(), 0.0), ("strong".to_string(), 400.0)];
        let (r, half) = fit_player(&[v("strong", 500, 500)], &ladder).unwrap();
        assert!((r - 400.0).abs() < 1.0, "{r}");
        assert!(half > 5.0 && half < 40.0, "{half}");
    }

    #[test]
    fn ten_to_one_odds_are_four_hundred_points() {
        let ladder = vec![("weak".to_string(), 0.0)];
        let (r, _) = fit_player(&[v("weak", 10_000, 1_000)], &ladder).unwrap();
        assert!((r - 400.0).abs() < 2.0, "{r}");
    }

    #[test]
    fn a_round_robin_orders_pilots_by_their_results() {
        // b beats a 3 in 4, c beats b 3 in 4, c beats a 9 in 10.
        let wins = vec![vec![0.0, 250.0, 100.0], vec![750.0, 0.0, 250.0], vec![900.0, 750.0, 0.0]];
        let games = vec![vec![0.0, 1000.0, 1000.0], vec![1000.0, 0.0, 1000.0], vec![1000.0, 1000.0, 0.0]];
        let r = fit_round_robin(&wins, &games);
        assert!(r[0] == 0.0 && r[1] > 150.0 && r[1] < 230.0 && r[2] > 340.0 && r[2] < 420.0, "{r:?}");
    }

    #[test]
    fn a_winless_player_still_gets_a_finite_rating() {
        let ladder = vec![("weak".to_string(), 0.0)];
        let (r, half) = fit_player(&[v("weak", 0, 40)], &ladder).unwrap();
        assert!(r.is_finite() && r < -400.0 && half.is_finite(), "{r} {half}");
    }

    fn decks(pool: &CardPool, names: &[&str]) -> Vec<DeckIn> {
        names.iter().map(|n| crate::study::load_deck(pool, &Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/decks/meta-2026-12-14").join(format!("{n}.txt"))).unwrap()).collect()
    }

    fn record(v: &[Versus]) -> Vec<(u32, u32, u32, u32, u32)> {
        v.iter().map(|v| (v.wins, v.losses, v.draws, v.unfinished, v.errors)).collect()
    }

    /// A program that always answers 0 plays the same games as the pilot
    /// that always takes the first option, and so does one whose answers
    /// can't be used, each of which is counted as a fault.
    #[test]
    fn a_program_in_the_seat_plays_whole_games_and_bad_answers_are_counted() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let decks = decks(&pool, &["mono-green-landfall", "izzet-prowess"]);
        let ladder = vec!["greedy".to_string()];
        let first = versus(&pool, "first", &ladder, &decks, 0, 1, 7);
        assert_eq!(first[0].games, 8);
        assert_eq!(first[0].errors + first[0].unfinished, 0);
        let zero = versus(&pool, "ext:while read line; do echo '{\"choice\": 0}'; done", &ladder, &decks, 0, 1, 7);
        assert_eq!(record(&zero), record(&first));
        let before = ext::counts().1;
        for bad in ["ext:while read line; do echo nonsense; done", "ext:while read line; do echo '{\"choice\": 9999}'; done", "ext:true"] {
            let got = versus(&pool, bad, &ladder, &decks, 0, 1, 7);
            assert_eq!(record(&got), record(&first), "{bad}");
        }
        assert!(ext::counts().1 >= before + 24, "faults were not counted");
        // A line printed before any question (a banner) is thrown away
        // and counted; the answers after it still go to their questions.
        let banner = versus(&pool, "ext:echo hello; while read line; do echo '{\"choice\": 0}'; done", &ladder, &decks, 0, 1, 7);
        assert_eq!(record(&banner), record(&first));
    }

    #[test]
    fn a_player_as_good_as_its_opponent_scores_about_half() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let decks = decks(&pool, &["mono-green-landfall", "izzet-prowess"]);
        let v = versus(&pool, "greedy", &["greedy".to_string()], &decks, 0, 25, 1);
        assert_eq!(v[0].games, 200);
        assert!(v[0].rate.p > 0.38 && v[0].rate.p < 0.62, "{:?}", v[0].rate);
        // The same call plays the same games.
        assert_eq!(record(&v), record(&versus(&pool, "greedy", &["greedy".to_string()], &decks, 0, 25, 1)));
    }

    fn options<'a>(player: &'a str, held: &'a [PathBuf], round: Option<&'a str>, decks: &'a [DeckIn], ladder: &'a [String]) -> Options<'a> {
        Options { player, positions: &[], recorded: &[], held, round, foe: "greedy", seeds: 1, decks, split: 0, ladder, ladder_file: None, pairs: 0, seed: 1 }
    }

    #[test]
    fn held_out_positions_are_scored_once_a_round_and_without_their_rows() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let dir = std::env::temp_dir().join(format!("hillsim-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("positions/tempo.pos"), dir.join("tempo.pos")).unwrap();
        let held = vec![dir.clone()];
        assert!(run(&pool, &options("greedy", &held, None, &[], &[])).is_err(), "no round named");
        let card = run(&pool, &options("greedy", &held, Some("r1"), &[], &[])).unwrap();
        let d = card.held.unwrap();
        assert!(d.positions > 0 && d.rows.is_empty());
        let again = run(&pool, &options("greedy", &held, Some("r1"), &[], &[])).err().unwrap();
        assert!(again.contains("once a round"), "{again}");
        // A scoring that was started counts, finished or not.
        std::fs::write(dir.join("eval-ledger.jsonl"), "{\"round\":\"r9\",\"identity\":\"greedy\",\"positions\":0,\"score\":null,\"done\":false}\n").unwrap();
        assert!(run(&pool, &options("greedy", &held, Some("r9"), &[], &[])).is_err());
        let mut both = options("first", &held, Some("r9"), &[], &[]);
        both.positions = &held;
        assert!(run(&pool, &both).is_err(), "held positions given as --positions too");
        // Another player, or the next round, may be scored.
        assert!(run(&pool, &options("first", &held, Some("r1"), &[], &[])).is_ok());
        assert!(run(&pool, &options("greedy", &held, Some("r2"), &[], &[])).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn split_decks_only_play_across_the_split_and_both_ways_round() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let decks = decks(&pool, &["izzet-prowess", "mono-green-landfall", "selesnya-landfall"]);
        let v = versus(&pool, "greedy", &["greedy".to_string()], &decks, 1, 1, 1);
        let mut cells: Vec<(String, String)> = v[0].games_played.iter().map(|g| (g.deck.clone(), g.against.clone())).collect();
        cells.dedup();
        assert_eq!(cells.len(), 4, "{cells:?}");
        assert!(cells.iter().all(|(a, b)| (a == "izzet-prowess") != (b == "izzet-prowess")));
        assert_eq!(v[0].games, 8);
        assert_eq!(v[0].games_played.iter().filter(|g| g.end == "win").count() as u32, v[0].wins);
    }

    #[test]
    fn a_held_out_deck_is_refused() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let decks = decks(&pool, &["dimir-control", "izzet-prowess"]);
        let ladder = vec!["greedy".to_string()];
        let mut o = options("greedy", &[], None, &decks, &ladder);
        o.pairs = 1;
        let e = run(&pool, &o).err().unwrap();
        assert!(e.contains("held out"), "{e}");
    }
}
