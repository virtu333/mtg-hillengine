//! Fork: head-to-head games between two bot settings on the same decks.
//!
//! ```text
//! ai-ablate --cards card-data.json --decks A.txt,B.txt[,C.txt...]
//!           [--treatment LABEL] [--baseline LABEL] [--seeds N] [--seed S]
//!           [--jobs N] [--platform wasm|native] [--mirrors] [--out FILE]
//!           [--stats FILE] [--logs DIR] [--explain]
//! ```
//!
//! A LABEL is a bot setting as the game client writes it, with the
//! measurement option `off=` to switch tactical policies off by name:
//! `Medium+read=standard+off=TapCost,ManaEfficiency`. `off=all` switches off
//! every registered policy. The baseline defaults to `Medium+read=standard`,
//! the team table's strongest bot.
//!
//! Every pair of decks (and each deck against itself with `--mirrors`) is
//! played four times a seed: the treatment pilots either deck from either
//! seat. The four games share the seed, so the same shuffles meet both
//! settings, and a setting no better than the baseline wins half of them
//! whatever the matchup or the seat is worth.
//!
//! One JSON line per game goes to `--out` (default stdout). A summary with
//! the treatment's win rate and a sign test goes to stderr. `--stats FILE`
//! writes what each policy said for the baseline seats, summed over the run.
//!
//! `--logs DIR` writes each game as a readable transcript: the game log with
//! both hands at the start of every turn, to read a setting's plays. With
//! `--explain` each decision that had a choice is followed by the scores its
//! seat's setting gives the options (scored a second time for the transcript,
//! so the numbers show the ranking, not the exact draw the game used).
//!
//! The search is bounded by positions looked at and not by time
//! (`AiConfig::into_measurement`), so a seed plays the same game again.

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engine::database::{CardDatabase, ComboTable};
use engine::game::deck_loading::{
    load_and_hydrate_decks, resolve_deck_list, DeckList, DeckPayload, PlayerDeckList,
};
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::log::{GameLogEntry, LogSegment};
use engine::types::player::PlayerId;
use phase_ai::auto_play::{eligible_ai_decision, run_ai_action};
use phase_ai::config::{
    create_config_for_players, AiConfig, AiDifficulty, Platform, ACCEPTED_DIFFICULTY_LABELS,
};
use phase_ai::hand_reading::LabelOptions;
use phase_ai::label_overrides::Overrides;
use phase_ai::policies::registry::{PolicyMask, PolicyRegistry};
use phase_ai::policy_stats::{self as stats, PolicyCounts};
use rand::rngs::StdRng;
use rand::SeedableRng;

/// A game that has not ended after this many actions is set aside.
const MAX_ACTIONS: usize = 20_000;
/// A game still going after this long is set aside.
const GAME_TIMEOUT: Duration = Duration::from_secs(900);

const DEFAULT_LABEL: &str = "Medium+read=standard";

fn usage() -> ExitCode {
    eprintln!(
        "usage: ai-ablate --cards card-data.json --decks A.txt,B.txt[,...] \
         [--treatment LABEL] [--baseline LABEL] [--seeds N] [--seed S] [--jobs N] \
         [--platform wasm|native] [--mirrors] [--out FILE] [--stats FILE] [--logs DIR] [--explain]"
    );
    ExitCode::from(2)
}

/// A deck file's main deck, one name per copy: `N Card Name` lines, `#`
/// comments, and a `sideboard` line after which the rest is left out.
fn read_deck(path: &Path) -> Result<PlayerDeckList, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut deck = PlayerDeckList::default();
    for (number, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.eq_ignore_ascii_case("sideboard") {
            break;
        }
        let parsed = line
            .split_once(' ')
            .and_then(|(count, name)| Some((count.parse::<usize>().ok()?, name.trim())));
        let Some((count, name)) = parsed else {
            return Err(format!(
                "{}: line {}: expected `N Card Name`",
                path.display(),
                number + 1
            ));
        };
        deck.main_deck
            .extend(std::iter::repeat_n(name.to_string(), count));
    }
    Ok(deck)
}

