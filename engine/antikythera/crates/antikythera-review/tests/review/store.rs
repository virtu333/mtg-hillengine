//! The store and its index, and the replay cache.

use std::cell::Cell;

use antikythera_review::{ReplayCache, Store, replay};

use crate::{TempDir, games, pool, touch_later};

#[test]
fn the_index_has_what_the_list_shows() {
    let dir = TempDir::new("index");
    let store = Store::open(dir.path()).unwrap();
    let rec = &games()[0];
    let meta = store.add("g1", rec).unwrap();
    assert_eq!(meta.id, "g1");
    assert_eq!(
        (meta.deck_a.as_str(), meta.deck_b.as_str()),
        ("mono-red", "mono-green")
    );
    assert_eq!(
        (meta.agent_a.as_str(), meta.agent_b.as_str()),
        ("greedy", "greedy")
    );
    assert_eq!(meta.source, "sim");
    assert_eq!(meta.turns, rec.turns);
    assert_eq!(meta.actions, rec.actions.len());
    assert_eq!(meta.seed, rec.seed);
    assert!(meta.result == "P1" || meta.result == "P2" || meta.result == "draw");
    assert!(meta.imported > 0);
    let (found, again) = store.get("g1").unwrap().unwrap();
    assert_eq!(found.path, meta.path);
    assert_eq!(
        serde_json::to_value(&again).unwrap(),
        serde_json::to_value(rec).unwrap()
    );
    assert!(store.get("g2").unwrap().is_none());
}

#[test]
fn an_unfinished_game_and_an_mcp_game_are_labelled() {
    let dir = TempDir::new("labels");
    let store = Store::open(dir.path()).unwrap();
    let mut rec = games()[0].clone();
    rec.result = None;
    rec.meta = vec![
        ("source".to_string(), "mcp".to_string()),
        ("seat".to_string(), "1".to_string()),
        ("opponent".to_string(), "greedy".to_string()),
    ];
    let meta = store.add("mcp-1", &rec).unwrap();
    assert_eq!(meta.result, "unfinished");
    assert_eq!(
        (meta.agent_a.as_str(), meta.agent_b.as_str()),
        ("greedy", "mcp client")
    );
    rec.meta[1].1 = "0".to_string();
    let meta = store.add("mcp-2", &rec).unwrap();
    assert_eq!(
        (meta.agent_a.as_str(), meta.agent_b.as_str()),
        ("mcp client", "greedy")
    );
}

#[test]
fn the_filter_matches_any_column_and_the_limit_holds() {
    let dir = TempDir::new("filter");
    let store = Store::open(dir.path()).unwrap();
    for (i, rec) in games().iter().enumerate() {
        let path = dir.write(&format!("game-{i}"), rec);
        touch_later(&path, 10 * (i as u64 + 1));
    }
    assert_eq!(store.import(dir.path()).unwrap(), 3);
    let ids = |filter: &str, limit| -> Vec<String> {
        let found = store.list(filter, limit).unwrap();
        found.into_iter().map(|m| m.id).collect()
    };
    // Newest first.
    assert_eq!(ids("", 10), ["game-2", "game-1", "game-0"]);
    assert_eq!(ids("", 2), ["game-2", "game-1"]);
    assert_eq!(ids("mono-black", 10), ["game-1"]);
    assert_eq!(ids("random", 10), ["game-2", "game-1"]);
    assert_eq!(ids("game-0", 10), ["game-0"]);
    assert_eq!(ids("sim", 10).len(), 3);
    assert_eq!(ids("no such thing", 10).len(), 0);
}

#[test]
fn refresh_follows_the_directory() {
    let dir = TempDir::new("refresh");
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.refresh().unwrap().len(), 0);

    // A game recorded while the server runs.
    let path = dir.write("g1", &games()[0]);
    assert_eq!(store.refresh().unwrap(), ["g1"]);
    assert!(store.refresh().unwrap().is_empty(), "nothing changed");

    // The same game written again, longer.
    dir.write("g1", &games()[1]);
    touch_later(&path, 5);
    assert_eq!(store.refresh().unwrap(), ["g1"]);
    let (meta, _) = store.get("g1").unwrap().unwrap();
    assert_eq!(meta.deck_a, "mono-white");
    assert_eq!(meta.actions, games()[1].actions.len());

    // A file that is gone.
    std::fs::remove_file(&path).unwrap();
    assert_eq!(store.refresh().unwrap(), ["g1"]);
    assert!(store.list("", 10).unwrap().is_empty());
    assert!(store.get("g1").unwrap().is_none());
}

#[test]
fn files_that_are_not_records_are_passed_over() {
    let dir = TempDir::new("junk");
    std::fs::write(dir.path().join("half.json"), "{\"seed\": 3, \"dec").unwrap();
    std::fs::write(dir.path().join("other.json"), "[1, 2, 3]").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "not a record").unwrap();
    dir.write("g1", &games()[0]);
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.import(dir.path()).unwrap(), 1);
    assert_eq!(store.refresh().unwrap(), Vec::<String>::new());
    assert_eq!(store.list("", 10).unwrap().len(), 1);
    assert!(store.get("half").unwrap().is_none());
}

#[test]
fn an_index_in_memory_leaves_the_directory_alone() {
    let dir = TempDir::new("memory");
    dir.write("g1", &games()[0]);
    let before = std::fs::read_dir(dir.path()).unwrap().count();
    let store = Store::open_in_memory(dir.path()).unwrap();
    assert_eq!(store.import(dir.path()).unwrap(), 1);
    assert_eq!(store.refresh().unwrap(), Vec::<String>::new());
    assert!(store.get("g1").unwrap().is_some());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), before);
    assert!(!dir.path().join("index.sqlite").exists());

    // The index on disk outlives the store that wrote it.
    let on_disk = Store::open(dir.path()).unwrap();
    on_disk.import(dir.path()).unwrap();
    drop(on_disk);
    assert!(dir.path().join("index.sqlite").exists());
    assert_eq!(
        Store::open(dir.path()).unwrap().list("", 10).unwrap().len(),
        1
    );
}

#[test]
fn the_cache_builds_a_replay_once() {
    let cache = ReplayCache::default();
    let count = Cell::new(0);
    let build = || {
        count.set(count.get() + 1);
        replay(&pool(), &games()[0])
    };
    let a = cache.get_or_build("g1", build).unwrap();
    let b = cache.get_or_build("g1", build).unwrap();
    assert_eq!(count.get(), 1);
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    // Another game is another entry.
    cache.get_or_build("g2", build).unwrap();
    assert_eq!(count.get(), 2);
    // Forgetting a game forgets that one.
    cache.forget("g1");
    cache.get_or_build("g2", build).unwrap();
    assert_eq!(count.get(), 2);
    cache.get_or_build("g1", build).unwrap();
    assert_eq!(count.get(), 3);
    // A build that fails is not kept.
    let failed = cache.get_or_build("g3", || anyhow::bail!("no"));
    assert!(failed.is_err());
    cache.get_or_build("g3", build).unwrap();
    assert_eq!(count.get(), 4);
}
