//! Play games between two bots and write each one as a decision log.
//!
//! ```text
//! phase-bot-games --cards card-data.json --a DECK.txt --b DECK.txt --out DIR
//!                 [--games N] [--seed S] [--bot LABEL]
//! ```
//!
//! A DECK file has one `N Card Name` line per card; `#` starts a comment and
//! a `sideboard` line starts the sideboard, which a single game does not use.
//! LABEL is a bot setting as the game client writes it (default
//! `Medium+read=standard`, the team table's strongest bot: it does not see
//! hidden cards). Deck A sits in seat 0 when the game's seed is even and in
//! seat 1 when it is odd, so a seed names one game whatever run it is part of.
//!
//! Each game is written to `DIR/A--B-sSEED.jsonl` in the format of
//! `server_core::decision_log`, with both seats marked as bots, so
//! `phase-decisions` reads it like a game played on the table. One JSON line
//! per game goes to stdout: the decks, the seed, the seat deck A sat in, the
//! winner and how long the game was.
//!
//! The search is bounded by positions looked at and not by time
//! (`AiConfig::into_measurement`), so a seed plays the same game again on any
//! machine.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use decision_record::{Accepted, Decider, Host, LogInfo, Recorder};
use engine::database::{CardDatabase, ComboTable};
use engine::game::deck_loading::{load_and_hydrate_decks, DeckPayload, PlayerDeckPayload};
use engine::game::engine::verified_ai_stack_pass_player;
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::player::PlayerId;
use engine::types::replay::RecordedActionKind;
use phase_ai::auto_play::{eligible_ai_decision, run_ai_action};
use phase_ai::config::{create_config_for_players, AiDifficulty, Platform};
use phase_ai::hand_reading::LabelOptions;
use rand::rngs::StdRng;
use rand::SeedableRng;
use server_core::deck_resolve::resolve_deck;
use server_core::starter_decks::DeckData;

/// A game that has not ended after this many actions is set aside.
const MAX_ACTIONS: usize = 20_000;

fn usage() -> ExitCode {
    eprintln!(
        "usage: phase-bot-games --cards card-data.json --a DECK.txt --b DECK.txt --out DIR \
         [--games N] [--seed S] [--bot LABEL]"
    );
    ExitCode::from(2)
}

/// A deck file's main deck and sideboard, one name per copy.
fn read_deck(path: &Path) -> Result<DeckData, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut deck = DeckData::default();
    let mut sideboard = false;
    let mut gap = false;
    for (number, line) in text.lines().enumerate() {
        let blank = line.trim().is_empty();
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            gap |= blank && !deck.main_deck.is_empty();
            continue;
        }
        if line.eq_ignore_ascii_case("sideboard") {
            sideboard = true;
            continue;
        }
        // A list that parts its sideboard with a blank line alone would be
        // read as one deck of 75.
        if gap && !sideboard {
            return Err(format!(
                "{}: line {} follows a blank line: write `sideboard` where the sideboard starts",
                path.display(),
                number + 1
            ));
        }
        let entry = line
            .split_once(' ')
            .and_then(|(count, name)| Some((count.parse::<usize>().ok()?, name.trim())));
        let Some((count, name)) = entry else {
            return Err(format!(
                "{}: line {} is not `N Card Name`",
                path.display(),
                number + 1
            ));
        };
        let list = if sideboard {
            &mut deck.sideboard
        } else {
            &mut deck.main_deck
        };
        list.extend(std::iter::repeat_n(name.to_string(), count));
    }
    Ok(deck)
}

