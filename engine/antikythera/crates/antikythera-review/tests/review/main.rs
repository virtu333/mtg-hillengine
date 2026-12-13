//! Tests of the review tool below the page: what a replay contains, what
//! redaction hides, how the store follows its directory, and the API.

mod api;
mod replay;
mod store;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use antikythera_core::card::CardPool;
use antikythera_core::engine::GameConfig;
use antikythera_core::record::GameRecord;

pub fn pool() -> Arc<CardPool> {
    static POOL: OnceLock<Arc<CardPool>> = OnceLock::new();
    POOL.get_or_init(|| Arc::new(antikythera_dsl::builtin_pool()))
        .clone()
}

/// A finished game between two built-in decks, with the labels `aky sim`
/// writes.
pub fn game(deck_a: &str, deck_b: &str, agent_a: &str, agent_b: &str, seed: u64) -> GameRecord {
    let pool = pool();
    let deck = |name| antikythera_sim::decks::by_name(&pool, name).expect("a built-in deck");
    let config = GameConfig {
        decks: vec![deck(deck_a), deck(deck_b)],
        starting_life: 20,
        seed,
        logging: false,
        ..GameConfig::default()
    };
    let mut agents: [Box<dyn antikythera_agents::Agent>; 2] = [
        antikythera_agents::by_name(agent_a, seed).expect("a built-in agent"),
        antikythera_agents::by_name(agent_b, seed + 1).expect("a built-in agent"),
    ];
    let mut rec = antikythera_sim::play(&pool, &config, &mut agents).record;
    for (k, v) in [
        ("deck_a", deck_a),
        ("deck_b", deck_b),
        ("agent_a", agent_a),
        ("agent_b", agent_b),
        ("source", "sim"),
    ] {
        rec.meta.push((k.to_string(), v.to_string()));
    }
    rec
}

/// The games most tests look at: different decks in each seat, so a card
/// name says whose it is.
pub fn games() -> &'static [GameRecord] {
    static GAMES: OnceLock<Vec<GameRecord>> = OnceLock::new();
    GAMES.get_or_init(|| {
        vec![
            game("mono-red", "mono-green", "greedy", "greedy", 3),
            game("mono-white", "mono-black", "random", "greedy", 11),
            game("mono-blue", "triggers", "greedy", "random", 29),
        ]
    })
}

/// An empty directory for one test, removed when the test passes.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> TempDir {
        let dir =
            std::env::temp_dir().join(format!("antikythera-review-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        TempDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Write a record file as another program would, without the store.
    pub fn write(&self, id: &str, rec: &GameRecord) -> PathBuf {
        let path = self.0.join(format!("{id}.json"));
        std::fs::write(&path, serde_json::to_string(rec).unwrap()).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// Move a file's modification time forward, as a later write would. The
/// index compares whole seconds, and a test writes twice within one.
pub fn touch_later(path: &Path, seconds: u64) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(seconds))
        .unwrap();
}
