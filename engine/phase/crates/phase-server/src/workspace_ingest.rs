//! Reports finished matches to the team workspace (mtg-hillengine `workspace/`).
//!
//! Off unless `PHASE_WORKSPACE_URL` is set. When a match ends on this server,
//! the terminal path hands its session to [`report_finished_match`], which
//! builds the workspace's `GameRecord` (see `workspace/shared/engine.ts` in
//! mtg-hillengine) and puts it in the workspace outbox (`workspace_outbox`),
//! which keeps it, on disk when it can, until
//! `POST {PHASE_WORKSPACE_URL}/api/ingest/match` takes it (bearer
//! `PHASE_WORKSPACE_TOKEN` when set). The workspace dedupes by `recordId`, so
//! a record sent twice (a retried terminal commit) updates the same match.
//!
//! Matches with an AI seat are not reported: the workspace tracks games
//! between teammates. A sandbox match (debug tools on) is reported as
//! exploration, so it never counts toward matchup numbers.

use engine::game::deck_loading::DeckEntry;
use engine::types::format::GameFormat;
use engine::types::game_state::{GameState, PlayerDeckPool};
use engine::types::match_config::{AssistMode, MatchGameResult, MatchPhase};
use engine::types::player::PlayerId;
use serde_json::{json, Value};
use server_core::session::GameSession;
use tracing::info;

use crate::workspace_outbox;

/// Start reporting if `PHASE_WORKSPACE_URL` is set. Call once, from inside
/// the runtime, at startup.
pub fn start_from_env() {
    if workspace_outbox::get().is_none() {
        info!("workspace match reporting off (set PHASE_WORKSPACE_URL to enable)");
    }
}

/// Queue the workspace record for a session whose match has just ended.
/// A no-op when reporting is off or the match is not one the workspace tracks.
pub fn report_finished_match(session: &GameSession) {
    let Some(outbox) = workspace_outbox::get() else {
        return;
    };
    let ai_seat = |seat: PlayerId| session.ai_seats.contains(&seat);
    let Some(record) = match_record(
        &session.state,
        &session.game_code,
        session.full_runtime.as_ref().map(|r| r.key.generation),
        &session.display_names,
        ai_seat,
    ) else {
        return;
    };
    outbox.add_match(&record);
}

/// The workspace `GameRecord` for a finished two-player match, or `None` when
/// the match is unfinished, has an AI seat, or is not a two-player game.
pub(crate) fn match_record(
    state: &GameState,
    game_code: &str,
    generation: Option<u64>,
    display_names: &[String],
    is_ai_seat: impl Fn(PlayerId) -> bool,
) -> Option<Value> {
    if state.players.len() != 2 || state.match_phase != MatchPhase::Completed {
        return None;
    }
    if (0..2).any(|seat| is_ai_seat(PlayerId(seat))) {
        return None;
    }

    let finished: &[MatchGameResult] = state.match_games.as_deref().map_or(&[], Vec::as_slice);
    let mut games: Vec<Value> = finished.iter().map(game_json).collect();
    // A match forfeit (match concede, kick, disconnect) ends the game in
    // progress without a game result; record that game for the forfeit winner.
    // Between games there is no game in progress, so none is added.
    if let Some(forfeit) = &state.match_forfeit_result {
        let in_progress_recorded = finished.iter().any(|g| g.game_number == state.game_number);
        if !in_progress_recorded && !forfeit.between_games {
            let mut game = game_json(&MatchGameResult {
                game_number: state.game_number,
                starting_player: state.current_starting_player,
                winner: Some(forfeit.winner),
                turns: state.turn_number,
            });
            game["endReason"] = json!("forfeit");
            games.push(game);
        }
    }
    if games.is_empty() {
        return None;
    }

    let seat = |id: u8| {
        let player = display_names
            .get(id as usize)
            .filter(|n| !n.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Player {}", id + 1));
        let deck = state
            .deck_pools
            .iter()
            .find(|p| p.player == PlayerId(id))
            .map(deck_json)
            .unwrap_or_else(|| json!({ "main": [], "side": [] }));
        json!({ "player": player, "deck": deck })
    };

    let mut record = json!({
        "engine": { "name": "phase-rs", "version": env!("CARGO_PKG_VERSION") },
        "recordId": match generation {
            Some(generation) => format!("{game_code}-{generation}-{:x}", state.rng_seed),
            None => format!("{game_code}-{:x}", state.rng_seed),
        },
        "format": workspace_format(state.format_config.format),
        "seats": [seat(0), seat(1)],
        "games": games,
        "complete": true,
    });
    // A forfeit decides the match whatever the game score says.
    if let Some(forfeit) = &state.match_forfeit_result {
        record["matchWinner"] = json!(forfeit.winner.0);
    }
    // How much help the table gave (rehearsal / practice / review), so the
    // workspace can split matchup numbers by it.
    let assist = state.match_config.assist;
    record["assist"] = json!(assist.workspace_name());
    // Sandbox tools could change the game state by hand, and a review match
    // is for trying other lines: never count either.
    if state.debug_mode || assist == AssistMode::Review {
        record["downgradeTo"] = json!("exploration");
    }
    Some(record)
}

/// The format the match was played in, as the workspace names it (the keys
/// of `FORMATS` in workspace/shared/legality.ts). The workspace files the
/// match in this format only. A format it doesn't track goes by its legality
/// key, or "other", and the workspace refuses the record rather than filing
/// it under the wrong format.
fn workspace_format(format: GameFormat) -> &'static str {
    match format {
        GameFormat::Standard => "standard",
        GameFormat::Pioneer => "pioneer",
        GameFormat::Modern => "modern",
        GameFormat::Limited => "limited",
        other => other.legality_key().unwrap_or("other"),
    }
}