fn label_of(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

struct Played {
    winner: Option<PlayerId>,
    turns: u32,
    actions: usize,
    /// Why the game stopped before it ended, if it did.
    stopped: Option<String>,
    lines: Vec<String>,
}

fn play(
    db: &CardDatabase,
    seats: [&PlayerDeckPayload; 2],
    names: [&str; 2],
    game: &str,
    seed: u64,
    bot: &str,
) -> Played {
    let payload = DeckPayload {
        player: seats[0].clone(),
        opponent: seats[1].clone(),
        ..Default::default()
    };
    let mut state = GameState::new_two_player(seed);
    load_and_hydrate_decks(&mut state, &payload, Some(db));
    engine::game::engine::start_game(&mut state);

    let players: HashSet<PlayerId> = [PlayerId(0), PlayerId(1)].into_iter().collect();
    let config = LabelOptions::parse(bot).apply(
        create_config_for_players(AiDifficulty::from_label(bot), Platform::Native, 2)
            .into_measurement(seed),
        None,
    );
    let configs: HashMap<PlayerId, _> = players.iter().map(|p| (*p, config.clone())).collect();
    let session = phase_ai::session::AiSession::arc_from_game(&state);
    let mut rng = StdRng::seed_from_u64(seed);

    let info = LogInfo {
        game: game.to_string(),
        build: std::env::var("PHASE_BUILD").ok(),
        host: Host::Server,
        seats: vec![
            Decider::Bot {
                settings: bot.to_string(),
            };
            2
        ],
        card_data_sha256: None,
    };
    let mut recorder = Recorder::new(info, names.iter().map(|n| n.to_string()).collect(), false);
    // The log's clock: one second a decision, so a game reads the same on
    // every run.
    let mut now_ms: u64 = 0;
    let mut actions = 0;
    let mut stopped = None;
    while !matches!(state.waiting_for, WaitingFor::GameOver { .. }) {
        if actions >= MAX_ACTIONS {
            stopped = Some(format!("no end after {MAX_ACTIONS} actions"));
            break;
        }
        let Some((semantic_owner, actor)) = eligible_ai_decision(&state, &players) else {
            stopped = Some(format!("nobody to act: {:?}", state.waiting_for));
            break;
        };
        now_ms += 1000;
        recorder.begin(&state, now_ms);
        let before = state.clone();
        match run_ai_action(&mut state, &players, &configs, &mut rng, &session) {
            std::ops::ControlFlow::Continue(result) => {
                let kind = if verified_ai_stack_pass_player(&before, &result.action).is_some() {
                    RecordedActionKind::VerifiedAiPriorityPass { semantic_owner }
                } else {
                    recorder.interaction_kind(Some(semantic_owner), &result.action)
                };
                recorder.record(
                    Accepted {
                        actor,
                        action: &result.action,
                        kind,
                        state_after: &state,
                    },
                    now_ms,
                );
                recorder.finish_if_over(&state, now_ms);
                actions += 1;
            }
            std::ops::ControlFlow::Break(stop) => {
                stopped = Some(format!("{stop:?}"));
                break;
            }
        }
    }
    let mut lines = recorder.drain();
    if let Some(reason) = &stopped {
        lines.push(
            decision_record::unfinished_line(reason, &decision_record::timestamp(now_ms))
                .to_string(),
        );
    }
    let winner = match &state.waiting_for {
        WaitingFor::GameOver { winner } => *winner,
        _ => None,
    };
    Played {
        winner,
        turns: state.turn_number,
        actions,
        stopped,
        lines,
    }
}

fn main() -> ExitCode {
    let mut cards: Option<PathBuf> = None;
    let mut decks: [Option<PathBuf>; 2] = [None, None];
    let mut out: Option<PathBuf> = None;
    let mut games: u64 = 1;
    let mut seed: u64 = 1;
    let mut bot = "Medium+read=standard".to_string();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next();
        match arg.as_str() {
            "--cards" => cards = value().map(PathBuf::from),
            "--a" => decks[0] = value().map(PathBuf::from),
            "--b" => decks[1] = value().map(PathBuf::from),
            "--out" => out = value().map(PathBuf::from),
            "--games" => match value().and_then(|v| v.parse().ok()) {
                Some(n) => games = n,
                None => return usage(),
            },
            "--seed" => match value().and_then(|v| v.parse().ok()) {
                Some(n) => seed = n,
                None => return usage(),
            },
            "--bot" => match value() {
                Some(label) => bot = label,
                None => return usage(),
            },
            _ => return usage(),
        }
    }
    let (Some(cards), [Some(deck_a), Some(deck_b)], Some(out)) = (cards, decks, out) else {
        return usage();
    };
    // An unknown difficulty would play as Medium under the name typed.
    let difficulty = bot.split('+').next().unwrap_or(&bot).trim();
    if !phase_ai::config::ACCEPTED_DIFFICULTY_LABELS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(difficulty))
    {
        eprintln!(
            "--bot {bot}: the difficulty is one of {}",
            phase_ai::config::ACCEPTED_DIFFICULTY_LABELS.join(", ")
        );
        return ExitCode::from(2);
    }
    let db = match CardDatabase::from_export(&cards) {
        Ok(db) => Arc::new(db),
        Err(error) => {
            eprintln!("could not load {}: {error}", cards.display());
            return ExitCode::FAILURE;
        }
    };
    let combos = ComboTable::default();
    let mut payloads = Vec::new();
    for path in [&deck_a, &deck_b] {
        let resolved = read_deck(path).and_then(|deck| resolve_deck(&db, &combos, &deck));
        match resolved {
            Ok(payload) => payloads.push(payload),
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                return ExitCode::FAILURE;
            }
        }
    }
    if let Err(error) = std::fs::create_dir_all(&out) {
        eprintln!("{}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    let labels = [label_of(&deck_a), label_of(&deck_b)];
    let stdout = std::io::stdout();
    for index in 0..games {
        let game_seed = seed + index;
        // Deck A's seat follows the game's seed, so a seed alone names a
        // game: seat 0 on an even seed, seat 1 on an odd one.
        let a_seat = (game_seed % 2) as usize;
        let b_seat = 1 - a_seat;
        let mut seats = [&payloads[0], &payloads[1]];
        let mut names = [labels[0].as_str(), labels[1].as_str()];
        if a_seat == 1 {
            seats.swap(0, 1);
            names.swap(0, 1);
        }
        let game = format!("{}--{}-s{game_seed}", labels[0], labels[1]);
        let start = Instant::now();
        let played = play(&db, seats, names, &game, game_seed, &bot);
        let path = out.join(format!("{game}.jsonl"));
        let text: String = played
            .lines
            .iter()
            .map(|line| format!("{line}\n"))
            .collect();
        if let Err(error) = std::fs::write(&path, text) {
            eprintln!("{}: {error}", path.display());
            return ExitCode::FAILURE;
        }
        let winner = played.winner.map(|seat| {
            if usize::from(seat.0) == a_seat {
                "a"
            } else if usize::from(seat.0) == b_seat {
                "b"
            } else {
                "?"
            }
        });
        let line = serde_json::json!({
            "a": labels[0],
            "b": labels[1],
            "seed": game_seed,
            "bot": bot,
            "aSeat": a_seat,
            "winner": winner,
            "turns": played.turns,
            "actions": played.actions,
            "stopped": played.stopped,
            "ms": start.elapsed().as_millis() as u64,
            "log": path.display().to_string(),
        });
        let mut lock = stdout.lock();
        if writeln!(lock, "{line}").is_err() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use server_core::position::export_positions;

    fn list() -> PlayerDeckPayload {
        let mut deck = DeckData::default();
        for (name, count) in [
            ("Mountain", 12),
            ("Forest", 12),
            ("Grizzly Bears", 6),
            ("Llanowar Elves", 6),
            ("Raging Goblin", 6),
            ("Lightning Bolt", 6),
            ("Shock", 6),
            ("Giant Growth", 6),
        ] {
            deck.main_deck
                .extend(std::iter::repeat_n(name.to_string(), count));
        }
        let db = CardDatabase::from_integration_fixture().unwrap();
        resolve_deck(&db, &ComboTable::default(), &deck).unwrap()
    }

    /// A game the bots play is a log the table's tools read: it ends with the
    /// result, every decision in it replays, and positions come out of it for
    /// both seats. The same seed plays the same game again.
    #[test]
    fn a_bot_game_is_a_log_that_replays_whole_and_repeats() {
        let db = Arc::new(CardDatabase::from_integration_fixture().unwrap());
        let deck = list();
        let game = |seed| play(&db, [&deck, &deck], ["one", "two"], "T", seed, "Easy");
        let played = game(11);
        assert_eq!(played.stopped, None);
        assert!(played.winner.is_some(), "a game between these lists ends");
        let text: String = played
            .lines
            .iter()
            .map(|line| format!("{line}\n"))
            .collect();
        assert!(played.lines[0].contains("\"t\":\"start\""));
        assert!(played.lines.last().unwrap().contains("\"t\":\"end\""));
        let acts = played
            .lines
            .iter()
            .filter(|line| line.contains("\"t\":\"act\""))
            .count();
        assert_eq!(acts, played.actions);

        let export = export_positions(&text, &db, None).unwrap();
        assert_eq!(export.summary.decisions, acts);
        assert_eq!(export.summary.unverified, 0, "every decision replays");
        assert!(export.summary.turn_starts >= 4, "{:?}", export.summary);
        for seat in ["A", "B"] {
            assert!(
                export
                    .positions
                    .iter()
                    .any(|p| p.decision.seat == seat && !p.window.is_empty()),
                "seat {seat} has a position with plays"
            );
        }

        assert_eq!(game(11).lines, played.lines, "one seed, one game");
        assert_ne!(game(12).lines, played.lines);
    }

    #[test]
    fn a_deck_file_is_counts_and_names_with_a_sideboard() {
        let dir = std::env::temp_dir().join(format!("phase-bot-games-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("deck.txt");
        std::fs::write(
            &path,
            "# a comment\n2 Grizzly Bears\n1 Fire // Ice  # split\n\nsideboard\n3 Shock\n",
        )
        .unwrap();
        let deck = read_deck(&path).unwrap();
        assert_eq!(
            deck.main_deck,
            ["Grizzly Bears", "Grizzly Bears", "Fire // Ice"]
        );
        assert_eq!(deck.sideboard, ["Shock", "Shock", "Shock"]);
        std::fs::write(&path, "Grizzly Bears\n").unwrap();
        assert!(read_deck(&path).is_err());
        // A sideboard parted by a blank line alone is not taken for more
        // of the deck.
        std::fs::write(&path, "2 Grizzly Bears\n\n3 Shock\n").unwrap();
        assert!(read_deck(&path).is_err());
    }
}
