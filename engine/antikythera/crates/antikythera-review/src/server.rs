//! The JSON API and the playback page, as a router a test can call
//! without a socket.

use std::collections::HashMap;
use std::sync::Arc;

use antikythera_core::card::CardPool;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Json};
use axum::routing::get;

use crate::{ReplayCache, Store};

struct App {
    store: Store,
    pool: Arc<CardPool>,
    cache: ReplayCache,
}

const INDEX_HTML: &str = include_str!("../static/index.html");

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

/// Index what has been written to the store since the last look, so games
/// played while the server runs appear in it.
fn refresh(app: &App) {
    match app.store.refresh() {
        Ok(changed) => {
            for id in changed {
                app.cache.forget(&id);
            }
        }
        Err(e) => tracing::warn!("reading the store: {e:#}"),
    }
}

async fn list(
    State(app): State<Arc<App>>,
    Query(q): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let filter = q.get("q").cloned().unwrap_or_default();
    let limit = q
        .get("limit")
        .and_then(|s| s.parse().ok())
        .unwrap_or(500usize);
    refresh(&app);
    match app.store.list(&filter, limit) {
        Ok(games) => Json(serde_json::json!({
            "games": games,
            "store": app.store.dir().display().to_string(),
        }))
        .into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn game(State(app): State<Arc<App>>, Path(id): Path<String>) -> impl IntoResponse {
    refresh(&app);
    match app.store.get(&id) {
        Ok(Some((meta, rec))) => {
            Json(serde_json::json!({ "meta": meta, "record": rec })).into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, "no such game").into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn replay(State(app): State<Arc<App>>, Path(id): Path<String>) -> impl IntoResponse {
    refresh(&app);
    let (meta, rec) = match app.store.get(&id) {
        Ok(Some(found)) => found,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such game").into_response(),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    };
    let pool = app.pool.clone();
    let built = tokio::task::spawn_blocking(move || {
        app.cache.get_or_build(&id, || crate::replay(&pool, &rec))
    })
    .await;
    match built {
        Ok(Ok(replay)) => {
            Json(serde_json::json!({ "meta": meta, "replay": *replay })).into_response()
        }
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// The playback page and the API over `store`, replaying against `pool`.
pub fn router(store: Store, pool: Arc<CardPool>) -> Router {
    let app = Arc::new(App {
        store,
        pool,
        cache: ReplayCache::default(),
    });
    Router::new()
        .route("/", get(index))
        .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }))
        .route("/api/games", get(list))
        .route("/api/games/{id}", get(game))
        .route("/api/games/{id}/replay", get(replay))
        .with_state(app)
}
