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

use decision_record::record;
use engine::types::game_state::GameState;
use engine::types::player::PlayerId;
use serde_json::Value;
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
    if (0..state.players.len() as u8).any(|seat| is_ai_seat(PlayerId(seat))) {
        return None;
    }
    let record_id = record::record_id(game_code, generation, state.rng_seed);
    record::match_record(state, &record_id, display_names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use decision_record::record::workspace_format;
    use engine::game::deck_loading::DeckEntry;
    use engine::types::format::GameFormat;
    use engine::types::game_state::PlayerDeckPool;
    use engine::types::match_config::{
        AssistMode, MatchForfeitCause, MatchForfeitResult, MatchGameResult, MatchPhase,
    };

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
