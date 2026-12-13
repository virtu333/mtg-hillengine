//! The API the page calls, through the router and without a socket.

use antikythera_review::Store;
use antikythera_review::server::router;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::Value;
use tower::ServiceExt;

use crate::{TempDir, games, pool, touch_later};

async fn get(app: &Router, uri: &str) -> (StatusCode, String, String) {
    let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let kind = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, kind, String::from_utf8(body.to_vec()).unwrap())
}

async fn json(app: &Router, uri: &str) -> Value {
    let (status, kind, body) = get(app, uri).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    assert!(kind.starts_with("application/json"), "{uri}: {kind}");
    serde_json::from_str(&body).unwrap()
}

/// A server over a directory holding the three games.
fn served(name: &str) -> (TempDir, Router) {
    let dir = TempDir::new(name);
    for (i, rec) in games().iter().enumerate() {
        let path = dir.write(&format!("game-{i}"), rec);
        touch_later(&path, 10 * (i as u64 + 1));
    }
    let store = Store::open_in_memory(dir.path()).unwrap();
    let app = router(store, pool());
    (dir, app)
}

fn ids(list: &Value) -> Vec<&str> {
    list["games"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn the_page_is_served() {
    let (_dir, app) = served("page");
    let (status, kind, body) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(kind.starts_with("text/html"), "{kind}");
    assert!(body.contains("/api/games"));
    assert_eq!(get(&app, "/favicon.ico").await.0, StatusCode::NO_CONTENT);
    assert_eq!(get(&app, "/api/nothing").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_list_is_filtered_and_limited() {
    let (dir, app) = served("list");
    let all = json(&app, "/api/games").await;
    assert_eq!(ids(&all), ["game-2", "game-1", "game-0"]);
    assert_eq!(all["store"], dir.path().display().to_string());
    let first = &all["games"][0];
    for field in [
        "id", "deck_a", "deck_b", "agent_a", "agent_b", "source", "result", "turns", "actions",
        "seed", "imported", "tags",
    ] {
        assert!(!first[field].is_null(), "the list has no {field}");
    }
    assert_eq!(
        ids(&json(&app, "/api/games?q=mono-black").await),
        ["game-1"]
    );
    assert_eq!(ids(&json(&app, "/api/games?q=").await).len(), 3);
    assert_eq!(ids(&json(&app, "/api/games?q=zzz").await).len(), 0);
    assert_eq!(ids(&json(&app, "/api/games?limit=1").await), ["game-2"]);
    // A limit that is not a number is the default one.
    assert_eq!(ids(&json(&app, "/api/games?limit=many").await).len(), 3);
    // `%` and `_` are what the user typed, not wildcards.
    assert_eq!(ids(&json(&app, "/api/games?q=mono%25red").await).len(), 0);
}

#[tokio::test]
async fn a_game_is_its_row_and_its_record() {
    let (_dir, app) = served("game");
    let found = json(&app, "/api/games/game-0").await;
    assert_eq!(found["meta"]["id"], "game-0");
    assert_eq!(found["meta"]["deck_a"], "mono-red");
    assert_eq!(found["record"], serde_json::to_value(&games()[0]).unwrap());
    let (status, _, body) = get(&app, "/api/games/game-9").await;
    assert_eq!(
        (status, body.as_str()),
        (StatusCode::NOT_FOUND, "no such game")
    );
}

#[tokio::test]
async fn a_replay_is_served_with_both_hands() {
    let (_dir, app) = served("replay");
    let rec = &games()[0];
    let full = json(&app, "/api/games/game-0/replay").await;
    assert_eq!(full["meta"]["id"], "game-0");
    assert_eq!(full["replay"]["kind"], "game");
    let steps = full["replay"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), rec.actions.len() + 1);
    assert_eq!(steps[0]["decision"]["chosen"], rec.actions[0]);
    assert!(steps[0]["board"]["players"][0]["hand"].is_array());
    assert!(steps[0]["board"]["players"][1]["hand"].is_array());
    assert!(!full["replay"]["cards"].as_object().unwrap().is_empty());

    // The page has no seat's view to ask for; a query changes nothing.
    assert_eq!(json(&app, "/api/games/game-0/replay?redact=0").await, full);
    // The second request is the cached replay, and the same.
    assert_eq!(json(&app, "/api/games/game-0/replay").await, full);

    let (status, _, _) = get(&app, "/api/games/game-9/replay").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_record_that_does_not_replay_says_why() {
    let (dir, app) = served("broken");
    let mut rec = games()[0].clone();
    rec.actions[2] = 9999;
    dir.write("bad-action", &rec);
    let mut rec = games()[0].clone();
    rec.decks[1][0] = "No Such Card".to_string();
    dir.write("bad-card", &rec);
    std::fs::write(dir.path().join("half.json"), "{\"seed\": 3").unwrap();

    // The two that parse are listed; their replays fail with the reason.
    let list = json(&app, "/api/games").await;
    assert_eq!(ids(&list).len(), 5);
    let (status, _, body) = get(&app, "/api/games/bad-action/replay").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(body.contains("action 2 rejected"), "{body}");
    let (status, _, body) = get(&app, "/api/games/bad-card/replay").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(body.contains("not in the corpus"), "{body}");
    assert_eq!(
        get(&app, "/api/games/half/replay").await.0,
        StatusCode::NOT_FOUND
    );
    // The others are still served.
    json(&app, "/api/games/game-1/replay").await;
}

#[tokio::test]
async fn the_server_follows_the_store_while_it_runs() {
    let (dir, app) = served("live");
    assert_eq!(ids(&json(&app, "/api/games").await).len(), 3);
    let steps = |v: &Value| v["replay"]["steps"].as_array().unwrap().len();

    // A game finishes while the page is open: the replay is there without
    // the list being asked for first.
    let path = dir.write("new", &games()[1]);
    touch_later(&path, 60);
    let first = json(&app, "/api/games/new/replay").await;
    assert_eq!(steps(&first), games()[1].actions.len() + 1);
    assert_eq!(ids(&json(&app, "/api/games").await)[0], "new");

    // The file is written again: the cached replay is not served for it.
    dir.write("new", &games()[2]);
    touch_later(&path, 120);
    let second = json(&app, "/api/games/new/replay").await;
    assert_eq!(steps(&second), games()[2].actions.len() + 1);
    assert_eq!(second["meta"]["deck_a"], "mono-blue");

    // The file is removed.
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        get(&app, "/api/games/new/replay").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(ids(&json(&app, "/api/games").await).len(), 3);
}
