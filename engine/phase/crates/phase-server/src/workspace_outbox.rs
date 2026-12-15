//! Durable delivery of finished matches and decision logs to the team
//! workspace (mtg-hillengine `workspace/`).
//!
//! Every payload is written to the outbox before anything is sent, and stays
//! there until the workspace takes it. One background task sends what is
//! waiting: when something is added, at startup, and on a timer, backing off
//! while the workspace is unreachable. So a workspace redeploy, an outage of
//! any length, or a restart of this server never loses a match.
//!
//! - Matches: `match-{recordId}.json` holds the `POST /api/ingest/match` body.
//! - Decision logs: `decisions-{recordId}.json` names the closed log. The log
//!   itself stays in `PHASE_DECISIONS_DIR`; it is gzipped (atomically) just
//!   before it is sent, then posted to `POST /api/ingest/decisions`.
//!
//! The outbox is `PHASE_OUTBOX_DIR`, else `{PHASE_DECISIONS_DIR}/outbox` (on
//! Railway that is the /data volume). With neither set it lives in memory:
//! it still rides out a workspace outage, but not a restart of this server.
//!
//! The workspace dedupes by `recordId`, so sending something twice is
//! harmless. A payload the workspace rejects as malformed (400, 413, 422) is
//! moved to `{outbox}/refused/` and logged; any other failure is retried.
//! A payload that fails on its own (a 500 for that record) is retried later
//! without holding up the ones behind it; when the workspace can't be reached
//! at all, sending stops until the next try.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{json, Value};
use server_core::decision_log::safe_name;
use tokio::sync::Notify;
use tracing::{info, warn};

const URL_ENV: &str = "PHASE_WORKSPACE_URL";
const TOKEN_ENV: &str = "PHASE_WORKSPACE_TOKEN";
const OUTBOX_ENV: &str = "PHASE_OUTBOX_DIR";
const DECISIONS_ENV: &str = "PHASE_DECISIONS_DIR";

const MATCH: &str = "match-";
const DECISIONS: &str = "decisions-";
/// How often a drained outbox looks again (a safety net; adding wakes it).
const IDLE: Duration = Duration::from_secs(60);
/// Retry delays while the workspace is unreachable: 5 s doubling to 5 min.
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_MAX: Duration = Duration::from_secs(300);

static OUTBOX: OnceLock<Option<Arc<Outbox>>> = OnceLock::new();

/// The outbox, started on first use when `PHASE_WORKSPACE_URL` is set. Call
/// first from inside the runtime, at startup.
pub fn get() -> Option<Arc<Outbox>> {
    OUTBOX.get_or_init(start_from_env).clone()
}

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn start_from_env() -> Option<Arc<Outbox>> {
    let base = env(URL_ENV)?.trim_end_matches('/').to_string();
    // A secret: read from the environment only, never a CLI flag.
    let token = env(TOKEN_ENV);
    let decisions_dir = env(DECISIONS_ENV).map(PathBuf::from);
    let dir = env(OUTBOX_ENV)
        .map(PathBuf::from)
        .or_else(|| decisions_dir.as_ref().map(|d| d.join("outbox")));
    let outbox = Arc::new(Outbox::new(base, token, dir, decisions_dir));
    match &outbox.dir {
        Some(dir) => info!(outbox = %dir.display(), "workspace outbox on disk"),
        None => warn!(
            "workspace outbox in memory: unsent matches are lost if this server restarts \
             (set {OUTBOX_ENV} or {DECISIONS_ENV})"
        ),
    }
    outbox.recover();
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            warn!(%error, "workspace outbox: could not build HTTP client; nothing will be sent");
            return Some(outbox);
        }
    };
    tokio::spawn(Arc::clone(&outbox).run(client));
    Some(outbox)
}