fn game_json(game: &MatchGameResult) -> Value {
    json!({
        "number": game.game_number,
        "onPlay": game.starting_player.0,
        "winner": game.winner.map(|w| w.0),
        "turns": game.turns,
    })
}

/// The seat's registered 75 as it was for game 1 (sideboarding doesn't change
/// it): main deck, and sideboard with any companion.
fn deck_json(pool: &PlayerDeckPool) -> Value {
    let entries = |lists: &[&[DeckEntry]]| -> Vec<Value> {
        let mut out: Vec<(String, u32)> = Vec::new();
        for entry in lists.iter().flat_map(|l| l.iter()) {
            match out.iter_mut().find(|(name, _)| *name == entry.card.name) {
                Some((_, qty)) => *qty += entry.count,
                None => out.push((entry.card.name.clone(), entry.count)),
            }
        }
        out.into_iter()
            .filter(|(_, qty)| *qty > 0)
            .map(|(name, qty)| json!({ "name": name, "qty": qty }))
            .collect()
    };
    json!({
        "main": entries(&[pool.match_main()]),
        "side": entries(&[pool.match_sideboard(), &pool.registered_companion]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::types::match_config::{MatchForfeitCause, MatchForfeitResult};

    fn finished_bo3() -> GameState {
        let mut state = GameState::new_two_player(7);
        state.match_phase = MatchPhase::Completed;
        state.game_number = 2;
        state.match_games = Some(std::sync::Arc::new(vec![
            MatchGameResult {
                game_number: 1,
                starting_player: PlayerId(0),
                winner: Some(PlayerId(1)),
                turns: 11,
            },
            MatchGameResult {
                game_number: 2,
                starting_player: PlayerId(0),
                winner: Some(PlayerId(1)),
                turns: 8,
            },
        ]));
        state
    }

    fn names() -> Vec<String> {
        vec!["Sam".to_string(), "Ana".to_string()]
    }

    #[test]
    fn finished_match_becomes_a_complete_workspace_record() {
        let record = match_record(&finished_bo3(), "ABCD", Some(3), &names(), |_| false)
            .expect("a finished two-player match is reported");
        assert_eq!(record["engine"]["name"], "phase-rs");
        assert_eq!(record["complete"], true);
        assert_eq!(record["seats"][0]["player"], "Sam");
        assert_eq!(record["seats"][1]["player"], "Ana");
        assert_eq!(record["games"][0]["onPlay"], 0);
        assert_eq!(record["games"][1]["winner"], 1);
        assert_eq!(record["games"][1]["turns"], 8);
        assert!(record["recordId"].as_str().unwrap().starts_with("ABCD-3-"));
        assert!(record.get("downgradeTo").is_none());
        assert_eq!(record["format"], "standard");
        assert_eq!(record["assist"], "practice");
    }

    #[test]
    fn record_carries_the_assist_mode_and_review_never_counts() {
        let mut rehearsal = finished_bo3();
        rehearsal.match_config.assist = AssistMode::Rehearsal;
        let record = match_record(&rehearsal, "A", None, &names(), |_| false).unwrap();
        assert_eq!(record["assist"], "rehearsal");
        assert!(record.get("downgradeTo").is_none());

        let mut review = finished_bo3();
        review.match_config.assist = AssistMode::Review;
        let record = match_record(&review, "A", None, &names(), |_| false).unwrap();
        assert_eq!(record["assist"], "review");
        assert_eq!(record["downgradeTo"], "exploration");
    }

    #[test]
    fn record_names_the_format_the_match_was_played_in() {
        let mut modern = finished_bo3();
        modern.format_config = engine::types::format::FormatConfig::modern();
        let record = match_record(&modern, "A", None, &names(), |_| false).unwrap();
        assert_eq!(record["format"], "modern");
        assert_eq!(workspace_format(GameFormat::Pioneer), "pioneer");
        assert_eq!(workspace_format(GameFormat::Limited), "limited");
        assert_eq!(workspace_format(GameFormat::Legacy), "legacy");
    }

    #[test]
    fn unfinished_ai_and_sandbox_matches_are_handled() {
        let mut unfinished = finished_bo3();
        unfinished.match_phase = MatchPhase::BetweenGames;
        assert!(match_record(&unfinished, "A", None, &names(), |_| false).is_none());

        assert!(match_record(&finished_bo3(), "A", None, &names(), |p| p == PlayerId(1)).is_none());

        let mut sandbox = finished_bo3();
        sandbox.debug_mode = true;
        let record = match_record(&sandbox, "A", None, &names(), |_| false).unwrap();
        assert_eq!(record["downgradeTo"], "exploration");
    }

    #[test]
    fn match_forfeit_records_the_game_in_progress() {
        let mut state = finished_bo3();
        std::sync::Arc::make_mut(state.match_games.as_mut().unwrap()).truncate(1);
        state.match_forfeit_result = Some(MatchForfeitResult {
            winner: PlayerId(0),
            forfeiting_player: PlayerId(1),
            cause: MatchForfeitCause::MatchConcede,
            between_games: false,
        });
        let record = match_record(&state, "A", None, &names(), |_| false).unwrap();
        let games = record["games"].as_array().unwrap();
        assert_eq!(games.len(), 2);
        assert_eq!(games[1]["winner"], 0);
        assert_eq!(games[1]["endReason"], "forfeit");
        assert_eq!(record["matchWinner"], 0);
    }

    /// Seat 0 wins game 1, then concedes the match while sideboarding: seat 1
    /// wins the match and only game 1 was played.
    #[test]
    fn concede_between_games_adds_no_game_and_names_the_match_winner() {
        let mut state = finished_bo3();
        let games = std::sync::Arc::make_mut(state.match_games.as_mut().unwrap());
        games.truncate(1);
        games[0].winner = Some(PlayerId(0));
        state.match_forfeit_result = Some(MatchForfeitResult {
            winner: PlayerId(1),
            forfeiting_player: PlayerId(0),
            cause: MatchForfeitCause::MatchConcede,
            between_games: true,
        });
        let record = match_record(&state, "A", None, &names(), |_| false).unwrap();
        let games = record["games"].as_array().unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0]["winner"], 0);
        assert_eq!(record["matchWinner"], 1);
    }

    #[test]
    fn record_reports_the_match_registration_not_the_last_games_boarding() {
        use engine::types::card::CardFace;
        let entry = |name: &str, count: u32| DeckEntry {
            card: CardFace {
                name: name.to_string(),
                ..Default::default()
            },
            count,
        };
        let mut state = finished_bo3();
        let registered = PlayerDeckPool {
            player: PlayerId(0),
            // Game 2's starting partition: Shock boarded in for Bolt.
            registered_main: std::sync::Arc::new(vec![entry("Shock", 1)]),
            registered_sideboard: std::sync::Arc::new(vec![entry("Bolt", 1)]),
            match_registered_main: std::sync::Arc::new(vec![entry("Bolt", 1)]),
            match_registered_sideboard: std::sync::Arc::new(vec![entry("Shock", 1)]),
            ..Default::default()
        };
        state.deck_pools = vec![registered];
        let record = match_record(&state, "A", None, &names(), |_| false).unwrap();
        assert_eq!(record["seats"][0]["deck"]["main"][0]["name"], "Bolt");
        assert_eq!(record["seats"][0]["deck"]["side"][0]["name"], "Shock");
    }
}
