//! Human and debugging CLI. See `design.md` §9.3.

use std::path::PathBuf;
use std::sync::Arc;

use antikythera_core::record::GameRecord;
use antikythera_dsl::builtin_pool;
use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

mod matches;
mod play;

#[derive(Parser)]
#[command(name = "aky", about = "Antikythera command line")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the engine version.
    Version,
    /// Play random-agent games between two built-in decks and report.
    Sim {
        #[arg(long, default_value = "mono-red")]
        deck1: String,
        #[arg(long, default_value = "mono-green")]
        deck2: String,
        #[arg(long, default_value_t = 1000)]
        games: usize,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Keep event logs (slower; needed only for debugging).
        #[arg(long)]
        logging: bool,
        /// Agent for player 1: random, greedy, or first.
        #[arg(long, default_value = "random")]
        agent1: String,
        /// Agent for player 2.
        #[arg(long, default_value = "random")]
        agent2: String,
        /// Write each game's record (JSON) into this directory, for
        /// `aky-review`.
        #[arg(long)]
        record_dir: Option<PathBuf>,
    },
    /// Play best-of-N matches between two deck files (with sideboards)
    /// and report match and game results.
    Match {
        /// Deck list file (main deck, then a Sideboard section).
        #[arg(long)]
        deck1: PathBuf,
        #[arg(long)]
        deck2: PathBuf,
        /// Agent for player 1: random, greedy, first, mcts.
        #[arg(long, default_value = "greedy")]
        agent1: String,
        #[arg(long, default_value = "greedy")]
        agent2: String,
        #[arg(long, default_value_t = 100)]
        matches: usize,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long, default_value_t = 3)]
        best_of: u32,
        /// Alternate who is on the play in game 1 instead of flipping a coin.
        #[arg(long)]
        alternate: bool,
        /// Write each match record as a JSON line here.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Write each match as a workspace ingest body (JSON lines) here.
        #[arg(long)]
        workspace_out: Option<PathBuf>,
        /// Format the workspace files these matches under (its format key:
        /// standard, pioneer, modern, ...).
        #[arg(long, default_value = "standard")]
        format: String,
        /// Skip the per-turn state-digest checkpoints (the end-of-game
        /// one is skipped too).
        #[arg(long)]
        no_checkpoints: bool,
    },
    /// Replay records and compare their state-digest checkpoints: a game
    /// record, a match record, or match records as JSON lines.
    Verify { record: PathBuf },
    /// Play a game in the terminal against a baseline agent.
    Play {
        /// Your deck.
        #[arg(long, default_value = "mono-red")]
        deck: String,
        /// The opponent's deck.
        #[arg(long, default_value = "mono-green")]
        opponent: String,
        /// Opponent agent: greedy, random, or first.
        #[arg(long, default_value = "greedy")]
        agent: String,
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
    /// Re-simulate a game record (JSON) and print its event log.
    Replay { record: PathBuf },
    /// Print a deck list: a built-in deck, or `random` / `random:<seed>`.
    Deck {
        name: String,
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
    /// List built-in decks.
    Decks,
    /// Check a deck list file against a format's rules, and against what
    /// the engine implements. Fails if the deck is not legal.
    DeckCheck {
        /// The deck list (`4 Lightning Bolt` lines, then `Sideboard`).
        deck: PathBuf,
        /// standard, pioneer, modern, legacy, vintage, pauper, historic,
        /// timeless, or limited.
        #[arg(long)]
        format: String,
        /// For limited: the cards opened or drafted, as a deck list.
        #[arg(long)]
        pool: Option<PathBuf>,
        /// Fail on cards the engine doesn't implement, too.
        #[arg(long)]
        playable: bool,
    },
    /// Run scenario files (or directories of them). Defaults to the
    /// repository corpus.
    Scenario {
        paths: Vec<PathBuf>,
        /// Print the event log of each failing scenario.
        #[arg(long, short)]
        verbose: bool,
    },
    /// Measure state clone cost on a mid-game state.
    Bench {
        #[arg(long, default_value_t = 200)]
        warmup: u32,
        #[arg(long, default_value_t = 100_000)]
        iterations: u32,
    },
}

#[allow(clippy::too_many_lines)]
fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Version => println!("antikythera {}", antikythera_core::ENGINE_VERSION),
        Command::Decks => {
            for n in antikythera_sim::decks::NAMES {
                println!("{n}");
            }
        }
        Command::DeckCheck {
            deck,
            format,
            pool,
            playable,
        } => deck_check(&deck, &format, pool.as_deref(), playable)?,
        Command::Play {
            deck,
            opponent,
            agent,
            seed,
        } => play::run(&deck, &opponent, &agent, seed)?,
        Command::Deck { name, seed } => {
            let pool = builtin_pool();
            let Some(deck) = antikythera_sim::decks::by_name_seeded(&pool, &name, seed) else {
                bail!("unknown deck {name}");
            };
            let mut counts: std::collections::BTreeMap<&str, usize> =
                std::collections::BTreeMap::new();
            for r in &deck {
                *counts.entry(&pool.get(*r).name).or_insert(0) += 1;
            }
            for (n, c) in &counts {
                println!("{c:>2} {n}");
            }
        }
        Command::Sim {
            deck1,
            deck2,
            games,
            seed,
            logging,
            agent1,
            agent2,
            record_dir,
        } => {
            let pool = Arc::new(builtin_pool());
            let Some(d1) = antikythera_sim::decks::by_name_seeded(&pool, &deck1, seed) else {
                bail!("unknown deck {deck1}");
            };
            let Some(d2) = antikythera_sim::decks::by_name_seeded(&pool, &deck2, seed + 1) else {
                bail!("unknown deck {deck2}");
            };
            for a in [&agent1, &agent2] {
                if antikythera_agents::by_name(a, 0).is_none() {
                    bail!("unknown agent {a} (random, greedy, first)");
                }
            }
            if let Some(dir) = &record_dir {
                std::fs::create_dir_all(dir)
                    .with_context(|| format!("creating {}", dir.display()))?;
            }
            let (a1, a2, dk1, dk2) = (agent1.clone(), agent2.clone(), deck1.clone(), deck2.clone());
            let on_game = |s: &antikythera_sim::GameSummary| {
                let Some(dir) = &record_dir else {
                    return;
                };
                let mut rec = s.record.clone();
                rec.meta.extend([
                    ("agent_a".to_string(), a1.clone()),
                    ("agent_b".to_string(), a2.clone()),
                    ("deck_a".to_string(), dk1.clone()),
                    ("deck_b".to_string(), dk2.clone()),
                    ("source".to_string(), "aky sim".to_string()),
                ]);
                if let Ok(text) = serde_json::to_string(&rec) {
                    let _ = std::fs::write(dir.join(format!("sim-{}.json", s.seed)), text);
                }
            };
            let stats = antikythera_sim::batch_with(
                &pool,
                &[d1, d2],
                games,
                seed,
                logging,
                [&agent1, &agent2],
                &on_game,
            );
            println!(
                "{deck1} ({agent1}) vs {deck2} ({agent2}): {} games, seeds {seed}..",
                stats.games
            );
            println!(
                "wins: P1 {}  P2 {}  draws {}  unfinished {}  panics {}",
                stats.wins[0],
                stats.wins[1],
                stats.draws,
                stats.unfinished,
                stats.panics.len()
            );
            println!(
                "mean turns {:.1}, mean decisions {:.0}",
                stats.mean_turns(),
                stats.mean_decisions()
            );
            println!(
                "throughput: {:.0} games/s wall ({} threads), {:.0} games/s per core",
                stats.games_per_second_wall(),
                rayon_threads(),
                stats.games_per_second_cpu()
            );
            for (s, m) in stats.panics.iter().take(10) {
                println!("panic (seed {s}): {m}");
            }
            if !stats.panics.is_empty() {
                std::process::exit(1);
            }
        }
        Command::Match {
            deck1,
            deck2,
            agent1,
            agent2,
            matches,
            seed,
            best_of,
            alternate,
            out,
            workspace_out,
            format,
            no_checkpoints,
        } => matches::run(&matches::Args {
            checkpoints: !no_checkpoints,
            deck1,
            deck2,
            agent1,
            agent2,
            matches,
            seed,
            best_of,
            alternate,
            out,
            workspace_out,
            format,
        })?,
        Command::Verify { record } => matches::verify(&record)?,
        Command::Scenario { paths, verbose } => run_scenarios(paths, verbose),
        Command::Bench { warmup, iterations } => {
            let pool = Arc::new(builtin_pool());
            let decks = [
                antikythera_sim::decks::by_name(&pool, "mono-red").unwrap(),
                antikythera_sim::decks::by_name(&pool, "mono-green").unwrap(),
            ];
            let per = antikythera_sim::clone_cost(&pool, &decks, 1, warmup, iterations);
            println!("GameState::clone after {warmup} decisions: {per:?} per clone");
        }
        Command::Replay { record } => {
            let text = std::fs::read_to_string(&record)
                .with_context(|| format!("reading {}", record.display()))?;
            let rec: GameRecord = serde_json::from_str(&text).context("parsing record")?;
            let pool = Arc::new(builtin_pool());
            let engine = rec.replay(pool, true)?;
            for (i, e) in engine.state().log.iter().enumerate() {
                println!("{i:5} {e:?}");
            }
            println!("result: {:?}", engine.state().result);
        }
    }
    Ok(())
}