/// What became of one payload.
#[derive(Debug, PartialEq)]
enum Sent {
    /// The workspace has it.
    Done,
    /// The workspace rejected it as malformed; set aside.
    Refused,
    /// Nothing left to send (the decision log is gone).
    Gone,
    /// The workspace can't take anything now (unreachable, starting, wrong
    /// token, route missing): stop and try again later.
    Unreachable,
    /// The workspace was reached but this payload failed (or could not be
    /// prepared): try it again later, after the rest.
    Failed,
}

/// Payloads failing one after another mean the workspace itself is in
/// trouble, not one payload: stop and back off.
const FAILED_IN_A_ROW: usize = 3;

pub struct Outbox {
    base: String,
    token: Option<String>,
    dir: Option<PathBuf>,
    decisions_dir: Option<PathBuf>,
    memory: Mutex<BTreeMap<String, Vec<u8>>>,
    /// Payloads that failed on their own, with the order they last failed in.
    /// Each try sends the others first, then these oldest failure first, so a
    /// few that keep failing can't hold up the rest or each other.
    failed: Mutex<Failures>,
    wake: Notify,
}

#[derive(Default)]
struct Failures {
    next: u64,
    last: HashMap<String, u64>,
}

impl Outbox {
    fn new(
        base: String,
        token: Option<String>,
        dir: Option<PathBuf>,
        decisions_dir: Option<PathBuf>,
    ) -> Self {
        let dir = dir.filter(|d| match std::fs::create_dir_all(d) {
            Ok(()) => true,
            Err(error) => {
                warn!(dir = %d.display(), %error, "workspace outbox: could not create the directory");
                false
            }
        });
        Self {
            base,
            token,
            dir,
            decisions_dir,
            memory: Mutex::default(),
            failed: Mutex::default(),
            wake: Notify::new(),
        }
    }

    /// Queue a finished match's workspace record.
    pub fn add_match(&self, record: &Value) {
        let Some(id) = record["recordId"].as_str() else {
            warn!("workspace outbox: match record without a recordId, not queued");
            return;
        };
        self.put(
            &format!("{MATCH}{}.json", safe_name(id)),
            record.to_string().as_bytes(),
        );
    }

    /// Queue a closed decision log. `log` is the closed `{recordId}.jsonl`;
    /// it is gzipped to `{log}.gz` when it is sent.
    pub fn add_decisions(&self, record_id: &str, log: &Path) {
        let entry = json!({ "recordId": record_id, "log": log.display().to_string() });
        self.put(
            &format!("{DECISIONS}{}.json", safe_name(record_id)),
            entry.to_string().as_bytes(),
        );
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        match &self.dir {
            Some(dir) => {
                if let Err(error) = write_atomic(&dir.join(name), bytes) {
                    // Keep it in memory rather than drop it.
                    warn!(%name, %error, "workspace outbox: could not save to disk; holding it in memory");
                    self.lock_memory().insert(name.to_string(), bytes.to_vec());
                }
            }
            None => {
                self.lock_memory().insert(name.to_string(), bytes.to_vec());
            }
        }
        self.wake.notify_one();
    }

    fn lock_memory(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Vec<u8>>> {
        self.memory.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_failed(&self) -> std::sync::MutexGuard<'_, Failures> {
        self.failed.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waiting payloads, matches first, each kind in name order.
    fn pending(&self) -> Vec<String> {
        let mut names: Vec<String> = self.lock_memory().keys().cloned().collect();
        if let Some(dir) = &self.dir {
            if let Ok(entries) = std::fs::read_dir(dir) {
                names.extend(entries.flatten().filter_map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    let ours = (name.starts_with(MATCH) || name.starts_with(DECISIONS))
                        && name.ends_with(".json");
                    ours.then_some(name)
                }));
            }
        }
        names.sort_by_key(|n| (!n.starts_with(MATCH), n.clone()));
        names.dedup();
        names
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        if let Some(bytes) = self.lock_memory().get(name) {
            return Some(bytes.clone());
        }
        std::fs::read(self.dir.as_ref()?.join(name)).ok()
    }

    fn remove(&self, name: &str) {
        self.lock_memory().remove(name);
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }

    fn set_aside(&self, name: &str) {
        let bytes = self.lock_memory().remove(name);
        let Some(dir) = &self.dir else { return };
        let refused = dir.join("refused");
        let _ = std::fs::create_dir_all(&refused);
        match bytes {
            Some(bytes) => {
                let _ = write_atomic(&refused.join(name), &bytes);
            }
            None => {
                let _ = std::fs::rename(dir.join(name), refused.join(name));
            }
        }
    }

    /// At startup: clear temp files a crash left behind, queue closed logs
    /// that never made it into the outbox, and, the first time this server
    /// runs with an outbox on disk, every log already gzipped (servers before
    /// the outbox lost them when the workspace was down; resending is
    /// harmless).
    fn recover(&self) {
        let Some(dir) = &self.dir else { return };
        let first_run = !dir.join(".started").exists();
        remove_temp_files(dir);
        let Some(decisions) = &self.decisions_dir else {
            let _ = std::fs::write(dir.join(".started"), b"");
            return;
        };
        remove_temp_files(decisions);
        let queued = self.pending();
        let mut added = 0usize;
        for entry in std::fs::read_dir(decisions).into_iter().flatten().flatten() {
            let path = entry.path();
            let Some(name) = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string)
            else {
                continue;
            };
            let record_id = if let Some(stem) = name.strip_suffix(".jsonl.gz") {
                if !first_run {
                    continue;
                }
                Some(stem.to_string())
            } else if name.ends_with(".jsonl") && !name.ends_with(".unfinished.jsonl") {
                // A closed log: its last line is the `end` line. A live
                // game's log (restored sessions keep writing) has none.
                closed_record_id(&path)
            } else {
                None
            };
            let Some(record_id) = record_id else { continue };
            let entry_name = format!("{DECISIONS}{}.json", safe_name(&record_id));
            if queued.contains(&entry_name) {
                continue;
            }
            let log = match name.strip_suffix(".gz") {
                Some(raw) => decisions.join(raw),
                None => path.clone(),
            };
            self.add_decisions(&record_id, &log);
            added += 1;
        }
        if added > 0 {
            info!(
                logs = added,
                "workspace outbox: queued decision logs found on disk"
            );
        }
        let _ = std::fs::write(dir.join(".started"), b"");
    }

    async fn run(self: Arc<Self>, client: reqwest::Client) {
        let mut delay = RETRY_FIRST;
        loop {
            let wait = if self.drain(&client).await {
                delay = RETRY_FIRST;
                IDLE
            } else {
                let wait = delay;
                delay = (delay * 2).min(RETRY_MAX);
                wait
            };
            tokio::select! {
                () = self.wake.notified() => {}
                () = tokio::time::sleep(wait) => {}
            }
        }
    }

    /// Send what is waiting, in order; true when nothing is left. A payload
    /// that fails on its own stays for the next try and the rest still go.
    /// Sending stops (false) when the workspace can't be reached, or after
    /// several payloads fail in a row.
    async fn drain(&self, client: &reqwest::Client) -> bool {
        let mut delivered_all = true;
        let mut failed_in_a_row = 0;
        let mut names = self.pending();
        {
            let mut failed = self.lock_failed();
            failed.last.retain(|name, _| names.contains(name));
            // Stable: matches first and name order hold within each group.
            names.sort_by_key(|name| failed.last.get(name).copied().unwrap_or(0));
        }
        for name in names {
            let Some(bytes) = self.read(&name) else {
                continue;
            };
            let sent = if name.starts_with(MATCH) {
                self.send_match(client, &name, bytes).await
            } else {
                self.send_decisions(client, &name, &bytes).await
            };
            match sent {
                Sent::Done | Sent::Gone => {
                    self.remove(&name);
                    self.lock_failed().last.remove(&name);
                    failed_in_a_row = 0;
                }
                Sent::Refused => {
                    self.set_aside(&name);
                    self.lock_failed().last.remove(&name);
                    failed_in_a_row = 0;
                }
                Sent::Failed => {
                    delivered_all = false;
                    {
                        let mut failed = self.lock_failed();
                        failed.next += 1;
                        let at = failed.next;
                        failed.last.insert(name.clone(), at);
                    }
                    failed_in_a_row += 1;
                    if failed_in_a_row >= FAILED_IN_A_ROW {
                        let waiting = self.pending().len();
                        warn!(waiting, "workspace failing every payload; will retry");
                        return false;
                    }
                }
                Sent::Unreachable => {
                    let waiting = self.pending().len();
                    warn!(%name, waiting, "workspace unreachable; will retry");
                    return false;
                }
            }
        }
        delivered_all
    }

    async fn send_match(&self, client: &reqwest::Client, name: &str, body: Vec<u8>) -> Sent {
        let request = client
            .post(format!("{}/api/ingest/match", self.base))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body);
        let sent = self.send(request, name).await;
        if sent == Sent::Done {
            info!(%name, "match reported to workspace");
        }
        sent
    }

    async fn send_decisions(&self, client: &reqwest::Client, name: &str, entry: &[u8]) -> Sent {
        let Ok(entry) = serde_json::from_slice::<Value>(entry) else {
            warn!(%name, "workspace outbox: unreadable decision-log entry");
            return Sent::Refused;
        };
        let (Some(record_id), Some(log)) = (entry["recordId"].as_str(), entry["log"].as_str())
        else {
            warn!(%name, "workspace outbox: decision-log entry without recordId or log");
            return Sent::Refused;
        };
        let log = PathBuf::from(log);
        let gz = match tokio::task::spawn_blocking(move || gzip_in_place(&log)).await {
            Ok(Ok(gz)) => gz,
            Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                warn!(record = %record_id, "decision log is gone from disk; nothing to send");
                return Sent::Gone;
            }
            Ok(Err(error)) => {
                warn!(record = %record_id, %error, "could not compress decision log");
                return Sent::Failed;
            }
            Err(error) => {
                warn!(record = %record_id, %error, "could not compress decision log");
                return Sent::Failed;
            }
        };
        let body = match tokio::fs::read(&gz).await {
            Ok(body) => body,
            Err(error) => {
                warn!(record = %record_id, %error, "decision upload: could not read log");
                return Sent::Failed;
            }
        };
        let request = client
            .post(format!("{}/api/ingest/decisions", self.base))
            .query(&[("recordId", record_id)])
            .header(reqwest::header::CONTENT_TYPE, "application/gzip")
            .body(body);
        let sent = self.send(request, name).await;
        if sent == Sent::Done {
            info!(record = %record_id, "decision log sent to workspace");
        }
        sent
    }

    async fn send(&self, mut request: reqwest::RequestBuilder, name: &str) -> Sent {
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        match request.send().await {
            Ok(response) if response.status().is_success() => Sent::Done,
            Ok(response) => {
                let status = response.status();
                let body = response.text().await.unwrap_or_default();
                // Malformed: sending it again gets the same answer. A wrong
                // token, a missing route or a workspace still starting holds
                // for every payload, so stop. Anything else (a 500 on this
                // record, cards not loaded yet) can change, so keep it and
                // go on with the rest.
                match status.as_u16() {
                    400 | 413 | 422 => {
                        warn!(%name, %status, %body, "workspace refused the payload; set aside in refused/");
                        Sent::Refused
                    }
                    401 | 403 | 404 | 502 | 503 | 504 => {
                        warn!(%name, %status, %body, "workspace not taking payloads");
                        Sent::Unreachable
                    }
                    _ => {
                        warn!(%name, %status, %body, "workspace did not take the payload");
                        Sent::Failed
                    }
                }
            }
            Err(error) => {
                warn!(%name, %error, "could not reach the workspace");
                Sent::Unreachable
            }
        }
    }
}

