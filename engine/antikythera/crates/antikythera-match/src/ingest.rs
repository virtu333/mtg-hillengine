//! A match record as the team workspace's `POST /api/ingest/match` body
//! (`workspace/shared/engine.ts`, `GameRecord`).
//!
//! The workspace keeps one deck per seat, the registered 75; games after
//! sideboarding are told apart by game number, as the workspace's
//! "game 1 vs post-board" split expects. A game that ended without a
//! winner (a draw, or the decision limit) is sent with `winner: null`.
//! An aborted match is sent with `complete: false`, so it never counts.

use serde_json::{Value, json};

use crate::{GameEnd, MatchEnd, MatchRecord};

/// Engine name the workspace records.
pub const ENGINE_NAME: &str = "antikythera";

fn deck(info: &crate::DeckInfo) -> Value {
    let list = |l: &[(String, u32)]| -> Vec<Value> {
        l.iter()
            .map(|(name, qty)| json!({ "name": name, "qty": qty }))
            .collect()
    };
    json!({ "main": list(&info.main), "side": list(&info.sideboard) })
}

fn short(h: &str) -> &str {
    h.get(..12).unwrap_or(h)
}

/// The record id: everything that decides the match (seed, decks,
/// pilots, match length, a fixed game-1 seat), hashed, so the same match sent
/// twice updates one workspace match and a different run never
/// overwrites it.
pub fn record_id(m: &MatchRecord) -> String {
    use sha2::{Digest, Sha256};
    let key = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{:?}",
        m.seed,
        m.decks[0].hash,
        m.decks[1].hash,
        m.pilots[0],
        m.pilots[1],
        m.best_of,
        m.max_games,
        m.game1_on_play
    );
    format!("aky-{}", &hex::encode(Sha256::digest(key.as_bytes()))[..24])
}

/// The ingest body. `players` are the names the workspace shows for each
/// seat (for simulations, a pilot label such as "sim:greedy"). `format` is
/// the workspace's format key ("standard", "modern", ...): the workspace
/// files the match under it, and would take a body without one as Standard.
pub fn to_workspace(
    m: &MatchRecord,
    players: [&str; 2],
    format: &str,
    session_id: Option<&str>,
) -> Value {
    let games: Vec<Value> = m
        .games
        .iter()
        .map(|g| {
            let reason = match &g.end {
                GameEnd::Win { .. } => "win",
                GameEnd::Draw => "draw",
                GameEnd::DecisionLimit => "decision-limit",
                GameEnd::Panic { .. } => "engine-panic",
                GameEnd::SeatError { .. } => "seat-error",
            };
            json!({
                "number": g.number,
                "onPlay": g.on_play,
                "winner": g.end.winner(),
                "turns": g.turns,
                "seed": g.seed.to_string(),
                "endReason": reason,
            })
        })
        .collect();
    let mut body = json!({
        "engine": {
            "name": ENGINE_NAME,
            "version": format!("{}+cards.{}", m.engine_version, short(&m.card_db)),
        },
        "recordId": record_id(m),
        "format": format,
        "seats": [
            { "player": players[0], "deck": deck(&m.decks[0]) },
            { "player": players[1], "deck": deck(&m.decks[1]) },
        ],
        "games": games,
        "complete": !m.games.is_empty() && !matches!(m.end, MatchEnd::Aborted { .. }),
    });
    if let Some(s) = session_id {
        body["sessionId"] = json!(s);
    }
    body
}