fn run_scenarios(paths: Vec<PathBuf>, verbose: bool) {
    let pool = Arc::new(builtin_pool());
    let paths = if paths.is_empty() {
        vec![antikythera_scenario::corpus_dir()]
    } else {
        paths
    };
    let mut files = Vec::new();
    for p in paths {
        if p.is_dir() {
            files.extend(antikythera_scenario::find_files(&p));
        } else {
            files.push(p);
        }
    }
    let (mut passed, mut failed, mut skipped) = (0, 0, 0);
    for path in &files {
        let reports = match antikythera_scenario::run_file(&pool, path) {
            Ok(r) => r,
            Err(e) => {
                println!("ERROR {e}");
                failed += 1;
                continue;
            }
        };
        for r in reports {
            let at = format!("{}:{}", path.display(), r.line);
            if let Some(reason) = &r.skipped {
                skipped += 1;
                println!("skip  {at} \"{}\" ({reason})", r.name);
            } else if let Some(f) = &r.failure {
                failed += 1;
                println!(
                    "FAIL  {at} \"{}\"\n      line {}: {}",
                    r.name, f.line, f.message
                );
                if verbose {
                    for (i, e) in r.log.iter().enumerate() {
                        println!("      {i:4} {e:?}");
                    }
                }
            } else {
                passed += 1;
                println!("ok    {at} \"{}\" ({} decisions)", r.name, r.decisions);
            }
        }
    }
    println!("{passed} passed, {failed} failed, {skipped} skipped");
    if failed > 0 {
        std::process::exit(1);
    }
}