/// The record id of a closed decision log (one whose last line is `end`).
fn closed_record_id(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let last = std::io::BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .filter(|l| !l.trim().is_empty())
        .last()?;
    let line: Value = serde_json::from_str(&last).ok()?;
    (line["t"] == "end")
        .then(|| line["recordId"].as_str().map(str::to_string))
        .flatten()
}

fn remove_temp_files(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().ends_with(".tmp") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Write `bytes` to a temp file next to `path`, flush it to disk, and rename
/// it over `path`, so `path` is always either absent or complete.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    let result = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

static GZIP: Mutex<()> = Mutex::new(());

/// Compress `path` to `path.gz` and remove the original. Atomic: `path.gz` is
/// written in full under a temp name and renamed, and only then is `path`
/// removed. Safe to call again: when `path.gz` already exists it is kept.
pub(crate) fn gzip_in_place(path: &Path) -> std::io::Result<PathBuf> {
    let _one_at_a_time = GZIP.lock().unwrap_or_else(|e| e.into_inner());
    let gz_path = PathBuf::from(format!("{}.gz", path.display()));
    if gz_path.exists() {
        // Compressed before; a crash may have left the original too.
        let _ = std::fs::remove_file(path);
        return Ok(gz_path);
    }
    let raw = std::fs::read(path)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw)?;
    write_atomic(&gz_path, &encoder.finish()?)?;
    std::fs::remove_file(path)?;
    Ok(gz_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::{Query, State};
    use axum::http::StatusCode;
    use axum::routing::post;
    use axum::Router;
    use std::collections::HashMap;
    use std::io::Read;

    /// One request the stand-in workspace took: path, recordId query, body.
    type Received = (String, Option<String>, Vec<u8>);

    #[derive(Clone, Default)]
    struct Workspace {
        got: Arc<Mutex<Vec<Received>>>,
        status: Arc<Mutex<u16>>,
        /// Record ids whose payloads get a 500 whatever `status` says.
        broken: Arc<Mutex<Vec<String>>>,
    }

    async fn ingest(
        State(ws): State<Workspace>,
        uri: axum::http::Uri,
        Query(q): Query<HashMap<String, String>>,
        body: axum::body::Bytes,
    ) -> StatusCode {
        let broken = ws.broken.lock().unwrap().clone();
        let record = q.get("recordId").cloned().or_else(|| {
            serde_json::from_slice::<Value>(&body).ok()?["recordId"]
                .as_str()
                .map(str::to_string)
        });
        if record.is_some_and(|r| broken.contains(&r)) {
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
        let status = *ws.status.lock().unwrap();
        if status < 300 {
            ws.got.lock().unwrap().push((
                uri.path().to_string(),
                q.get("recordId").cloned(),
                body.to_vec(),
            ));
        }
        StatusCode::from_u16(status).unwrap()
    }

    /// A stand-in workspace on a free port.
    async fn workspace(status: u16) -> (String, Workspace) {
        let ws = Workspace::default();
        *ws.status.lock().unwrap() = status;
        let app = Router::new()
            .route("/api/ingest/match", post(ingest))
            .route("/api/ingest/decisions", post(ingest))
            .with_state(ws.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), ws)
    }

    /// An address nothing listens on: the workspace is down.
    async fn down() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        format!("http://{addr}")
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap()
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with('.'))
            .collect();
        out.sort();
        out
    }

    fn record(id: &str) -> Value {
        json!({ "recordId": id, "engine": { "name": "phase-rs" }, "games": [] })
    }

    #[tokio::test]
    async fn a_match_waits_on_disk_through_an_outage_and_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("outbox");
        let outbox = Outbox::new(down().await, None, Some(dir.clone()), None);
        outbox.add_match(&record("ABCD-1-ff"));
        assert!(!outbox.drain(&client()).await);
        assert_eq!(files(&dir), ["match-ABCD-1-ff.json"]);
        drop(outbox);

        // The server restarts; the workspace is back.
        let (url, ws) = workspace(201).await;
        let outbox = Outbox::new(url, Some("tok".into()), Some(dir.clone()), None);
        outbox.recover();
        assert!(outbox.drain(&client()).await);
        let got = ws.got.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "/api/ingest/match");
        let body: Value = serde_json::from_slice(&got[0].2).unwrap();
        assert_eq!(body["recordId"], "ABCD-1-ff");
        assert_eq!(files(&dir), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_workspace_still_starting_is_retried_and_a_malformed_record_set_aside() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let (url, ws) = workspace(503).await;
        let outbox = Outbox::new(url, None, Some(dir.clone()), None);
        outbox.add_match(&record("A-1"));
        assert!(!outbox.drain(&client()).await);
        assert_eq!(files(&dir), ["match-A-1.json"]);

        *ws.status.lock().unwrap() = 400;
        assert!(outbox.drain(&client()).await);
        assert_eq!(files(&dir), ["refused"]);
        assert_eq!(files(&dir.join("refused")), ["match-A-1.json"]);
    }

    #[tokio::test]
    async fn a_payload_that_fails_on_its_own_does_not_hold_up_the_rest() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let (url, ws) = workspace(201).await;
        *ws.broken.lock().unwrap() = vec!["A-1".into()];
        let outbox = Outbox::new(url, None, Some(dir.clone()), None);
        outbox.add_match(&record("A-1"));
        outbox.add_match(&record("B-1"));
        assert!(!outbox.drain(&client()).await, "A-1 is still waiting");
        assert_eq!(files(&dir), ["match-A-1.json"]);
        let got = ws.got.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        let body: Value = serde_json::from_slice(&got[0].2).unwrap();
        assert_eq!(body["recordId"], "B-1");

        // The workspace is fixed: the held match goes on the next try.
        *ws.broken.lock().unwrap() = Vec::new();
        assert!(outbox.drain(&client()).await);
        assert_eq!(files(&dir), Vec::<String>::new());
    }

    #[tokio::test]
    async fn payloads_that_keep_failing_go_last_and_take_turns() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let (url, ws) = workspace(201).await;
        let broken =
            |ids: &[&str]| *ws.broken.lock().unwrap() = ids.iter().map(|s| s.to_string()).collect();
        let sent = || -> Vec<String> {
            ws.got
                .lock()
                .unwrap()
                .iter()
                .map(|(_, _, body)| {
                    serde_json::from_slice::<Value>(body).unwrap()["recordId"]
                        .as_str()
                        .unwrap()
                        .to_string()
                })
                .collect()
        };
        broken(&["A-1", "B-1", "C-1", "D-1"]);
        let outbox = Outbox::new(url, None, Some(dir.clone()), None);
        for id in ["A-1", "B-1", "C-1", "D-1", "E-1"] {
            outbox.add_match(&record(id));
        }
        // Three failures in a row look like a workspace in trouble: stop.
        assert!(!outbox.drain(&client()).await);
        assert!(sent().is_empty());

        // Next try: payloads that haven't failed go first, so E-1 gets
        // through behind the three that keep failing.
        assert!(!outbox.drain(&client()).await);
        assert_eq!(sent(), ["E-1"]);

        // D-1's trouble is over. The failed ones go oldest failure first, so
        // D-1 is tried before A-1, B-1 and C-1 can stop the run again.
        broken(&["A-1", "B-1", "C-1"]);
        assert!(!outbox.drain(&client()).await);
        assert_eq!(sent(), ["E-1", "D-1"]);
        assert_eq!(
            files(&dir),
            ["match-A-1.json", "match-B-1.json", "match-C-1.json"]
        );
    }

    #[tokio::test]
    async fn without_a_directory_the_outbox_still_rides_out_an_outage() {
        let outbox = Outbox::new(down().await, None, None, None);
        outbox.add_match(&record("M-1"));
        outbox.add_match(&record("M-1")); // a retried terminal commit: one entry
        assert!(!outbox.drain(&client()).await);
        assert_eq!(outbox.pending(), ["match-M-1.json"]);
    }

    fn closed_log(dir: &Path, record_id: &str) -> PathBuf {
        let path = dir.join(format!("{record_id}.jsonl"));
        std::fs::write(
            &path,
            format!("{{\"t\":\"start\"}}\n{{\"t\":\"end\",\"recordId\":\"{record_id}\"}}\n"),
        )
        .unwrap();
        path
    }

    #[tokio::test]
    async fn decision_logs_are_gzipped_when_sent_and_kept_on_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let decisions = tmp.path().to_path_buf();
        let (url, ws) = workspace(201).await;
        let outbox = Outbox::new(
            url,
            None,
            Some(decisions.join("outbox")),
            Some(decisions.clone()),
        );
        let log = closed_log(&decisions, "ABCD-2-aa");
        outbox.add_decisions("ABCD-2-aa", &log);
        outbox.add_match(&record("ABCD-2-aa"));
        assert!(outbox.drain(&client()).await);

        let got = ws.got.lock().unwrap().clone();
        // The match goes first, so the log finds its match.
        assert_eq!(got[0].0, "/api/ingest/match");
        assert_eq!(got[1].0, "/api/ingest/decisions");
        assert_eq!(got[1].1.as_deref(), Some("ABCD-2-aa"));
        let mut text = String::new();
        flate2::read::GzDecoder::new(&got[1].2[..])
            .read_to_string(&mut text)
            .unwrap();
        assert!(text.ends_with("\"recordId\":\"ABCD-2-aa\"}\n"));
        assert_eq!(files(&decisions), ["ABCD-2-aa.jsonl.gz", "outbox"]);
        assert_eq!(files(&decisions.join("outbox")), Vec::<String>::new());
    }

    #[tokio::test]
    async fn startup_finds_logs_that_never_reached_the_outbox() {
        let tmp = tempfile::tempdir().unwrap();
        let decisions = tmp.path().to_path_buf();
        // Sent by an older server, or stranded by an outage.
        std::fs::write(decisions.join("OLD-1-aa.jsonl.gz"), b"gz").unwrap();
        // Closed, but the server stopped before queueing it.
        closed_log(&decisions, "NEW-1-bb");
        // A live game (restored after restart) and an abandoned one: never sent.
        std::fs::write(decisions.join("LIVE.jsonl"), "{\"t\":\"start\"}\n").unwrap();
        std::fs::write(
            decisions.join("X-1.unfinished.jsonl"),
            "{\"t\":\"start\"}\n",
        )
        .unwrap();
        // A gzip cut off by a crash.
        std::fs::write(decisions.join("NEW-1-bb.jsonl.gz.tmp"), b"half").unwrap();

        let outbox_dir = decisions.join("outbox");
        let outbox = Outbox::new(
            down().await,
            None,
            Some(outbox_dir.clone()),
            Some(decisions.clone()),
        );
        outbox.recover();
        assert_eq!(
            files(&outbox_dir),
            ["decisions-NEW-1-bb.json", "decisions-OLD-1-aa.json"]
        );
        assert!(!decisions.join("NEW-1-bb.jsonl.gz.tmp").exists());

        // Later starts don't send old logs again.
        std::fs::remove_file(outbox_dir.join("decisions-OLD-1-aa.json")).unwrap();
        let again = Outbox::new(
            down().await,
            None,
            Some(outbox_dir.clone()),
            Some(decisions.clone()),
        );
        again.recover();
        assert_eq!(files(&outbox_dir), ["decisions-NEW-1-bb.json"]);
    }

    #[test]
    fn gzip_in_place_is_atomic_and_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let log = closed_log(tmp.path(), "G-1");
        let gz = gzip_in_place(&log).unwrap();
        assert_eq!(files(tmp.path()), ["G-1.jsonl.gz"]);
        // A crash after the rename but before the original was removed.
        std::fs::write(&log, b"stale").unwrap();
        assert_eq!(gzip_in_place(&log).unwrap(), gz);
        assert_eq!(files(tmp.path()), ["G-1.jsonl.gz"]);
        assert_eq!(
            gzip_in_place(&tmp.path().join("missing.jsonl"))
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
    }
}
