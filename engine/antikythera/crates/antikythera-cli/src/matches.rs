//! `aky match` and `aky verify`: best-of-N matches with sideboards, and
//! checking a record's state-digest checkpoints by replay.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use antikythera_core::record::GameRecord;
use antikythera_dsl::builtin_pool;
use antikythera_match::{MatchConfig, MatchDeck, MatchEnd, MatchRecord};
use anyhow::{Context, Result, bail};

pub struct Args {
    pub deck1: PathBuf,
    pub deck2: PathBuf,
    pub agent1: String,
    pub agent2: String,
    pub matches: usize,
    pub seed: u64,
    pub best_of: u32,
    pub alternate: bool,
    pub out: Option<PathBuf>,
    pub workspace_out: Option<PathBuf>,
    /// The workspace format key the matches are filed under.
    pub format: String,
    pub checkpoints: bool,
}

fn load(pool: &antikythera_core::card::CardPool, path: &Path) -> Result<MatchDeck> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let name = path
        .file_stem()
        .map_or_else(|| "deck".to_string(), |s| s.to_string_lossy().into_owned());
    MatchDeck::parse(&name, &text, pool).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
}

#[allow(clippy::cast_precision_loss)] // counts far below 2^52
pub fn run(a: &Args) -> Result<()> {
    let pool = Arc::new(builtin_pool());
    let d1 = load(&pool, &a.deck1)?;
    let d2 = load(&pool, &a.deck2)?;
    for n in [&a.agent1, &a.agent2] {
        if antikythera_match::AgentPilot::new(n).is_none() {
            bail!("unknown agent {n}");
        }
    }
    let config = MatchConfig {
        seed: a.seed,
        best_of: a.best_of,
        max_games: a.best_of + 2,
        checkpoints: a.checkpoints,
        ..MatchConfig::default()
    };
    let start = std::time::Instant::now();
    let records = antikythera_match::batch(
        &pool,
        [&d1, &d2],
        [&a.agent1, &a.agent2],
        a.matches,
        &config,
        a.alternate,
    );
    let wall = start.elapsed().as_secs_f64();
    let mut wins = [0usize; 2];
    let (mut draws, mut aborted, mut games, mut limit) = (0usize, 0usize, 0usize, 0usize);
    let mut by_play = [[0usize; 2]; 2]; // [on play?][won?] for seat 0's games
    for m in &records {
        match &m.end {
            MatchEnd::Win { winner } => wins[*winner] += 1,
            MatchEnd::Draw => draws += 1,
            MatchEnd::Aborted { reason } => {
                aborted += 1;
                eprintln!("match seed {} aborted: {reason}", m.seed);
            }
        }
        for g in &m.games {
            games += 1;
            if g.end == antikythera_match::GameEnd::DecisionLimit {
                limit += 1;
            }
            if let Some(w) = g.end.winner() {
                by_play[usize::from(g.on_play == 0)][usize::from(w == 0)] += 1;
            }
        }
    }
    println!(
        "{} ({}) vs {} ({}): {} best-of-{} matches, seeds {}..",
        d1.name, a.agent1, d2.name, a.agent2, a.matches, a.best_of, a.seed
    );
    println!(
        "matches: P1 {}  P2 {}  draws {draws}  aborted {aborted}",
        wins[0], wins[1]
    );
    let rate = |r: [usize; 2]| r[1] as f64 / (r[0] + r[1]).max(1) as f64 * 100.0;
    println!(
        "games: {games} ({limit} hit the decision limit); P1 game wins on the play {:.1}%, on the draw {:.1}%",
        rate(by_play[1]),
        rate(by_play[0])
    );
    println!(
        "throughput: {:.0} games/s wall ({} threads)",
        games as f64 / wall.max(1e-9),
        rayon_threads()
    );
    if let Some(path) = &a.out {
        write_lines(path, records.iter().map(serde_json::to_string))?;
    }
    if let Some(path) = &a.workspace_out {
        let players = [format!("sim:{}", a.agent1), format!("sim:{}", a.agent2)];
        write_lines(
            path,
            records.iter().map(|m| {
                serde_json::to_string(&antikythera_match::ingest::to_workspace(
                    m,
                    [&players[0], &players[1]],
                    &a.format,
                    None,
                ))
            }),
        )?;
    }
    if aborted > 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn rayon_threads() -> usize {
    std::env::var("RAYON_NUM_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, std::num::NonZero::get))
}

fn write_lines(path: &Path, lines: impl Iterator<Item = serde_json::Result<String>>) -> Result<()> {
    let mut f = std::io::BufWriter::new(
        std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?,
    );
    for l in lines {
        writeln!(f, "{}", l?)?;
    }
    Ok(())
}

/// Check every game in `path`: a game record (JSON), a match record
/// (JSON), or a file of match records (JSON lines).
pub fn verify(path: &Path) -> Result<()> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let pool = Arc::new(builtin_pool());
    let mut games: Vec<(String, GameRecord)> = Vec::new();
    let push_match = |m: MatchRecord, games: &mut Vec<(String, GameRecord)>| {
        for g in m.games {
            if matches!(g.end, antikythera_match::GameEnd::Panic { .. }) {
                // Replaying it would panic again; its record stops at the
                // panicking action.
                println!(
                    "match seed {} game {}: ended in an engine panic, not replayed",
                    m.seed, g.number
                );
                continue;
            }
            games.push((format!("match seed {} game {}", m.seed, g.number), g.record));
        }
    };
    if let Ok(g) = serde_json::from_str::<GameRecord>(&text) {
        games.push(("game".to_string(), g));
    } else if let Ok(m) = serde_json::from_str::<MatchRecord>(&text) {
        push_match(m, &mut games);
    } else {
        for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let m: MatchRecord =
                serde_json::from_str(line).with_context(|| format!("line {}", i + 1))?;
            push_match(m, &mut games);
        }
    }
    let here = antikythera_dsl::card_db_hash();
    let (mut ok, mut bad, mut unchecked) = (0, 0, 0);
    for (label, g) in &games {
        if g.card_db.as_deref().is_some_and(|h| h != here) {
            println!(
                "{label}: recorded with card database {}, this build has {here}",
                g.card_db.as_deref().unwrap_or("")
            );
        }
        if g.checkpoints.is_empty() {
            unchecked += 1;
            continue;
        }
        let checked =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| g.verify(pool.clone())));
        let Ok(checked) = checked else {
            bad += 1;
            println!("{label}: replay panicked");
            continue;
        };
        match checked {
            Ok(None) => ok += 1,
            Ok(Some((cp, found))) => {
                bad += 1;
                println!(
                    "{label}: diverges at action {} (turn {}): recorded {:016x}, replay {found:016x}",
                    cp.actions, cp.turn, cp.digest
                );
            }
            Err(e) => {
                bad += 1;
                println!("{label}: replay failed: {e}");
            }
        }
    }
    println!("{ok} games match their checkpoints, {bad} diverge, {unchecked} have none");
    if bad > 0 {
        std::process::exit(1);
    }
    Ok(())
}