fn label_of(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The bot setting a label names, or why it names none.
fn config_for(label: &str, platform: Platform) -> Result<AiConfig, String> {
    let difficulty = label.split('+').next().unwrap_or(label).trim();
    if !ACCEPTED_DIFFICULTY_LABELS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(difficulty))
    {
        return Err(format!(
            "{label}: the difficulty is one of {}",
            ACCEPTED_DIFFICULTY_LABELS.join(", ")
        ));
    }
    let unread: Vec<&str> = label
        .split('+')
        .skip(1)
        .map(str::trim)
        .filter(|part| match part.split_once('=') {
            Some(("read" | "k" | "lists" | "off", _)) => false,
            Some((key, value)) => !Overrides::reads(key.trim(), value.trim()),
            None => true,
        })
        .collect();
    if !unread.is_empty() {
        return Err(format!(
            "{label}: no such option or value: {}",
            unread.join(", ")
        ));
    }
    let all_off = label
        .split('+')
        .skip(1)
        .any(|part| part.trim().eq_ignore_ascii_case("off=all"));
    if !all_off {
        let unknown = LabelOptions::unknown_policies(label);
        if !unknown.is_empty() {
            return Err(format!("{label}: no policy named {}", unknown.join(", ")));
        }
    }
    let mut config = LabelOptions::parse(label).apply(
        create_config_for_players(AiDifficulty::from_label(label), platform, 2),
        None,
    );
    if all_off {
        config.policies_off = PolicyRegistry::shared()
            .policy_ids()
            .fold(PolicyMask::EMPTY, PolicyMask::with);
    }
    Ok(config)
}

/// One game to play: decks by index, which deck sits in seat 0, and which
/// deck the treatment pilots.
#[derive(Debug, Clone, Copy)]
struct Job {
    decks: [usize; 2],
    seed: u64,
    /// Index into `decks` of the deck in seat 0.
    first: usize,
    /// Index into `decks` of the deck the treatment pilots.
    treated: usize,
}

struct Played {
    winner: Option<PlayerId>,
    turns: u32,
    actions: usize,
    stopped: Option<String>,
    /// Decisions made and time spent deciding, per seat.
    decisions: [u64; 2],
    decide_ms: [f64; 2],
    slowest_ms: [f64; 2],
    /// What each policy said, for the seat `stats_seat` names.
    counts: BTreeMap<String, PolicyCounts>,
    transcript: String,
}

fn render_log_entry(entry: &GameLogEntry) -> String {
    entry
        .segments
        .iter()
        .map(|segment| match segment {
            LogSegment::Text(text) => text.clone(),
            LogSegment::CardName { name, .. } => name.clone(),
            LogSegment::PlayerName { name, .. } => name.clone(),
            LogSegment::Number(number) => number.to_string(),
            LogSegment::Mana(mana) => mana.clone(),
            LogSegment::Zone(zone) => format!("{zone:?}"),
            LogSegment::Keyword(keyword) => keyword.clone(),
        })
        .collect()
}

/// One line on where the game stands as a turn starts: life totals and what
/// each seat holds and controls.
fn turn_header(state: &GameState) -> String {
    use std::fmt::Write as _;
    let names = |ids: &mut dyn Iterator<Item = engine::types::identifiers::ObjectId>| {
        let mut names: Vec<String> = ids
            .filter_map(|id| state.objects.get(&id).map(|object| object.name.clone()))
            .collect();
        names.sort();
        names.join(", ")
    };
    let mut text = format!(
        "\n== Turn {} (seat {} to play)\n",
        state.turn_number, state.active_player.0
    );
    for player in &state.players {
        let _ = writeln!(
            text,
            "   seat {} life {} library {} | hand: {} | board: {}",
            player.id.0,
            player.life,
            player.library.len(),
            names(&mut player.hand.iter().copied()),
            names(&mut state.battlefield.iter().copied().filter(|id| {
                state
                    .objects
                    .get(id)
                    .is_some_and(|object| object.controller == player.id)
            })),
        );
    }
    text
}

