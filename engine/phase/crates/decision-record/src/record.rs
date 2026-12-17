//! The team workspace's match record, built from a finished game's state.
//! Shared by the game server's match reports and the decision logs' `end`
//! line, so a bot game's log carries the same record a server match sends.

use engine::game::deck_loading::DeckEntry;
use engine::types::format::GameFormat;
use engine::types::game_state::{GameState, PlayerDeckPool};
use engine::types::match_config::{AssistMode, MatchGameResult, MatchPhase};
use engine::types::player::PlayerId;
use serde_json::{json, Value};

/// A match's id in the workspace: the host's game id, the session generation
/// when the host reuses ids, and the match's seed.
pub fn record_id(game: &str, generation: Option<u64>, rng_seed: u64) -> String {
    match generation {
        Some(generation) => format!("{game}-{generation}-{rng_seed:x}"),
        None => format!("{game}-{rng_seed:x}"),
    }
}

/// The workspace `GameRecord` (mtg-hillengine `workspace/shared/engine.ts`)
/// for a finished two-player match, or `None` when the match is unfinished or
/// not a two-player game. `display_names` are the seats' names in seat order.
pub fn match_record(state: &GameState, record_id: &str, display_names: &[String]) -> Option<Value> {
    if state.players.len() != 2 || state.match_phase != MatchPhase::Completed {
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
        "recordId": record_id,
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
pub fn workspace_format(format: GameFormat) -> &'static str {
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
