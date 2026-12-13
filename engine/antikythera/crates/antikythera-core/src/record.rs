//! Game records: a game is fully determined by its configuration, decks,
//! seed, and action history (design §4.8).

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::card::CardPool;
use crate::decision::ChoiceId;
use crate::engine::{Engine, EngineError, GameConfig};
use crate::ids::PlayerId;
use crate::state::GameResult;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameRecord {
    pub engine_version: String,
    pub seed: u64,
    pub starting_life: i32,
    /// Decks as card names, one list per player.
    pub decks: Vec<Vec<String>>,
    pub actions: Vec<ChoiceId>,
    pub result: Option<GameResult>,
    pub turns: u32,
    /// Free-form labels: agent names, tags.
    #[serde(default)]
    pub meta: Vec<(String, String)>,
    /// What a model said and spent at each decision it made (the
    /// benchmark harness, design §9.5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<DecisionNote>,
    /// Who played first, when it was chosen rather than flipped
    /// (`GameConfig::starting_player`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_player: Option<PlayerId>,
    /// Cards outside the game, by name, one list per player.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sideboards: Vec<Vec<String>>,
    /// Hash of the card definitions the game was played with (for the
    /// built-in pool, `antikythera_dsl::card_db_hash`). A replay against
    /// another card database may go a different way. Set by the caller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_db: Option<String>,
    /// State digests (`digest::state_digest`) at some action indices, for
    /// finding where a replay diverges. Set by the caller.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkpoints: Vec<Checkpoint>,
}

/// The state digest after the first `actions` actions of a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub actions: u32,
    pub turn: u32,
    /// Hex, so JSON readers without 64-bit integers keep it whole.
    #[serde(with = "hex_u64")]
    pub digest: u64,
}

impl Checkpoint {
    pub fn of(engine: &Engine) -> Checkpoint {
        Checkpoint {
            actions: u32::try_from(engine.history().len()).unwrap_or(u32::MAX),
            turn: engine.state().turn_number,
            digest: crate::digest::state_digest(engine.state()),
        }
    }
}

mod hex_u64 {
    use serde::{Deserialize, Deserializer, Serializer};

    #[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{v:016x}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let s = String::deserialize(d)?;
        u64::from_str_radix(&s, 16).map_err(serde::de::Error::custom)
    }
}

/// One model decision, kept with the record.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct DecisionNote {
    /// Index into `actions`.
    pub action: usize,
    pub player: u8,
    /// The model's reasoning text, as it replied.
    pub reasoning: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub latency_ms: u64,
    /// Replies that named no legal option before this one was accepted.
    pub invalid: u32,
    /// No legal reply came; the fallback agent chose.
    pub fallback: bool,
}

impl GameRecord {
    pub fn from_engine(engine: &Engine, pool: &CardPool, config: &GameConfig) -> GameRecord {
        GameRecord {
            engine_version: crate::ENGINE_VERSION.to_string(),
            seed: config.seed,
            starting_life: config.starting_life,
            decks: config
                .decks
                .iter()
                .map(|d| d.iter().map(|r| pool.get(*r).name.clone()).collect())
                .collect(),
            actions: engine.history().to_vec(),
            result: engine.state().result,
            turns: engine.state().turn_number,
            meta: Vec::new(),
            notes: Vec::new(),
            starting_player: config.starting_player,
            sideboards: config
                .sideboards
                .iter()
                .map(|d| d.iter().map(|r| pool.get(*r).name.clone()).collect())
                .collect(),
            card_db: None,
            checkpoints: Vec::new(),
        }
    }

    pub fn config(&self, pool: &CardPool, logging: bool) -> Option<GameConfig> {
        let decks = self
            .decks
            .iter()
            .map(|d| d.iter().map(|n| pool.lookup(n)).collect::<Option<Vec<_>>>())
            .collect::<Option<Vec<_>>>()?;
        let sideboards = self
            .sideboards
            .iter()
            .map(|d| d.iter().map(|n| pool.lookup(n)).collect::<Option<Vec<_>>>())
            .collect::<Option<Vec<_>>>()?;
        Some(GameConfig {
            starting_player: self.starting_player,
            sideboards,
            decks,
            starting_life: self.starting_life,
            seed: self.seed,
            logging,
        })
    }

    /// Re-simulate the record. Returns the engine positioned after the last
    /// recorded action.
    pub fn replay(&self, pool: Arc<CardPool>, logging: bool) -> Result<Engine, ReplayError> {
        let config = self
            .config(&pool, logging)
            .ok_or(ReplayError::UnknownCard)?;
        let mut engine = Engine::new(pool, &config);
        for (i, a) in self.actions.iter().enumerate() {
            engine
                .step(*a)
                .map_err(|e| ReplayError::Engine { at: i, source: e })?;
        }
        Ok(engine)
    }

    /// Re-simulate the record and compare its checkpoints. Returns the
    /// first checkpoint whose digest differs, with the digest the replay
    /// found, or `None` when all match.
    pub fn verify(&self, pool: Arc<CardPool>) -> Result<Option<(Checkpoint, u64)>, ReplayError> {
        let config = self.config(&pool, false).ok_or(ReplayError::UnknownCard)?;
        let mut engine = Engine::new(pool, &config);
        let mut next = self.checkpoints.iter().peekable();
        let check = |engine: &Engine, cp: &Checkpoint| {
            let d = crate::digest::state_digest(engine.state());
            (d != cp.digest).then_some((*cp, d))
        };
        for (i, a) in self.actions.iter().enumerate() {
            while let Some(cp) = next.next_if(|c| c.actions as usize == i) {
                if let Some(bad) = check(&engine, cp) {
                    return Ok(Some(bad));
                }
            }
            engine
                .step(*a)
                .map_err(|e| ReplayError::Engine { at: i, source: e })?;
        }
        for cp in next {
            if let Some(bad) = check(&engine, cp) {
                return Ok(Some(bad));
            }
        }
        Ok(None)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReplayError {
    #[error("record names a card that is not in the pool")]
    UnknownCard,
    #[error("action {at} rejected: {source}")]
    Engine { at: usize, source: EngineError },
}
