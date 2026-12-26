//! hillsim: simulated matchups for the team's decks on Antikythera.
//!
//! `hillsim run A.txt B.txt [C.txt ...]` plays every pairing of the decks
//! with seat-swapped seed pairs, runs an identical-list control for each
//! deck, prints a table and writes a JSON report the workspace can ingest.

mod board;
mod cards;
mod compare;
mod diag;
mod duel;
mod eval;
mod ext;
mod policy;
mod positions;
mod profile;
mod real;
mod role;
mod scorecard;
mod search;
mod train;
mod value;
mod matches;
mod net;
mod selfplay;
mod pilot;
mod play;
mod stats;
mod strat;
mod study;
mod trust;
#[cfg(test)]
mod seam;
#[cfg(test)]
mod testing;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use clap::{Parser, Subcommand};
use rayon::prelude::*;
use serde::Serialize;
use sha2::{Digest, Sha256};

// Lookaheads copy and drop game states by the million across threads;
// mimalloc's per-thread heaps beat the system allocator there. Allocation
// order decides no result, so studies replay the same.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use study::{Control, ENGINE_REV, Side, Study};
use trust::Trust;

#[derive(Parser)]
#[command(name = "hillsim", version, about = "Simulated matchups on Antikythera")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Play every pairing of two or more decks, plus a control per deck.
    Run {
        /// Deck files (Arena/MTGO text). The file name is the deck's name.
        #[arg(required = true, num_args = 2..)]
        decks: Vec<PathBuf>,
        /// bo3 (best-of-three matches, the spec's unit) or game1.
        #[arg(long, default_value = "bo3", value_parser = ["bo3", "game1"])]
        unit: String,
        /// Seed pairs per pairing: two matches (or games), each deck on the
        /// play in game 1 of one. 200 pairs give about plus or minus 5 points,
        /// 1,200 about plus or minus 2.
        #[arg(long, default_value_t = 200)]
        pairs: u32,
        /// The run's seed. Each pairing's pairs use its own run of seeds, the
        /// first one this seed plus an offset from the two deck names (the
        /// study's base_seed); controls use seed, seed+1, ...
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Pilot for every deck: skilled (lookahead on a rule policy, about
        /// a core-second a match), skilled-fast (the rule policy alone), the
        /// older one-step pilot and pilot-aggro, greedy, random, mcts:N.
        #[arg(long, default_value = "skilled")]
        pilot: String,
        /// Pilot for one deck, as NAME=PILOT (NAME is the file name without .txt).
        #[arg(long = "pilot-for", value_name = "NAME=PILOT")]
        pilot_for: Vec<String>,
        /// Matches (or games) in each deck's identical-list control (0 to skip).
        #[arg(long, default_value_t = 400)]
        controls: u32,
        /// At most this many pairs per study in the replay check (by
        /// default a tenth of the pairs, up to 50 in game 1 and 20 in best
        /// of three). 0 skips it; the digest still lets a rerun check.
        #[arg(long = "replay-pairs")]
        replay_pairs: Option<usize>,
        /// Card trust file (tab-separated name, status, note).
        #[arg(long)]
        trust: Option<PathBuf>,
        /// Where to write the JSON report.
        #[arg(long, default_value = "hillsim-report.json")]
        out: PathBuf,
        /// Also write every game as CSV next to the report.
        #[arg(long)]
        games_csv: bool,
        /// Worker threads (default: all cores).
        #[arg(long)]
        threads: Option<usize>,
        /// Sideboarding in games 2 and 3: guides (a frozen workspace guide
        /// where one fits the list, else the default plan), default (the
        /// default plan for every deck) or none.
        #[arg(long, default_value = "guides", value_parser = ["guides", "default", "none"])]
        board: String,
        /// Guide file from the workspace (`npm run sim:guides`). Repeatable.
        #[arg(long = "guides")]
        guides: Vec<PathBuf>,
        /// Threat and engine copies the default plan may take out (0: only
        /// situational cards go out).
        #[arg(long = "core-outs", default_value_t = board::DEFAULT_CORE_OUTS)]
        core_outs: usize,
    },
    /// Print one game 1 between two decks, turn by turn (a diagnostic).
    Trace {
        #[arg(required = true, num_args = 2)]
        decks: Vec<PathBuf>,
        #[arg(long, default_value = "skilled")]
        pilot: String,
        #[arg(long = "pilot-for", value_name = "NAME=PILOT")]
        pilot_for: Vec<String>,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Print the second game of the study pair with this seed: the decks
        /// swap seats (the second deck named is P1).
        #[arg(long)]
        second: bool,
        /// Seat on the play (0 or 1); the engine flips from the seed otherwise.
        #[arg(long)]
        on_play: Option<usize>,
        /// Also print passes, taps and steps.
        #[arg(long)]
        verbose: bool,
        /// Also print what each lookahead of a skilled pilot weighed.
        #[arg(long)]
        explain: bool,
    },
    /// Play one seat of a game 1 by hand against a pilot, seeing only what
    /// that seat may see. Each call replays the game with the answers in
    /// the file and stops at the first decision without one.
    Play {
        #[arg(required = true, num_args = 2)]
        decks: Vec<PathBuf>,
        /// The deck played by hand: its file name without `.txt`.
        #[arg(long)]
        me: String,
        /// The file of answers so far: option numbers (from 1) or `p` for
        /// the pilot's own choice, `#` starts a note. A missing file is empty.
        #[arg(long)]
        answers: PathBuf,
        #[arg(long, default_value = "skilled")]
        pilot: String,
        #[arg(long = "pilot-for", value_name = "NAME=PILOT")]
        pilot_for: Vec<String>,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// The second game of the study pair with this seed, as in `trace`.
        #[arg(long)]
        second: bool,
        #[arg(long)]
        on_play: Option<usize>,
        /// Write the decisions the deck's own pilot would have answered
        /// differently to this file.
        #[arg(long)]
        shadow: Option<PathBuf>,
        /// Print everything the seat has seen so far, not only what is new.
        #[arg(long = "whole-log")]
        whole_log: bool,
        /// Print the cards of both lists with their text, and stop.
        #[arg(long)]
        oracle: bool,
    },
    /// Play one game from both seats by hand, each seat by its own player
    /// that sees only what its seat may see. DIR holds `game.json`
    /// (`{"decks": [SEAT0, SEAT1], "seed": N, "on_play": 0 or 1}`) and the
    /// record of the game. A seat's call answers its open decision and
    /// returns with its next one.
    Duel {
        dir: PathBuf,
        /// The seat, 0 or 1.
        seat: usize,
        /// The answers: an option's number or part of its text, a standing
        /// pass (pt pc pa pb pm pe om oc oa oe pn, with + to stop for
        /// abilities too), or `hold` after an answer.
        answers: Vec<String>,
        #[arg(long, default_value = "")]
        note: String,
        /// Seconds to wait for the other seat before giving the call back.
        #[arg(long, default_value_t = 570)]
        wait: u64,
        /// Refuse an answer that comes within this many milliseconds of the
        /// decision it would answer: its player can't have read it.
        #[arg(long, default_value_t = 1500)]
        quick: u64,
        /// Serve the calls of every game directory under DIR, left there as
        /// `seatK.ask` files, until stopped.
        #[arg(long)]
        serve: bool,
        /// Print the seat's decisions so far as it saw them, and stop.
        #[arg(long)]
        review: bool,
        /// With --review, say how the game ended.
        #[arg(long)]
        result: bool,
        /// Play this decision (numbered as in --review) out with a pilot in
        /// both seats, once for each of --options, and print the win rates.
        #[arg(long)]
        check: Option<usize>,
        /// The option numbers to compare with the player's own (all when
        /// left out); 0 is the pilot's choice.
        #[arg(long, value_delimiter = ',')]
        options: Vec<usize>,
        #[arg(long, default_value_t = 200)]
        playouts: u64,
        #[arg(long, default_value = "skilled")]
        pilot: String,
    },
    /// Play game 1s between two decks and print what each deck's cards did
    /// (a diagnostic).
    Usage {
        #[arg(required = true, num_args = 2)]
        decks: Vec<PathBuf>,
        #[arg(long, default_value = "skilled")]
        pilot: String,
        #[arg(long = "pilot-for", value_name = "NAME=PILOT")]
        pilot_for: Vec<String>,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long, default_value_t = 400)]
        games: u32,
        /// Also print where each deck's lookahead chose something else
        /// than its rule policy would have
        #[arg(long)]
        overrules: bool,
        #[arg(long)]
        threads: Option<usize>,
    },
    /// List the cards a pilot has and never casts: play game 1s between
    /// every two of the decks with the rule policy alone, and print each
    /// deck's nonland cards cast in few of the games it saw them. A card
    /// near 0% is usually one whose text the rules misread.
    Uncast {
        #[arg(required = true, num_args = 2..)]
        decks: Vec<PathBuf>,
        #[arg(long, default_value = "skilled-fast")]
        pilot: String,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Games per pair of decks.
        #[arg(long, default_value_t = 60)]
        games: u32,
        /// List cards cast in at most this share (percent) of the copies seen.
        #[arg(long, default_value_t = 5.0)]
        below: f64,
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Fit the skilled pilot's position model to self-play between the
    /// decks, and write the weights.
    ValueFit {
        #[arg(required = true, num_args = 2..)]
        decks: Vec<PathBuf>,
        /// The pilot that plays the games.
        #[arg(long, default_value = "skilled-fast")]
        pilot: String,
        /// Games per pair of decks (mirrors included).
        #[arg(long, default_value_t = 2000)]
        games: u32,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Pull of card weights towards zero.
        #[arg(long, default_value_t = 0.0005)]
        l2: f32,
        #[arg(long, default_value_t = 6)]
        epochs: u32,
        /// Sightings a card needs in a zone to get its own weight there.
        #[arg(long, default_value_t = 200)]
        min_seen: u32,
        /// Percent of games played with sideboard cards swapped in.
        #[arg(long, default_value_t = 40)]
        boarded: u32,
        #[arg(long, default_value = "value-weights.tsv")]
        out: PathBuf,
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Play single games and write every decision of the learner's seat
    /// as the learned player reads it, for `train/train.py` (see
    /// `selfplay.rs`).
    Selfplay {
        #[arg(required = true, num_args = 1..)]
        decks: Vec<PathBuf>,
        /// The pilot whose decisions are written down: `net-sample:FILE`
        /// in self-play, or a pilot to imitate.
        #[arg(long, default_value = "skilled-fast")]
        learner: String,
        /// Who it plays, as PILOT or PILOT=WEIGHT; `self` is the learner
        /// in both seats. Repeatable.
        #[arg(long = "against", default_value = "self")]
        against: Vec<String>,
        /// A pilot asked what it would do at each decision written down.
        #[arg(long)]
        label: Option<String>,
        #[arg(long, default_value_t = 1000)]
        games: u32,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Percent of the decisions written down.
        #[arg(long, default_value_t = 100)]
        keep: u32,
        /// Decisions after which a game is left unfinished.
        #[arg(long, default_value_t = 6000)]
        cap: u32,
        #[arg(long, default_value = "selfplay")]
        out: PathBuf,
        /// Only write the card table (`cards.bin`, `cards.json`) to --out.
        #[arg(long)]
        cards: bool,
        /// Only print this weights file's scores for the first decisions
        /// in --out, to check against the training script's.
        #[arg(long)]
        parity: Option<String>,
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Play the decks against each other and write the position at the
    /// start of every turn as the strategic model's inputs, with who won:
    /// what `analysis/fit_strat.py` fits.
    StratDump {
        #[arg(required = true, num_args = 2..)]
        decks: Vec<PathBuf>,
        /// The pilot that plays the games. The default chooses cards by
        /// the rules, so the games don't depend on the shipped weights.
        #[arg(long, default_value = "skilled-noC")]
        pilot: String,
        /// Games per pair of decks (mirrors included).
        #[arg(long, default_value_t = 60)]
        games: u32,
        /// Runs with different seeds (below 512) can be fitted together.
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Percent of a player's own main-phase decisions taken at random.
        #[arg(long, default_value_t = 8)]
        explore: u32,
        /// Rows of 32-bit floats; FILE.json beside it names the columns.
        #[arg(long, default_value = "strat-positions.f32")]
        out: PathBuf,
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Play test positions and say where the pilot made the right play
    /// (`positions/README.md`).
    Positions {
        /// Position files, or directories of `.pos` files.
        #[arg(required = true, num_args = 1..)]
        paths: Vec<PathBuf>,
        /// The pilot in the seat under test.
        #[arg(long, default_value = "skilled")]
        pilot: String,
        /// The pilot in the other seat, where a position doesn't script it.
        #[arg(long, default_value = "skilled")]
        foe: String,
        /// Seeds each position is played on.
        #[arg(long, default_value_t = 20)]
        seeds: u32,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Play the seat with a guide that makes the wanted plays: a
        /// position the guide fails asks for something that can't be done.
        #[arg(long)]
        check: bool,
        /// Only positions whose name contains this.
        #[arg(long)]
        only: Option<String>,
        /// Also print what the pilot did where it passed.
        #[arg(long)]
        verbose: bool,
        /// Also print what each lookahead of a skilled pilot weighed (use
        /// with --only, --seeds 1 and --threads 1).
        #[arg(long)]
        explain: bool,
        /// Print the board each position starts from and play nothing:
        /// what the engine made of the setup lines.
        #[arg(long)]
        show: bool,
        /// Write the results as JSON.
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Score a player: graded decisions on the test positions and full
    /// games against a ladder of pilots (`eval/README.md`).
    Eval {
        /// The player: any pilot name, or `ext:COMMAND` for a program
        /// that answers decisions in JSON lines.
        #[arg(long)]
        player: Option<String>,
        /// Position files or directories for the graded decisions.
        #[arg(long, num_args = 1.., default_value = "positions")]
        positions: Vec<PathBuf>,
        /// Positions from recorded games (development seats), reported
        /// apart.
        #[arg(long, num_args = 1..)]
        recorded: Vec<PathBuf>,
        /// Positions of a held-out seat: scored once a round for a player
        /// (`--round`), summary lines only.
        #[arg(long, num_args = 1..)]
        held: Vec<PathBuf>,
        /// The round a held-out scoring belongs to.
        #[arg(long)]
        round: Option<String>,
        /// The pilot in the other seat of a position that doesn't script it.
        #[arg(long, default_value = "skilled")]
        foe: String,
        /// Seeds each position is played on.
        #[arg(long, default_value_t = 20)]
        seeds: u32,
        /// Decks of the full games (development decks only). Default: four
        /// decks of `../harness/decks/meta-2026-12-14`.
        #[arg(long, num_args = 1..)]
        decks: Vec<PathBuf>,
        /// A second group of decks: each deck of `--decks` then plays only
        /// these, both ways round, and no deck plays its own group.
        #[arg(long, num_args = 1..)]
        against: Vec<PathBuf>,
        /// The pilots the player faces.
        #[arg(long, value_delimiter = ',', default_value = "random,greedy,pilot,skilled-fast,skilled")]
        ladder: Vec<String>,
        /// The ladder's ratings (`--fit-ladder` writes them), for the
        /// player's rating.
        #[arg(long, default_value = "eval/ladder.json")]
        ladder_file: PathBuf,
        /// Seed pairs for each ordered pairing of decks and each ladder
        /// pilot (two games a pair). 0 skips the full games.
        #[arg(long, default_value_t = 10)]
        pairs: u32,
        /// Skip the graded decisions.
        #[arg(long)]
        no_positions: bool,
        /// Play the ladder's own round robin, fit its ratings and write
        /// them to `--ladder-file`. No player is scored.
        #[arg(long)]
        fit_ladder: bool,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Write the scorecard as JSON.
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Turn the positions the game table exports from a recorded game
    /// (`phase-decisions --positions`) into test positions
    /// (`positions/README.md`, "Recorded games").
    ImportPositions {
        /// The exported positions (JSON lines).
        input: PathBuf,
        /// Where the `.pos` files go: `dev/`, `held/` and `unreplayed/`.
        #[arg(long)]
        out: PathBuf,
        /// Seats (A, B) that played a held-out deck: their positions go
        /// to `held/`.
        #[arg(long, value_delimiter = ',')]
        held: Vec<String>,
        /// Name the positions after this instead of the record's id.
        #[arg(long)]
        tag: Option<String>,
    },
    /// Print every distinct card of the decks with its rules text (a
    /// diagnostic).
    Cards {
        #[arg(required = true, num_args = 1..)]
        decks: Vec<PathBuf>,
    },
    /// Time engine copies and short rollouts (a diagnostic).
    Bench {
        #[arg(required = true, num_args = 2)]
        decks: Vec<PathBuf>,
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
    /// Compare lists of one deck against the same opponents on the same
    /// deals. The first list is the base; each other list is judged by its
    /// difference from the base seed by seed.
    Compare {
        /// The base list, then one or more variants of it (same main-deck size).
        #[arg(required = true, num_args = 2..)]
        lists: Vec<PathBuf>,
        /// The opponents' deck files.
        #[arg(long = "vs", required = true, num_args = 1..)]
        vs: Vec<PathBuf>,
        /// game1 (single games on the main decks) or bo3 (matches with
        /// sideboarding, about 2.4 times the cost).
        #[arg(long, default_value = "game1", value_parser = ["bo3", "game1"])]
        unit: String,
        /// Seed pairs per opponent, each played by every list.
        #[arg(long, default_value_t = 400)]
        pairs: u32,
        /// The run's seed. Each opponent's seeds come from it and the
        /// opponent's main deck; no file name goes in. Another number gives
        /// other deals.
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Pilot of the lists.
        #[arg(long, default_value = "skilled")]
        pilot: String,
        /// Pilot of the opponents (default: the lists' pilot).
        #[arg(long = "vs-pilot")]
        vs_pilot: Option<String>,
        #[arg(long)]
        trust: Option<PathBuf>,
        #[arg(long, default_value = "hillsim-compare.json")]
        out: PathBuf,
        /// Also write every list and opponent as it was laid out for game 1
        /// into this folder, as layout files (one card a line in library
        /// order), so `trace` and `usage` can replay a seed of the
        /// comparison. Not the folder the lists themselves are in.
        #[arg(long = "lists-out")]
        lists_out: Option<PathBuf>,
        #[arg(long)]
        threads: Option<usize>,
        /// Sideboarding with --unit bo3: guides, default or none. Game 1
        /// reads none of the three sideboard options.
        #[arg(long, default_value = "guides", value_parser = ["guides", "default", "none"])]
        board: String,
        #[arg(long = "guides")]
        guides: Vec<PathBuf>,
        #[arg(long = "core-outs", default_value_t = board::DEFAULT_CORE_OUTS)]
        core_outs: usize,
    },
    /// Print each deck's sideboard plan against each other deck.
    Board {
        #[arg(required = true, num_args = 2..)]
        decks: Vec<PathBuf>,
        #[arg(long, default_value = "guides", value_parser = ["guides", "default", "none"])]
        board: String,
        #[arg(long = "guides")]
        guides: Vec<PathBuf>,
        #[arg(long = "core-outs", default_value_t = board::DEFAULT_CORE_OUTS)]
        core_outs: usize,
    },
}

#[derive(Serialize)]
struct Report {
    tool: Named,
    engine: Named,
    label: &'static str,
    /// Sideboarding mode: guides, default or none (best of three).
    board: &'static str,
    studies: Vec<Study>,
    controls: Vec<Control>,
    seconds: f64,
}

#[derive(Serialize)]
struct Named {
    name: &'static str,
    version: String,
}

/// The first seed of one pairing: the run's seed plus an offset from the two
/// deck names. Pairings that shared seeds would share deals (a deck drew the
/// same hands against every opponent), which ties a deck's results across
/// its pairings together. The same two decks get the same seeds whatever
/// else is in the run and in whichever order they are named.
fn pairing_seed(seed: u64, a: &str, b: &str) -> u64 {
    let (x, y) = if a <= b { (a, b) } else { (b, a) };
    let h = Sha256::digest(format!("{x}\n{y}").as_bytes());
    // Below 2^48, so a seed stays exact in JSON; pairings are 2^24 seeds apart.
    seed.wrapping_add(u64::from(u32::from_be_bytes([0, h[0], h[1], h[2]])) << 24)
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("hillsim: {e}");
        std::process::exit(1);
    }
    // `timed:PILOT` seats report what their decisions cost.
    print!("{}", pilot::timings());
}

fn real_main() -> Result<(), String> {
    let (decks, unit, pairs, seed, pilot, pilot_for, controls, trust, out, games_csv, threads, board, guides, core_outs) = match Cli::parse().cmd {
        Cmd::Run { decks, unit, pairs, seed, pilot, pilot_for, controls, replay_pairs, trust, out, games_csv, threads, board, guides, core_outs } => {
            if let Some(n) = replay_pairs {
                study::set_replay_limit(n);
            }
            (decks, unit, pairs, seed, pilot, pilot_for, controls, trust, out, games_csv, threads, board, guides, core_outs)
        }
        Cmd::Board { decks, board, guides, core_outs } => return print_boards(&decks, &board, &guides, core_outs),
        Cmd::Compare { lists, vs, unit, pairs, seed, pilot, vs_pilot, trust, out, lists_out, threads, board, guides, core_outs } => {
            if let Some(n) = threads {
                rayon::ThreadPoolBuilder::new().num_threads(n).build_global().map_err(|e| e.to_string())?;
            }
            std::panic::set_hook(Box::new(|_| {}));
            let pool = Arc::new(antikythera_dsl::builtin_pool());
            let vs_pilot = vs_pilot.unwrap_or_else(|| pilot.clone());
            for p in [&pilot, &vs_pilot] {
                pilot::check(p, &pool)?;
            }
            let load = |paths: &[PathBuf]| paths.iter().map(|p| study::load_deck(&pool, p)).collect::<Result<Vec<study::DeckIn>, String>>();
            let (paths, lists, vs) = ([lists.as_slice(), vs.as_slice()].concat(), load(&lists)?, load(&vs)?);
            compare::check(&pool, &lists, &vs, seed, pairs)?;
            // A written layout must never land on the list it was read from.
            let written = |dir: &std::path::Path, name: &str| dir.join(format!("{name}.txt"));
            if let Some(dir) = &lists_out {
                for (d, from) in lists.iter().chain(&vs).zip(&paths) {
                    let to = written(dir, &d.name);
                    if let (Ok(x), Ok(y)) = (std::fs::canonicalize(&to), std::fs::canonicalize(from))
                        && x == y
                    {
                        return Err(format!("--lists-out {} would overwrite {}: name another folder", dir.display(), from.display()));
                    }
                }
            }
            let trust = match &trust {
                Some(p) => Trust::load(p)?,
                None => Trust::default(),
            };
            let bo3 = unit == "bo3";
            let library = board::Library::load(if bo3 { &guides } else { &[] })?;
            let o = compare::Options {
                bo3,
                pairs,
                seed,
                pilot: &pilot,
                vs_pilot: &vs_pilot,
                mode: board::Mode::parse(&board).expect("clap checked"),
                core_outs,
                library: &library,
                trust: &trust,
            };
            let unit: &str = &unit;
            println!("{}", compare::describe_lists(&compare::lay(&pool, &lists, &trust)?.1, &o));
            let report = compare::run(&pool, &lists, &vs, &o, |v| println!("{}", compare::describe(v, unit)))?;
            let overall = compare::describe_overall(&report);
            if !overall.is_empty() {
                println!("{overall}");
            }
            for c in &report.caveats {
                println!("note: {c}");
            }
            let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
            std::fs::write(&out, json).map_err(|e| format!("{}: {e}", out.display()))?;
            if let Some(dir) = &lists_out {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                let laid = report.lists.iter().map(|l| (&l.name, &l.layout)).chain(report.opponents.iter().map(|v| (&v.opponent, &v.layout)));
                for (name, text) in laid {
                    let path = written(dir, name);
                    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                }
            }
            println!("wrote {} ({:.1}s)", out.display(), report.seconds);
            return Ok(());
        }
        Cmd::Trace { decks, pilot, pilot_for, seed, second, on_play, verbose, explain } => {
            search::EXPLAIN.store(explain, std::sync::atomic::Ordering::Relaxed);
            let (pool, loaded, pilots) = diag_setup(&decks, &pilot, &pilot_for)?;
            diag::trace(&pool, [&loaded[0], &loaded[1]], [&pilots[0], &pilots[1]], seed, second, on_play, verbose);
            return Ok(());
        }
        Cmd::Play { decks, me, answers, pilot, pilot_for, seed, second, on_play, shadow, whole_log, oracle } => {
            let (pool, loaded, pilots) = diag_setup(&decks, &pilot, &pilot_for)?;
            if oracle {
                play::oracle(&pool, &loaded);
                return Ok(());
            }
            let me = loaded.iter().position(|d| d.name == me).ok_or_else(|| format!("--me: no deck named {me}"))?;
            let text = std::fs::read_to_string(&answers).unwrap_or_default();
            let o = play::Options { me, pilots: [&pilots[0], &pilots[1]], seed, second, on_play, shadow: shadow.as_deref(), whole_log };
            play::play(&pool, [&loaded[0], &loaded[1]], &text, &o)?;
            return Ok(());
        }
        Cmd::Duel { dir, seat, answers, note, wait, quick, serve, review, result, check, options, playouts, pilot } => {
            if seat > 1 {
                return Err("the seat is 0 or 1".into());
            }
            let pool = Arc::new(antikythera_dsl::builtin_pool());
            if serve {
                duel::serve(&pool, &dir, wait)?;
            } else if review {
                duel::review(&pool, &dir, seat, result)?;
            } else if let Some(number) = check {
                duel::check(&pool, &dir, seat, number, &options, playouts, &pilot)?;
            } else {
                print!("{}", duel::seat(&pool, &dir, seat, &answers, &note, wait, quick, &|| false)?);
            }
            return Ok(());
        }
        Cmd::Bench { decks, seed } => {
            let (pool, loaded, _) = diag_setup(&decks, "pilot", &[])?;
            diag::bench(&pool, [&loaded[0], &loaded[1]], seed);
            return Ok(());
        }
        Cmd::Selfplay { decks, learner, against, label, games, seed, keep, cap, out, cards, parity, threads } => {
            if let Some(n) = threads {
                rayon::ThreadPoolBuilder::new().num_threads(n).build_global().map_err(|e| e.to_string())?;
            }
            std::panic::set_hook(Box::new(|_| {}));
            let pool = Arc::new(antikythera_dsl::builtin_pool());
            if cards {
                return selfplay::write_cards(&pool, &out);
            }
            if let Some(weights) = parity {
                print!("{}", selfplay::parity(&pool, &weights, &out, 200)?);
                return Ok(());
            }
            let mut opponents = Vec::new();
            for spec in &against {
                let (name, weight) = match spec.rsplit_once('=') {
                    Some((name, w)) => (name, w.parse::<u32>().map_err(|_| format!("--against {spec}: expected PILOT=WEIGHT"))?),
                    None => (spec.as_str(), 1),
                };
                if name != "self" {
                    pilot::check(name, &pool)?;
                }
                opponents.push((name.to_string(), weight));
            }
            pilot::check(&learner, &pool)?;
            if let Some(l) = &label {
                pilot::check(l, &pool)?;
            }
            let loaded: Vec<study::DeckIn> = decks.iter().map(|p| study::load_deck(&pool, p)).collect::<Result<_, _>>()?;
            let o = selfplay::Options { learner: &learner, opponents, label: label.as_deref(), games, seed, keep, cap };
            println!("{}", selfplay::run(&pool, &loaded, &o, &out)?);
            return Ok(());
        }
        Cmd::ValueFit { decks, pilot, games, seed, l2, epochs, min_seen, boarded, out, threads } => {
            if let Some(n) = threads {
                rayon::ThreadPoolBuilder::new().num_threads(n).build_global().map_err(|e| e.to_string())?;
            }
            std::panic::set_hook(Box::new(|_| {}));
            let pool = Arc::new(antikythera_dsl::builtin_pool());
            pilot::check(&pilot, &pool)?;
            let loaded: Vec<study::DeckIn> = decks.iter().map(|p| study::load_deck(&pool, p)).collect::<Result<_, _>>()?;
            let start = Instant::now();
            let (text, summary) = train::run(&pool, &loaded, &train::Options { pilot: &pilot, games, seed, l2, epochs, min_seen, boarded });
            std::fs::write(&out, text).map_err(|e| format!("{}: {e}", out.display()))?;
            println!("{summary}");
            println!("wrote {} ({:.1}s)", out.display(), start.elapsed().as_secs_f64());
            return Ok(());
        }
        Cmd::StratDump { decks, pilot, games, seed, explore, out, threads } => {
            if let Some(n) = threads {
                rayon::ThreadPoolBuilder::new().num_threads(n).build_global().map_err(|e| e.to_string())?;
            }
            // A game's number carries the seed in nine bits and the game
            // in fifteen, so that runs can be fitted together.
            if seed >= 512 {
                return Err(format!("--seed {seed}: strat-dump takes a seed below 512"));
            }
            if u64::from(games) * (decks.len() * (decks.len() + 1) / 2) as u64 > 32768 {
                return Err("strat-dump: more than 32,768 games in one run; split it over seeds".into());
            }
            std::panic::set_hook(Box::new(|_| {}));
            let pool = Arc::new(antikythera_dsl::builtin_pool());
            pilot::check(&pilot, &pool)?;
            let loaded: Vec<study::DeckIn> = decks.iter().map(|p| study::load_deck(&pool, p)).collect::<Result<_, _>>()?;
            let start = Instant::now();
            let (rows, summary) = train::dump(&pool, &loaded, &train::DumpOptions { pilot: &pilot, games, seed, explore });
            let bytes: Vec<u8> = rows.iter().flat_map(|x| x.to_le_bytes()).collect();
            std::fs::write(&out, bytes).map_err(|e| format!("{}: {e}", out.display()))?;
            let mut columns: Vec<&str> = vec!["game", "deck on turn", "other deck", "turn", "won"];
            columns.extend(strat::NAMES);
            let names: Vec<String> = loaded.iter().map(|d| d.name.clone()).collect();
            let meta = serde_json::json!({ "summary": summary, "columns": columns, "decks": names });
            let side = out.with_extension("json");
            std::fs::write(&side, serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())? + "\n").map_err(|e| format!("{}: {e}", side.display()))?;
            println!("{summary}");
            println!("wrote {} and {} ({:.1}s)", out.display(), side.display(), start.elapsed().as_secs_f64());
            return Ok(());
        }
        Cmd::Positions { paths, pilot, foe, seeds, seed, check, only, verbose, explain, show, out, threads } => {
            if let Some(n) = threads {
                rayon::ThreadPoolBuilder::new().num_threads(n).build_global().map_err(|e| e.to_string())?;
            }
            search::EXPLAIN.store(explain, std::sync::atomic::Ordering::Relaxed);
            let pool = Arc::new(antikythera_dsl::builtin_pool());
            pilot::check(&pilot, &pool)?;
            pilot::check(&foe, &pool)?;
            let mut all = positions::load(&paths)?;
            if let Some(o) = &only {
                all.retain(|p| p.name.contains(o.as_str()));
                if all.is_empty() {
                    return Err(format!("no position is named like \"{o}\""));
                }
            }
            positions::validate(&pool, &all)?;
            if show {
                return positions::show(&pool, &all, seed);
            }
            let seat = if check { positions::Seat::Guide } else { positions::Seat::Pilot(&pilot) };
            let report = positions::run(&pool, &all, &seat, &foe, seeds, seed);
            positions::print(&report, verbose);
            if let Some(path) = out {
                let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
                std::fs::write(&path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
            }
            if check && report.always != report.positions {
                return Err("the guide could not make the wanted play in every position".into());
            }
            return Ok(());
        }
        Cmd::Eval { player, positions, recorded, held, round, foe, seeds, decks, against, ladder, ladder_file, pairs, no_positions, fit_ladder, seed, out, threads } => {
            if let Some(n) = threads {
                rayon::ThreadPoolBuilder::new().num_threads(n).build_global().map_err(|e| e.to_string())?;
            }
            let pool = Arc::new(antikythera_dsl::builtin_pool());
            let paths: Vec<PathBuf> = if pairs == 0 && !fit_ladder {
                Vec::new()
            } else if decks.is_empty() { scorecard::DECKS.iter().map(|d| PathBuf::from(format!("../harness/decks/meta-2026-12-14/{d}.txt"))).collect() } else { decks };
            let split = if against.is_empty() { 0 } else { paths.len() };
            let loaded: Vec<study::DeckIn> = paths.iter().chain(&against).map(|p| study::load_deck(&pool, p)).collect::<Result<_, _>>()?;
            if fit_ladder {
                for p in &ladder {
                    pilot::check(p, &pool)?;
                }
                let file = scorecard::fit_ladder(&pool, &ladder, &loaded, pairs, seed)?;
                scorecard::print_ladder(&file);
                let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
                std::fs::write(&ladder_file, text + "\n").map_err(|e| format!("{}: {e}", ladder_file.display()))?;
                return Ok(());
            }
            let player = player.ok_or("eval needs --player NAME")?;
            let none: Vec<PathBuf> = Vec::new();
            let card = scorecard::run(&pool, &scorecard::Options {
                player: &player,
                positions: if no_positions { &none } else { &positions },
                recorded: &recorded,
                held: &held,
                round: round.as_deref(),
                foe: &foe,
                seeds,
                decks: &loaded,
                split,
                ladder: &ladder,
                ladder_file: ladder_file.exists().then_some(ladder_file.as_path()),
                pairs,
                seed,
            })?;
            scorecard::print(&card);
            if let Some(path) = out {
                let text = serde_json::to_string_pretty(&card).map_err(|e| e.to_string())?;
                std::fs::write(&path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
            }
            return Ok(());
        }
        Cmd::ImportPositions { input, out, held, tag } => {
            let pool = Arc::new(antikythera_dsl::builtin_pool());
            let report = real::import(&pool, &input, &real::Options { out: &out, held: &held, tag: tag.as_deref() })?;
            real::print(&report);
            return Ok(());
        }
        Cmd::Cards { decks } => {
            let pool = antikythera_dsl::builtin_pool();
            let loaded: Vec<study::DeckIn> = decks.iter().map(|p| study::load_deck(&pool, p)).collect::<Result<_, _>>()?;
            diag::cards(&pool, &loaded);
            return Ok(());
        }
        Cmd::Usage { decks, pilot, pilot_for, seed, games, overrules, threads } => {
            if let Some(n) = threads {
                rayon::ThreadPoolBuilder::new().num_threads(n).build_global().map_err(|e| e.to_string())?;
            }
            std::panic::set_hook(Box::new(|_| {}));
            let (pool, loaded, pilots) = diag_setup(&decks, &pilot, &pilot_for)?;
            diag::usage(&pool, [&loaded[0], &loaded[1]], [&pilots[0], &pilots[1]], seed, games, overrules);
            return Ok(());
        }
        Cmd::Uncast { decks, pilot, seed, games, below, threads } => {
            if let Some(n) = threads {
                rayon::ThreadPoolBuilder::new().num_threads(n).build_global().map_err(|e| e.to_string())?;
            }
            std::panic::set_hook(Box::new(|_| {}));
            let (pool, loaded, _) = diag_setup(&decks, &pilot, &[])?;
            let rows = diag::uncast(&pool, &loaded, &pilot, seed, games, below);
            for r in &rows {
                println!("{:24} {:36} cast {:>4} of {:>5} seen", r.deck, r.card, r.cast, r.seen);
            }
            println!("{} cards cast at most {below}% of the times seen ({pilot}, {games} games a pair)", rows.len());
            return Ok(());
        }
    };
    let mode = board::Mode::parse(&board).expect("clap checked");
    let library = board::Library::load(&guides)?;
    if unit == "bo3" && mode == board::Mode::Guides && guides.is_empty() {
        eprintln!("hillsim: no --guides file, so every deck uses the default sideboard plan");
    }
    if !guides.is_empty() && (unit != "bo3" || mode != board::Mode::Guides) {
        eprintln!("hillsim: --guides is only used with --unit bo3 and --board guides; ignoring it");
    }
    // A worker waiting on its own games steals other pairings' games and
    // plays them inside its wait, so games can run nested on one stack:
    // give the workers room (0 threads means all cores).
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads.unwrap_or(0))
        .stack_size(64 << 20)
        .build_global()
        .map_err(|e| e.to_string())?;
    // Engine panics are caught and counted per game; keep stderr quiet.
    std::panic::set_hook(Box::new(|_| {}));

    let start = Instant::now();
    let pool = Arc::new(antikythera_dsl::builtin_pool());
    let trust = match &trust {
        Some(p) => Trust::load(p)?,
        None => Trust::default(),
    };
    let loaded: Vec<study::DeckIn> = decks.iter().map(|p| study::load_deck(&pool, p)).collect::<Result<_, _>>()?;
    let mut pilots: Vec<String> = vec![pilot; loaded.len()];
    for spec in &pilot_for {
        let (name, p) = spec.split_once('=').ok_or_else(|| format!("--pilot-for {spec}: expected NAME=PILOT"))?;
        let i = loaded.iter().position(|d| d.name == name).ok_or_else(|| format!("--pilot-for: no deck named {name}"))?;
        pilots[i] = p.to_string();
    }
    for p in &pilots {
        pilot::check(p, &pool)?;
    }
    let sides: Vec<Side> = loaded.iter().zip(&pilots).map(|(deck, pilot)| Side { deck, pilot }).collect();

    let bo3 = unit == "bo3";
    let plan = |me: usize, opp: usize| bo3.then(|| board::plan(&pool, &library, mode, core_outs, &loaded[me], &loaded[opp]));
    // Every pairing and every control goes on the pool at once, one game or
    // match per task, so no core waits at the end of one study for its
    // slowest game while others are queued. Results come back in order and
    // don't depend on the schedule.
    let pairings: Vec<(usize, usize)> = (0..sides.len()).flat_map(|i| (i + 1..sides.len()).map(move |j| (i, j))).collect();
    let plans: Vec<[Option<board::Plan>; 2]> = pairings.iter().map(|&(i, j)| [plan(i, j), plan(j, i)]).collect();
    let mirror: Vec<Option<board::Plan>> = (0..sides.len()).map(|k| if controls > 0 { plan(k, k) } else { None }).collect();
    let total = pairings.len() + if controls > 0 { sides.len() } else { 0 };
    let done = std::sync::atomic::AtomicUsize::new(0);
    let tick = |what: &str| {
        let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        eprintln!("hillsim: {n} of {total} done ({what}, {:.0}s)", start.elapsed().as_secs_f64());
    };
    let (studies, ctl): (Vec<Study>, Vec<Control>) = rayon::join(
        || {
            pairings
                .par_iter()
                .zip(&plans)
                .map(|(&(i, j), [pi, pj])| {
                    let first = pairing_seed(seed, &sides[i].deck.name, &sides[j].deck.name);
                    let s = if bo3 {
                        matches::run_matchup(&pool, &sides[i], &sides[j], mode, [pi.as_ref(), pj.as_ref()], first, pairs, &trust)
                    } else {
                        study::run_matchup(&pool, &sides[i], &sides[j], first, pairs, &trust)
                    };
                    tick(&format!("{} vs {}", s.a.name, s.b.name));
                    s
                })
                .collect()
        },
        || {
            if controls == 0 {
                return Vec::new();
            }
            sides
                .par_iter()
                .zip(&mirror)
                .map(|(s, p)| {
                    let c = if bo3 {
                        matches::run_control(&pool, s, p.as_ref(), seed, controls)
                    } else {
                        study::run_control(&pool, s, seed, controls)
                    };
                    tick(&format!("control {}", c.deck));
                    c
                })
                .collect()
        },
    );
    for s in &studies {
        print_study(s);
    }
    for c in &ctl {
        println!(
            "control {} vs itself ({}): seat 0 won {:.1}% [{:.1}-{:.1}] of {} {}  {}  on the play in game 1 won {:.1}%{}",
            c.deck,
            c.pilot,
            c.seat0_rate.p * 100.0,
            c.seat0_rate.lo * 100.0,
            c.seat0_rate.hi * 100.0,
            c.seat0.n(),
            if c.unit == "bo3" { "matches" } else { "games" },
            if c.pass { "pass" } else { "FAIL" },
            c.on_play_rate.p * 100.0,
            if c.unresolved.total() > 0 { format!("  unresolved {}", c.unresolved.total()) } else { String::new() }
        );
    }
    if games_csv {
        let path = out.with_extension("games.csv");
        let mut csv = String::from("study,a,b,game_seed,a_seat,a_on_play,end,turns,decisions\n");
        for s in &studies {
            for r in &s.rows {
                csv.push_str(&format!(
                    "{},{},{},{},{},{},{:?},{},{}\n",
                    s.id, s.a.name, s.b.name, r.seed, r.a_seat, r.a_on_play, r.end, r.turns, r.decisions
                ));
            }
        }
        std::fs::write(&path, csv).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let report = Report {
        tool: Named { name: "hillsim", version: env!("CARGO_PKG_VERSION").into() },
        engine: Named { name: "antikythera", version: ENGINE_REV.into() },
        label: "exploratory simulation",
        board: if bo3 { mode.label() } else { "none" },
        studies,
        controls: ctl,
        seconds: start.elapsed().as_secs_f64(),
    };
    let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    std::fs::write(&out, json).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("wrote {} ({:.1}s)", out.display(), report.seconds);
    let (pilots, looks, most, spent) = search::lookahead_use();
    if pilots > 0 {
        println!(
            "lookahead: {:.0} decisions a game per pilot, {most} at most; {spent} of {pilots} pilots used their whole budget and finished on the fast policy",
            looks as f64 / pilots as f64
        );
    }
    Ok(())
}

/// The card pool, the decks and their pilots for a diagnostic.
type DiagSetup = (Arc<antikythera_core::card::CardPool>, Vec<study::DeckIn>, Vec<String>);

fn diag_setup(decks: &[PathBuf], pilot: &str, pilot_for: &[String]) -> Result<DiagSetup, String> {
    let pool = Arc::new(antikythera_dsl::builtin_pool());
    let loaded: Vec<study::DeckIn> = decks.iter().map(|p| study::load_deck(&pool, p)).collect::<Result<_, _>>()?;
    let mut pilots: Vec<String> = vec![pilot.to_string(); loaded.len()];
    for spec in pilot_for {
        let (name, p) = spec.split_once('=').ok_or_else(|| format!("--pilot-for {spec}: expected NAME=PILOT"))?;
        let i = loaded.iter().position(|d| d.name == name).ok_or_else(|| format!("--pilot-for: no deck named {name}"))?;
        pilots[i] = p.to_string();
    }
    for p in &pilots {
        pilot::check(p, &pool)?;
    }
    Ok((pool, loaded, pilots))
}

fn print_boards(decks: &[PathBuf], board: &str, guides: &[PathBuf], core_outs: usize) -> Result<(), String> {
    let mode = board::Mode::parse(board).expect("clap checked");
    let pool = antikythera_dsl::builtin_pool();
    let library = board::Library::load(guides)?;
    let loaded: Vec<study::DeckIn> = decks.iter().map(|p| study::load_deck(&pool, p)).collect::<Result<_, _>>()?;
    for (i, me) in loaded.iter().enumerate() {
        for (j, opp) in loaded.iter().enumerate() {
            if i != j {
                println!("{}", board::describe(&board::plan(&pool, &library, mode, core_outs, me, opp), &me.name));
            }
        }
    }
    Ok(())
}

fn print_study(s: &Study) {
    let pct = |r: &study::Record3| {
        let i = r.interval();
        if r.n() == 0 { "-".to_string() } else { format!("{:.1}%", i.p * 100.0) }
    };
    println!(
        "{} ({}) vs {} ({}): {:.1}% [{:.1}-{:.1}] {}; games on the play {}, on the draw {}; {:.1} turns; seeds from {}; {:.1} core-s",
        s.a.name,
        s.a.pilot,
        s.b.name,
        s.b.pilot,
        s.win_rate.p * 100.0,
        s.win_rate.lo * 100.0,
        s.win_rate.hi * 100.0,
        match s.matches {
            Some(m) => format!("of {} matches ({:.2} match points), game 1 {}, games 2-3 {}", m.n(), s.match_points.unwrap_or(f64::NAN), pct(&s.game1), s.post_board.as_ref().map_or("-".into(), &pct)),
            None => format!("of {} games", s.games.n()),
        },
        pct(&s.on_play),
        pct(&s.on_draw),
        s.mean_turns,
        s.base_seed,
        s.seconds
    );
    if s.unresolved.total() > 0 {
        println!(
            "  unresolved: {} hit the decision cap, {} engine errors; win rate could be {:.1}-{:.1}%",
            s.unresolved.unfinished,
            s.unresolved.engine_errors,
            s.unresolved_range.0 * 100.0,
            s.unresolved_range.1 * 100.0
        );
    }
    for d in [&s.a, &s.b] {
        if let Some(b) = &d.board
            && b.plan.source != "none"
        {
            println!("  {} sideboards: {}", d.name, b.summary);
        }
    }
    if !s.replay_check.starts_with("ok") {
        println!("  {}", s.replay_check);
    }
}