fn rayon_threads() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

fn read_deck(path: &std::path::Path) -> Result<antikythera_formats::Deck> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    antikythera_formats::Deck::parse(&text).with_context(|| path.display().to_string())
}

fn deck_check(
    path: &std::path::Path,
    format: &str,
    pool: Option<&std::path::Path>,
    playable: bool,
) -> Result<()> {
    use antikythera_formats::{Format, LegalityTable};
    let deck = read_deck(path)?;
    let table = LegalityTable::builtin();
    let rules = if format.eq_ignore_ascii_case("limited") {
        let cards = match pool {
            Some(p) => {
                let d = read_deck(p)?;
                [d.main, d.sideboard].concat()
            }
            // With no pool given, only the deck's size is checked.
            None => [deck.main.clone(), deck.sideboard.clone()].concat(),
        };
        antikythera_formats::check_limited(&deck, &cards, Some(table))
    } else {
        let Some(f) = Format::from_key(format) else {
            bail!("unknown format {format}");
        };
        antikythera_formats::check_constructed(&deck, f, table)
    };
    let engine = antikythera_formats::check_implemented(&deck, &builtin_pool(), Some(table));
    println!(
        "{}: {} main, {} sideboard; {format} as of {}",
        path.display(),
        deck.main_count(),
        deck.sideboard_count(),
        table.snapshot()
    );
    for p in &rules {
        println!("illegal: {p}");
    }
    for p in &engine {
        println!("engine:  {p}");
    }
    if rules.is_empty() {
        println!("legal in {format}");
    }
    if engine.is_empty() {
        println!("playable on the engine");
    }
    if !rules.is_empty() {
        bail!("deck is not legal in {format}");
    }
    if playable && !engine.is_empty() {
        bail!("{} cards are not implemented", engine.len());
    }
    Ok(())
}