fn play(
    db: &CardDatabase,
    payload: &DeckPayload,
    seed: u64,
    configs: [&AiConfig; 2],
    stats_seat: Option<usize>,
    keep_transcript: bool,
    explain: bool,
) -> Played {
    let mut state = GameState::new_two_player(seed);
    load_and_hydrate_decks(&mut state, payload, Some(db));
    engine::game::engine::start_game(&mut state);

    let players: HashSet<PlayerId> = [PlayerId(0), PlayerId(1)].into_iter().collect();
    let configs: HashMap<PlayerId, AiConfig> = [0u8, 1]
        .into_iter()
        .map(|seat| {
            (
                PlayerId(seat),
                configs[usize::from(seat)].clone().into_measurement(seed),
            )
        })
        .collect();
    let session = phase_ai::session::AiSession::arc_from_game(&state);
    // Each seat has its own generator, so a change to one seat's setting does
    // not change what the other seat draws.
    let mut rngs = [0u64, 1].map(|seat| {
        StdRng::seed_from_u64(phase_ai::determinize::splitmix64(
            seed ^ (seat + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15),
        ))
    });

    let start = Instant::now();
    let mut played = Played {
        winner: None,
        turns: 0,
        actions: 0,
        stopped: None,
        decisions: [0; 2],
        decide_ms: [0.0; 2],
        slowest_ms: [0.0; 2],
        counts: BTreeMap::new(),
        transcript: String::new(),
    };
    let mut shown_turn = 0;
    stats::take();
    while !matches!(state.waiting_for, WaitingFor::GameOver { .. }) {
        if played.actions >= MAX_ACTIONS {
            played.stopped = Some(format!("no end after {MAX_ACTIONS} actions"));
            break;
        }
        if start.elapsed() > GAME_TIMEOUT {
            played.stopped = Some(format!("no end after {} s", GAME_TIMEOUT.as_secs()));
            break;
        }
        let Some((_, actor)) = eligible_ai_decision(&state, &players) else {
            played.stopped = Some(format!("nobody to act: {:?}", state.waiting_for));
            break;
        };
        let seat = usize::from(actor.0).min(1);
        if keep_transcript && state.turn_number != shown_turn {
            shown_turn = state.turn_number;
            played.transcript.push_str(&turn_header(&state));
        }
        let scores = if keep_transcript && explain {
            let mut scores =
                phase_ai::search::score_candidates(&state, actor, &configs[&PlayerId(actor.0)]);
            scores.sort_by(|a, b| b.1.total_cmp(&a.1));
            // What the policies said while scoring for the transcript is not
            // part of the decision counted below.
            stats::take();
            scores
        } else {
            Vec::new()
        };
        let before = Instant::now();
        let step = run_ai_action(&mut state, &players, &configs, &mut rngs[seat], &session);
        let ms = before.elapsed().as_secs_f64() * 1000.0;
        played.decisions[seat] += 1;
        played.decide_ms[seat] += ms;
        played.slowest_ms[seat] = played.slowest_ms[seat].max(ms);
        let said = stats::take();
        if stats_seat == Some(seat) {
            for (name, counts) in said {
                played.counts.entry(name).or_default().add(&counts);
            }
        }
        match step {
            std::ops::ControlFlow::Continue(result) => {
                played.actions += 1;
                if scores.len() > 1 {
                    use std::fmt::Write as _;
                    let short = |action: &engine::types::actions::GameAction| {
                        format!("{action:?}").chars().take(110).collect::<String>()
                    };
                    let _ = writeln!(
                        played.transcript,
                        "  [seat {seat} chose {}]",
                        short(&result.action)
                    );
                    for (action, score) in scores.iter().take(6) {
                        let _ = writeln!(played.transcript, "      {score:9.2}  {}", short(action));
                    }
                }
                if keep_transcript {
                    for entry in &result.log_entries {
                        played.transcript.push_str(&render_log_entry(entry));
                        played.transcript.push('\n');
                    }
                }
            }
            std::ops::ControlFlow::Break(stop) => {
                let text = format!("{stop:?}");
                played.stopped = Some(text.chars().take(300).collect());
                break;
            }
        }
    }
    if let WaitingFor::GameOver { winner } = &state.waiting_for {
        played.winner = *winner;
    }
    played.turns = state.turn_number;
    played
}

/// Two-sided sign test: the chance of a split at least this uneven between
/// `wins` and `losses` when each is as likely as the other.
fn sign_test(wins: u64, losses: u64) -> f64 {
    let n = wins + losses;
    if n == 0 {
        return 1.0;
    }
    let k = wins.min(losses);
    // Sum of C(n, i) / 2^n for i <= k, in logs to stay finite for large n.
    let mut log_choose = 0.0f64;
    let mut tail = 0.0f64;
    let log_half_n = -(n as f64) * std::f64::consts::LN_2;
    for i in 0..=k {
        if i > 0 {
            log_choose += ((n - i + 1) as f64).ln() - (i as f64).ln();
        }
        tail += (log_choose + log_half_n).exp();
    }
    (2.0 * tail).min(1.0)
}

fn main() -> ExitCode {
    let mut cards: Option<PathBuf> = None;
    let mut deck_paths: Vec<PathBuf> = Vec::new();
    let mut treatment = DEFAULT_LABEL.to_string();
    let mut baseline = DEFAULT_LABEL.to_string();
    let mut seeds: u64 = 1;
    let mut seed: u64 = 1;
    let mut jobs: usize = 1;
    let mut platform = Platform::Wasm;
    let mut mirrors = false;
    let mut out: Option<PathBuf> = None;
    let mut stats_out: Option<PathBuf> = None;
    let mut logs: Option<PathBuf> = None;
    let mut explain = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next();
        match arg.as_str() {
            "--cards" => cards = value().map(PathBuf::from),
            "--decks" => match value() {
                Some(list) => deck_paths = list.split(',').map(PathBuf::from).collect(),
                None => return usage(),
            },
            "--treatment" => match value() {
                Some(label) => treatment = label,
                None => return usage(),
            },
            "--baseline" => match value() {
                Some(label) => baseline = label,
                None => return usage(),
            },
            "--seeds" => match value().and_then(|v| v.parse().ok()) {
                Some(n) => seeds = n,
                None => return usage(),
            },
            "--seed" => match value().and_then(|v| v.parse().ok()) {
                Some(n) => seed = n,
                None => return usage(),
            },
            "--jobs" => match value().and_then(|v| v.parse().ok()) {
                Some(n) if n > 0 => jobs = n,
                _ => return usage(),
            },
            "--platform" => match value().as_deref() {
                Some("wasm") => platform = Platform::Wasm,
                Some("native") => platform = Platform::Native,
                _ => return usage(),
            },
            "--mirrors" => mirrors = true,
            "--out" => out = value().map(PathBuf::from),
            "--stats" => stats_out = value().map(PathBuf::from),
            "--logs" => logs = value().map(PathBuf::from),
            "--explain" => explain = true,
            _ => return usage(),
        }
    }
    let Some(cards) = cards else {
        return usage();
    };
    if deck_paths.is_empty() || (deck_paths.len() < 2 && !mirrors) {
        return usage();
    }
    let configs = match (
        config_for(&treatment, platform),
        config_for(&baseline, platform),
    ) {
        (Ok(t), Ok(b)) => [t, b],
        (Err(error), _) | (_, Err(error)) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let db = match CardDatabase::from_export(&cards) {
        Ok(db) => db,
        Err(error) => {
            eprintln!("could not load {}: {error}", cards.display());
            return ExitCode::FAILURE;
        }
    };
    let combos = ComboTable::default();
    let mut lists = Vec::new();
    for path in &deck_paths {
        match read_deck(path) {
            Ok(list) => lists.push(list),
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        }
    }
    let labels: Vec<String> = deck_paths.iter().map(|path| label_of(path)).collect();
    // A card the database does not know would quietly leave a deck short.
    for (list, label) in lists.iter().zip(&labels) {
        let payload = resolve_deck_list(
            &db,
            &combos,
            &DeckList {
                player: list.clone(),
                opponent: list.clone(),
                ..Default::default()
            },
        );
        let resolved: u32 = payload.player.main_deck.iter().map(|e| e.count).sum();
        if resolved as usize != list.main_deck.len() {
            eprintln!(
                "{label}: {resolved} of {} cards are in the card data",
                list.main_deck.len()
            );
            return ExitCode::FAILURE;
        }
    }

    let mut pairs = Vec::new();
    for a in 0..lists.len() {
        for b in a..lists.len() {
            if a != b || mirrors {
                pairs.push([a, b]);
            }
        }
    }
    let mut queue = Vec::new();
    for index in 0..seeds {
        for decks in &pairs {
            // A deck against itself has one seating, not two.
            let seatings = if decks[0] == decks[1] { 1 } else { 2 };
            for first in 0..seatings {
                for treated in 0..2 {
                    queue.push(Job {
                        decks: *decks,
                        seed: seed + index,
                        first,
                        treated,
                    });
                }
            }
        }
    }
    let total = queue.len();
    if let Some(dir) = &logs {
        if let Err(error) = std::fs::create_dir_all(dir) {
            eprintln!("{}: {error}", dir.display());
            return ExitCode::FAILURE;
        }
    }
    if stats_out.is_some() {
        stats::enable();
    }

    let sink: Box<dyn Write + Send> = match &out {
        Some(path) => match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            Ok(file) => Box::new(file),
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                return ExitCode::FAILURE;
            }
        },
        None => Box::new(std::io::stdout()),
    };
    let sink = Mutex::new(sink);
    let next = AtomicUsize::new(0);
    // wins, losses, draws or unfinished for the treatment; decisions and
    // deciding time for [treatment, baseline].
    #[derive(Default)]
    struct Tally {
        wins: u64,
        losses: u64,
        other: u64,
        decisions: [u64; 2],
        decide_ms: [f64; 2],
        slowest_ms: [f64; 2],
        counts: BTreeMap<String, PolicyCounts>,
        by_deck: BTreeMap<String, [u64; 2]>,
    }
    let tally = Mutex::new(Tally::default());
    let started = Instant::now();
    let db = Arc::new(db);

    std::thread::scope(|scope| {
        for _ in 0..jobs.min(total.max(1)) {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(job) = queue.get(index) else {
                    break;
                };
                let seat_decks = [job.decks[job.first], job.decks[1 - job.first]];
                let payload = resolve_deck_list(
                    &db,
                    &combos,
                    &DeckList {
                        player: lists[seat_decks[0]].clone(),
                        opponent: lists[seat_decks[1]].clone(),
                        ..Default::default()
                    },
                );
                // Seat 0 holds decks[first]; the treatment pilots decks[treated].
                let treatment_seat = usize::from(job.first != job.treated);
                let seat_configs = if treatment_seat == 0 {
                    [&configs[0], &configs[1]]
                } else {
                    [&configs[1], &configs[0]]
                };
                let stats_seat = stats_out.is_some().then_some(1 - treatment_seat);
                let begun = Instant::now();
                let played = play(
                    &db,
                    &payload,
                    job.seed,
                    seat_configs,
                    stats_seat,
                    logs.is_some(),
                    explain,
                );
                let result = match played.winner {
                    Some(seat) if usize::from(seat.0) == treatment_seat => "win",
                    Some(_) => "loss",
                    None => "none",
                };
                let treated_deck = &labels[job.decks[job.treated]];
                if let Some(dir) = &logs {
                    let name = format!(
                        "{}--{}-s{}-t{treatment_seat}.txt",
                        labels[seat_decks[0]], labels[seat_decks[1]], job.seed
                    );
                    let head = format!(
                        "seat 0: {} ({})\nseat 1: {} ({})\nresult for the treatment (seat {treatment_seat}): {result}\n",
                        labels[seat_decks[0]],
                        if treatment_seat == 0 { &treatment } else { &baseline },
                        labels[seat_decks[1]],
                        if treatment_seat == 1 { &treatment } else { &baseline },
                    );
                    let _ = std::fs::write(dir.join(name), head + &played.transcript);
                }
                let line = serde_json::json!({
                    "seat0": labels[seat_decks[0]],
                    "seat1": labels[seat_decks[1]],
                    "seed": job.seed,
                    "treatment": treatment,
                    "baseline": baseline,
                    "treatmentSeat": treatment_seat,
                    "treatmentDeck": treated_deck,
                    "result": result,
                    "turns": played.turns,
                    "actions": played.actions,
                    "stopped": played.stopped,
                    "decisions": played.decisions,
                    "decideMs": played.decide_ms,
                    "slowestMs": played.slowest_ms,
                    "ms": begun.elapsed().as_millis() as u64,
                });
                {
                    let mut sink = sink.lock().expect("output lock");
                    let _ = writeln!(sink, "{line}");
                    let _ = sink.flush();
                }
                let mut tally = tally.lock().expect("tally lock");
                let by_deck = tally.by_deck.entry(treated_deck.clone()).or_default();
                match result {
                    "win" => by_deck[0] += 1,
                    "loss" => by_deck[1] += 1,
                    _ => {}
                }
                match result {
                    "win" => tally.wins += 1,
                    "loss" => tally.losses += 1,
                    _ => tally.other += 1,
                }
                for (side, seat) in [treatment_seat, 1 - treatment_seat].into_iter().enumerate() {
                    tally.decisions[side] += played.decisions[seat];
                    tally.decide_ms[side] += played.decide_ms[seat];
                    tally.slowest_ms[side] = tally.slowest_ms[side].max(played.slowest_ms[seat]);
                }
                for (name, counts) in &played.counts {
                    tally.counts.entry(name.clone()).or_default().add(counts);
                }
                let done = tally.wins + tally.losses + tally.other;
                if done % 20 == 0 || done as usize == total {
                    eprintln!(
                        "{done}/{total} games, treatment {}-{} ({} unfinished), {:.0} s",
                        tally.wins,
                        tally.losses,
                        tally.other,
                        started.elapsed().as_secs_f64()
                    );
                }
            });
        }
    });

    let tally = tally.into_inner().expect("tally lock");
    let decided = tally.wins + tally.losses;
    let rate = if decided == 0 {
        0.5
    } else {
        tally.wins as f64 / decided as f64
    };
    let mean = |side: usize| tally.decide_ms[side] / tally.decisions[side].max(1) as f64;
    let summary = serde_json::json!({
        "treatment": treatment,
        "baseline": baseline,
        "games": total,
        "wins": tally.wins,
        "losses": tally.losses,
        "unfinished": tally.other,
        "winRate": rate,
        "standardError": if decided == 0 { 0.0 } else { (rate * (1.0 - rate) / decided as f64).sqrt() },
        "signTestP": sign_test(tally.wins, tally.losses),
        "meanDecisionMs": { "treatment": mean(0), "baseline": mean(1) },
        "slowestDecisionMs": { "treatment": tally.slowest_ms[0], "baseline": tally.slowest_ms[1] },
        "byTreatmentDeck": tally.by_deck,
        "seconds": started.elapsed().as_secs_f64(),
    });
    eprintln!("{summary}");
    if let Some(path) = stats_out {
        let text = serde_json::to_string_pretty(&tally.counts).unwrap_or_default();
        if let Err(error) = std::fs::write(&path, text) {
            eprintln!("{}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_even_split_is_no_evidence_and_a_sweep_is() {
        assert!((sign_test(10, 10) - 1.0).abs() < 1e-9);
        // 2 * (1/2)^10
        assert!((sign_test(10, 0) - 2.0 / 1024.0).abs() < 1e-12);
        assert!((sign_test(0, 10) - 2.0 / 1024.0).abs() < 1e-12);
        assert_eq!(sign_test(0, 0), 1.0);
    }

    #[test]
    fn a_label_names_the_policies_it_switches_off() {
        let config =
            config_for("Medium+read=standard+off=tapcost", Platform::Wasm).expect("known policy");
        let registry = PolicyRegistry::shared();
        let tap_cost = registry.policy_named("TapCost").expect("registered");
        assert!(config.policies_off.contains(tap_cost));
        assert!(config.hand_reading.is_some());
        assert!(config_for("Medium+off=NoSuchPolicy", Platform::Wasm).is_err());
        assert!(config_for("Strongest", Platform::Wasm).is_err());
        let all = config_for("Medium+off=all", Platform::Wasm).expect("all");
        assert!(registry
            .policy_ids()
            .all(|id| all.policies_off.contains(id)));
        assert!(config_for("Medium", Platform::Wasm)
            .expect("plain")
            .policies_off
            .is_empty());
    }

    /// The baseline of a measurement is spelled with these keys, so a key
    /// that silently did nothing would compare a setting with itself.
    #[test]
    fn a_label_can_spell_the_bot_before_this_change() {
        use phase_ai::config::{DamageClock, ForcedMoves};
        use phase_ai::deck_profile::ArchetypeMultipliers;

        let now = config_for("Medium+read=standard", Platform::Wasm).expect("plain");
        assert_eq!(now.damage_clock, DamageClock::Priced);
        assert_eq!(now.forced_moves, ForcedMoves::Charged);
        let before = config_for("Medium+read=standard+clock=off", Platform::Wasm).expect("keys");
        assert_eq!(before.damage_clock, DamageClock::Ignored);
        assert_eq!(now.temperature, before.temperature);
        for mistyped in [
            "Medium+clock=of",
            "Medium+tmp=0.3",
            "Medium+nodes=many",
            "Medium+temp=-1",
        ] {
            assert!(config_for(mistyped, Platform::Wasm).is_err(), "{mistyped}");
        }
        assert!(config_for("Medium+read=standard+off=all", Platform::Wasm).is_ok());
        let tried =
            config_for("Medium+temp=0.3+forced=free", Platform::Wasm).expect("measuring keys");
        assert_eq!(tried.temperature, 0.3);
        assert_eq!(tried.forced_moves, ForcedMoves::Free);
        assert_eq!(now.search.max_nodes, before.search.max_nodes);
        let flat = config_for("Medium+arch=flat", Platform::Wasm).expect("arch");
        assert_eq!(flat.archetype_multipliers.combo, [1.0; 9]);
        assert_eq!(
            now.archetype_multipliers.combo,
            ArchetypeMultipliers::default().combo
        );
        let wider = config_for("Medium+nodes=48+depth=3", Platform::Wasm).expect("search keys");
        assert_eq!((wider.search.max_nodes, wider.search.max_depth), (48, 3));
    }
}
