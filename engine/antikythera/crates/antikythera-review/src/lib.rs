//! Game review (design §9.4): a directory of `GameRecord` files with a
//! SQLite index over their metadata, and step snapshots produced by
//! re-simulating a record, which is deterministic, so nothing but the
//! record is stored.

#![allow(clippy::doc_markdown)] // SQLite, axum

pub mod server;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use antikythera_core::card::{CardDef, CardPool, CardRef, Supertype, SupertypeSet, TypeSet};
use antikythera_core::decision::StepResult;
use antikythera_core::engine::Engine;
use antikythera_core::ids::PlayerId;
use antikythera_core::mana::ManaPool;
use antikythera_core::record::{DecisionNote, GameRecord};
use antikythera_core::state::{GameResult, GameState, ObjKind, Target, Zone};
use antikythera_core::view::ObjectView;
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

/// One row of the index.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameMeta {
    pub id: String,
    pub path: String,
    pub deck_a: String,
    pub deck_b: String,
    pub agent_a: String,
    pub agent_b: String,
    pub source: String,
    /// `P1`, `P2`, `draw`, or `unfinished`.
    pub result: String,
    pub turns: u32,
    pub actions: usize,
    pub seed: u64,
    /// Unix seconds when the record file was last written.
    pub imported: u64,
    pub tags: String,
}

/// The store: records on disk, metadata in `index.sqlite` beside them.
pub struct Store {
    dir: PathBuf,
    db: Mutex<Connection>,
}

fn meta_of(rec: &GameRecord, key: &str) -> String {
    rec.meta
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

fn result_text(r: Option<GameResult>) -> String {
    match r {
        Some(GameResult::Win { winner }) => format!("P{}", winner.0 + 1),
        Some(GameResult::Draw) => "draw".to_string(),
        None => "unfinished".to_string(),
    }
}

/// When a file was last written, in Unix seconds.
fn written(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

fn record_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    Ok(files)
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("game")
        .to_string()
}

/// Who played each seat. `aky sim` names both agents; an `antikythera-mcp` record
/// names the caller's seat and the built-in opponent.
fn agents(rec: &GameRecord) -> (String, String) {
    let (a, b) = (meta_of(rec, "agent_a"), meta_of(rec, "agent_b"));
    if !a.is_empty() || !b.is_empty() {
        return (a, b);
    }
    let caller = "mcp client".to_string();
    match meta_of(rec, "seat").as_str() {
        "0" => (caller, meta_of(rec, "opponent")),
        "1" => (meta_of(rec, "opponent"), caller),
        _ => (a, b),
    }
}

impl Store {
    /// Open (creating) the store in `dir`.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Store> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let db = Connection::open(dir.join("index.sqlite"))?;
        Store::with_index(dir, db)
    }

    /// The records in `dir` with the index held in memory, so that looking
    /// at a directory leaves nothing behind in it.
    pub fn open_in_memory(dir: impl Into<PathBuf>) -> Result<Store> {
        Store::with_index(dir.into(), Connection::open_in_memory()?)
    }

    fn with_index(dir: PathBuf, db: Connection) -> Result<Store> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS games (
                id TEXT PRIMARY KEY,
                path TEXT NOT NULL,
                deck_a TEXT, deck_b TEXT, agent_a TEXT, agent_b TEXT, source TEXT,
                result TEXT, turns INTEGER, actions INTEGER, seed INTEGER,
                imported INTEGER, tags TEXT
            );",
        )?;
        Ok(Store {
            dir,
            db: Mutex::new(db),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Index one record file (the id is the file stem).
    pub fn index_file(&self, path: &Path) -> Result<GameMeta> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let rec: GameRecord =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        let (agent_a, agent_b) = agents(&rec);
        let meta = GameMeta {
            id: stem(path),
            path: path.to_string_lossy().into_owned(),
            deck_a: meta_of(&rec, "deck_a"),
            deck_b: meta_of(&rec, "deck_b"),
            agent_a,
            agent_b,
            source: meta_of(&rec, "source"),
            result: result_text(rec.result),
            turns: rec.turns,
            actions: rec.actions.len(),
            seed: rec.seed,
            imported: written(path),
            tags: meta_of(&rec, "tags"),
        };
        self.db.lock().expect("index").execute(
            "INSERT OR REPLACE INTO games
             (id, path, deck_a, deck_b, agent_a, agent_b, source, result, turns, actions, seed, imported, tags)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                meta.id,
                meta.path,
                meta.deck_a,
                meta.deck_b,
                meta.agent_a,
                meta.agent_b,
                meta.source,
                meta.result,
                meta.turns,
                i64::try_from(meta.actions).unwrap_or(i64::MAX),
                i64::try_from(meta.seed).unwrap_or(i64::MAX),
                i64::try_from(meta.imported).unwrap_or(i64::MAX),
                meta.tags
            ],
        )?;
        Ok(meta)
    }

    /// Index every `*.json` under `dir` (not recursive). Returns how many.
    pub fn import(&self, dir: &Path) -> Result<usize> {
        let mut n = 0;
        for p in record_files(dir)? {
            match self.index_file(&p) {
                Ok(_) => n += 1,
                Err(e) => tracing::warn!("skipping {}: {e:#}", p.display()),
            }
        }
        Ok(n)
    }

    /// Bring the index up to date with the store directory: index record
    /// files that are new or rewritten, and drop rows whose file is gone.
    /// Returns the ids whose records changed, so a server that is running
    /// while games are played shows them without a restart.
    pub fn refresh(&self) -> Result<Vec<String>> {
        let known: HashMap<String, GameMeta> = self
            .list("", usize::MAX)?
            .into_iter()
            .map(|m| (m.id.clone(), m))
            .collect();
        let mut changed = Vec::new();
        for p in record_files(&self.dir)? {
            let id = stem(&p);
            if known.get(&id).is_some_and(|m| m.imported == written(&p)) {
                continue;
            }
            match self.index_file(&p) {
                Ok(_) => changed.push(id),
                Err(e) => tracing::debug!("skipping {}: {e:#}", p.display()),
            }
        }
        for m in known.values().filter(|m| !Path::new(&m.path).exists()) {
            self.db
                .lock()
                .expect("index")
                .execute("DELETE FROM games WHERE id = ?1", params![m.id])?;
            changed.push(m.id.clone());
        }
        Ok(changed)
    }

    /// Add a record to the store under `id` and index it.
    pub fn add(&self, id: &str, rec: &GameRecord) -> Result<GameMeta> {
        let path = self.dir.join(format!("{id}.json"));
        std::fs::write(&path, serde_json::to_string(rec)?)?;
        self.index_file(&path)
    }

    /// Games matching a substring filter on any text column, newest first.
    pub fn list(&self, filter: &str, limit: usize) -> Result<Vec<GameMeta>> {
        let db = self.db.lock().expect("index");
        // The filter is text to find, so its `%` and `_` match themselves.
        let mut like = String::from("%");
        for c in filter.chars() {
            if matches!(c, '%' | '_' | '\\') {
                like.push('\\');
            }
            like.push(c);
        }
        like.push('%');
        let mut stmt = db.prepare(
            "SELECT id, path, deck_a, deck_b, agent_a, agent_b, source, result, turns, actions, seed, imported, tags
             FROM games
             WHERE ?1 = '' OR id LIKE ?2 ESCAPE '\\' OR deck_a LIKE ?2 ESCAPE '\\'
                OR deck_b LIKE ?2 ESCAPE '\\' OR agent_a LIKE ?2 ESCAPE '\\'
                OR agent_b LIKE ?2 ESCAPE '\\' OR source LIKE ?2 ESCAPE '\\'
                OR result LIKE ?2 ESCAPE '\\' OR tags LIKE ?2 ESCAPE '\\'
             ORDER BY imported DESC, id DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![filter, like, i64::try_from(limit).unwrap_or(i64::MAX)],
            |r| {
                Ok(GameMeta {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    deck_a: r.get(2)?,
                    deck_b: r.get(3)?,
                    agent_a: r.get(4)?,
                    agent_b: r.get(5)?,
                    source: r.get(6)?,
                    result: r.get(7)?,
                    turns: r.get(8)?,
                    actions: r
                        .get::<_, i64>(9)
                        .map(|n| usize::try_from(n).unwrap_or(0))?,
                    seed: r.get::<_, i64>(10).map(|n| u64::try_from(n).unwrap_or(0))?,
                    imported: r.get::<_, i64>(11).map(|n| u64::try_from(n).unwrap_or(0))?,
                    tags: r.get(12)?,
                })
            },
        )?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get(&self, id: &str) -> Result<Option<(GameMeta, GameRecord)>> {
        let found = self.list("", usize::MAX)?.into_iter().find(|m| m.id == id);
        let Some(meta) = found else {
            return Ok(None);
        };
        let text = std::fs::read_to_string(&meta.path)?;
        let rec: GameRecord = serde_json::from_str(&text)?;
        Ok(Some((meta, rec)))
    }
}

/// A card definition as the page shows it: what is printed on the card.
#[derive(Clone, Debug, Serialize)]
pub struct CardInfo {
    pub name: String,
    pub cost: String,
    pub type_line: String,
    pub pt: Option<String>,
    pub loyalty: u32,
    pub text: String,
    /// A token or emblem definition, which has no Oracle page.
    pub token: bool,
    /// The card's other faces, as keys of the same table.
    pub faces: Vec<u32>,
}

/// One object at one step: its card (a key of [`Replay::cards`]) and what
/// is true of it now. Other objects are named by their `#n` labels.
#[derive(Clone, Debug, Serialize)]
pub struct Obj {
    pub id: String,
    pub card: u32,
    pub name: String,
    /// `card`, `token`, `emblem`, or `ability`.
    pub kind: &'static str,
    pub controller: u8,
    pub owner: u8,
    /// The current type line, when it differs from the printed one.
    pub type_line: Option<String>,
    /// Current power and toughness, for a creature on the battlefield.
    pub pt: Option<(i32, i32)>,
    pub damage: u32,
    pub tapped: bool,
    pub sick: bool,
    pub counters: Vec<(String, u32)>,
    pub keywords: Vec<String>,
    pub attacking: Option<String>,
    pub blocking: Option<String>,
    pub attached_to: Option<String>,
    pub targets: Vec<String>,
    /// The card under a face-down permanent, when the reviewer may see it.
    pub face_down: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Seat {
    pub life: i32,
    pub library: usize,
    pub hand_count: usize,
    pub hand: Vec<Obj>,
    pub graveyard: Vec<Obj>,
    pub exile: Vec<Obj>,
    /// Mana in the pool, as cost symbols (`{R}{R}{C}`).
    pub mana: String,
    pub lands_played: u32,
    pub lost: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Board {
    pub players: Vec<Seat>,
    pub battlefield: Vec<Obj>,
    /// Top first.
    pub stack: Vec<Obj>,
    /// Emblems.
    pub command: Vec<Obj>,
}

/// What a reviewer sees at one step: the decision taken from this state
/// and the state itself, with both hands: a reviewer sees everything.
#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    pub index: usize,
    pub turn: u32,
    pub step: String,
    pub active_player: u8,
    pub priority: u8,
    /// The decision at this point, if the game is still running.
    pub decision: Option<SnapshotDecision>,
    /// Events that led to this state (since the previous snapshot).
    pub events: Vec<String>,
    pub board: Board,
    /// The board as text for seat 1 (the §9.2 rendering a model is given).
    pub text: String,
    pub over: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SnapshotDecision {
    pub player: u8,
    pub kind: String,
    pub options: Vec<String>,
    /// The option the record took here (none at the last snapshot).
    pub chosen: Option<u32>,
    /// What the model said and spent on this decision, if it was a model's.
    pub note: Option<DecisionNote>,
}

/// A record played back: one snapshot per step, and every card they name.
/// `kind` says what the steps are, so the page can pick a view for them;
/// a game is the only kind so far.
#[derive(Clone, Debug, Serialize)]
pub struct Replay {
    pub kind: &'static str,
    pub cards: BTreeMap<u32, CardInfo>,
    pub steps: Vec<Snapshot>,
}

fn type_line<'a>(
    supertypes: SupertypeSet,
    types: TypeSet,
    subtypes: impl Iterator<Item = &'a str>,
) -> String {
    let mut words: Vec<String> = [
        Supertype::Basic,
        Supertype::Legendary,
        Supertype::Snow,
        Supertype::World,
    ]
    .into_iter()
    .filter(|st| supertypes.contains(*st))
    .map(|st| format!("{st:?}"))
    .collect();
    words.extend(types.iter().map(|t| format!("{t:?}")));
    let mut line = words.join(" ");
    let subs: Vec<&str> = subtypes.collect();
    if !subs.is_empty() {
        line.push_str(" — ");
        line.push_str(&subs.join(" "));
    }
    line
}

fn printed_type_line(def: &CardDef) -> String {
    type_line(
        def.supertypes,
        def.types,
        def.subtypes.iter().map(String::as_str),
    )
}

fn card_info(def: &CardDef) -> CardInfo {
    CardInfo {
        name: def.name.clone(),
        cost: def.mana_cost.to_string(),
        type_line: printed_type_line(def),
        pt: match (def.power, def.toughness) {
            (Some(p), Some(t)) => Some(format!("{p}/{t}")),
            _ => None,
        },
        loyalty: def.loyalty,
        text: def.oracle_text.clone(),
        token: def.token || def.emblem,
        faces: def.faces.iter().map(|f| f.0).collect(),
    }
}

fn target_label(t: Target) -> String {
    match t {
        Target::Player(p) => format!("P{}", p.0 + 1),
        Target::Object(id) => GameState::label(id),
    }
}

fn mana_text(pool: &ManaPool) -> String {
    let mut s = String::new();
    for (letter, n) in "WUBRG".chars().zip(pool.colored) {
        for _ in 0..n {
            s.push('{');
            s.push(letter);
            s.push('}');
        }
    }
    for _ in 0..pool.colorless {
        s.push_str("{C}");
    }
    s
}

/// One object as the reviewer sees it: what the seat's view shows of it,
/// plus the counters, keywords, and attachment the view leaves out.
fn obj(state: &GameState, v: &ObjectView) -> Obj {
    let mut out = Obj {
        id: GameState::label(v.id),
        card: v.def.0,
        name: v.name.clone(),
        kind: "card",
        controller: v.controller.0,
        owner: v.controller.0,
        type_line: None,
        pt: None,
        damage: v.damage,
        tapped: v.tapped,
        sick: v.summoning_sick,
        counters: Vec::new(),
        keywords: Vec::new(),
        attacking: v.attacking.map(target_label),
        blocking: v.blocking.map(GameState::label),
        attached_to: None,
        targets: v.targets.iter().copied().map(target_label).collect(),
        face_down: v.face_down_card.map(|c| c.0),
    };
    let Some(o) = state.objects.get(v.id) else {
        return out;
    };
    // A card the view hides (exiled face down) keeps only its place.
    if o.def != v.def {
        return out;
    }
    out.kind = match o.kind {
        ObjKind::Card => "card",
        ObjKind::Token => "token",
        ObjKind::Emblem => "emblem",
        ObjKind::Ability => "ability",
    };
    out.owner = o.owner.0;
    if o.zone != Zone::Battlefield {
        return out;
    }
    out.counters = o
        .counters
        .iter()
        .map(|(kind, n)| (kind.name().to_string(), *n))
        .collect();
    out.attached_to = o.attached_to.map(GameState::label);
    if let Some(c) = state.characteristics(v.id) {
        if c.is_creature() {
            out.pt = Some((c.power(), c.toughness()));
        }
        out.keywords = c.keywords.iter().map(|k| k.name().to_string()).collect();
        let now = type_line(
            c.supertypes,
            c.types,
            c.subtypes.iter().map(|s| state.pool.subtype_name(*s)),
        );
        if now != printed_type_line(state.pool.get(v.def)) {
            out.type_line = Some(now);
        }
    }
    out
}

fn board(state: &GameState) -> Board {
    let view = state.observe(PlayerId(0));
    // A view holds its own seat's hand; the other hand is in the other's.
    let other = state.observe(PlayerId(1));
    let objs = |list: &[ObjectView]| list.iter().map(|v| obj(state, v)).collect::<Vec<_>>();
    let players = view
        .players
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let hand = p
                .hand
                .as_ref()
                .or_else(|| other.players.get(i).and_then(|o| o.hand.as_ref()));
            let mut mana = mana_text(&p.mana_pool);
            if p.restricted_mana.total() > 0 {
                mana.push_str(" restricted ");
                mana.push_str(&mana_text(&p.restricted_mana));
            }
            Seat {
                life: p.life,
                library: p.library_count,
                hand_count: p.hand_count,
                hand: hand.map(|h| objs(h)).unwrap_or_default(),
                graveyard: objs(&p.graveyard),
                exile: objs(&p.exile),
                mana,
                lands_played: p.lands_played_this_turn,
                lost: p.lost,
            }
        })
        .collect();
    let command = state
        .emblems
        .iter()
        .filter_map(|id| {
            let o = state.objects.get(*id)?;
            Some(Obj {
                id: GameState::label(*id),
                card: o.def.0,
                name: state.name_of(*id).to_string(),
                kind: "emblem",
                controller: o.controller.0,
                owner: o.owner.0,
                type_line: None,
                pt: None,
                damage: 0,
                tapped: false,
                sick: false,
                counters: Vec::new(),
                keywords: Vec::new(),
                attacking: None,
                blocking: None,
                attached_to: None,
                targets: Vec::new(),
                face_down: None,
            })
        })
        .collect();
    let mut stack = objs(&view.stack);
    stack.reverse();
    Board {
        players,
        battlefield: objs(&view.battlefield),
        stack,
        command,
    }
}

fn snapshot(
    engine: &Engine,
    index: usize,
    chosen: Option<u32>,
    note: Option<&DecisionNote>,
    cursor: &mut usize,
) -> Snapshot {
    let state = engine.state();
    let viewer = PlayerId(0);
    let events: Vec<String> = state.log[*cursor..]
        .iter()
        .filter_map(|e| antikythera_core::event_text::describe(state, e, viewer))
        .collect();
    *cursor = state.log.len();
    let (decision, over) = match engine.current() {
        StepResult::Decision(d) => (
            Some(SnapshotDecision {
                player: d.player.0,
                kind: format!("{:?}", d.kind),
                options: d.describe_options(state),
                chosen,
                note: note.cloned(),
            }),
            None,
        ),
        StepResult::Over(r) => (None, Some(result_text(Some(*r)))),
    };
    Snapshot {
        index,
        turn: state.turn_number,
        step: format!("{:?}", state.step),
        active_player: state.active_player.0,
        priority: state.priority.0,
        decision,
        events,
        board: board(state),
        text: state.describe(viewer),
        over,
    }
}

/// Every card the snapshots name, and those cards' other faces.
fn card_table(pool: &CardPool, steps: &[Snapshot]) -> BTreeMap<u32, CardInfo> {
    let mut todo: Vec<u32> = Vec::new();
    for s in steps {
        let b = &s.board;
        let seats = b
            .players
            .iter()
            .flat_map(|p| p.hand.iter().chain(&p.graveyard).chain(&p.exile));
        for o in seats
            .chain(&b.battlefield)
            .chain(&b.stack)
            .chain(&b.command)
        {
            todo.push(o.card);
            todo.extend(o.face_down);
        }
    }
    let mut cards = BTreeMap::new();
    while let Some(n) = todo.pop() {
        if cards.contains_key(&n) {
            continue;
        }
        let info = card_info(pool.get(CardRef(n)));
        todo.extend(&info.faces);
        cards.insert(n, info);
    }
    cards
}

/// Re-simulate a record into one snapshot per recorded action plus the
/// final state.
pub fn replay(pool: &Arc<CardPool>, rec: &GameRecord) -> Result<Replay> {
    let config = rec
        .config(pool, true)
        .context("the record names a card not in the corpus")?;
    let mut engine = Engine::new(pool.clone(), &config);
    let notes: HashMap<usize, &DecisionNote> = rec.notes.iter().map(|n| (n.action, n)).collect();
    let mut steps = Vec::with_capacity(rec.actions.len() + 1);
    let mut cursor = 0usize;
    for (i, a) in rec.actions.iter().enumerate() {
        steps.push(snapshot(
            &engine,
            i,
            Some(*a),
            notes.get(&i).copied(),
            &mut cursor,
        ));
        engine
            .step(*a)
            .with_context(|| format!("action {i} rejected on replay"))?;
    }
    steps.push(snapshot(
        &engine,
        rec.actions.len(),
        None,
        None,
        &mut cursor,
    ));
    Ok(Replay {
        kind: "game",
        cards: card_table(pool, &steps),
        steps,
    })
}

/// Replays cached per game id.
#[derive(Default)]
pub struct ReplayCache {
    inner: Mutex<HashMap<String, Arc<Replay>>>,
}

impl ReplayCache {
    pub fn get_or_build(
        &self,
        id: &str,
        build: impl FnOnce() -> Result<Replay>,
    ) -> Result<Arc<Replay>> {
        if let Some(v) = self.inner.lock().expect("cache").get(id) {
            return Ok(v.clone());
        }
        let v = Arc::new(build()?);
        self.inner
            .lock()
            .expect("cache")
            .insert(id.to_string(), v.clone());
        Ok(v)
    }

    /// Forget a game whose record file changed.
    pub fn forget(&self, id: &str) {
        self.inner.lock().expect("cache").remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_indexes_and_snapshots_replay() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let decks = [
            antikythera_sim::decks::by_name(&pool, "mono-red").unwrap(),
            antikythera_sim::decks::by_name(&pool, "mono-green").unwrap(),
        ];
        let config = antikythera_core::engine::GameConfig {
            decks: decks.to_vec(),
            starting_life: 20,
            seed: 3,
            logging: false,
            ..antikythera_core::engine::GameConfig::default()
        };
        let mut agents: [Box<dyn antikythera_agents::Agent>; 2] = [
            antikythera_agents::by_name("random", 1).unwrap(),
            antikythera_agents::by_name("greedy", 2).unwrap(),
        ];
        let summary = antikythera_sim::play(&pool, &config, &mut agents);
        let dir =
            std::env::temp_dir().join(format!("antikythera-review-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let mut rec = summary.record.clone();
        rec.meta
            .push(("deck_a".to_string(), "mono-red".to_string()));
        let meta = store.add("g1", &rec).unwrap();
        assert_eq!(meta.deck_a, "mono-red");
        assert_eq!(store.list("", 10).unwrap().len(), 1);
        assert_eq!(store.list("mono-red", 10).unwrap().len(), 1);
        assert_eq!(store.list("nothing", 10).unwrap().len(), 0);
        let (_, again) = store.get("g1").unwrap().unwrap();
        assert_eq!(again.actions, rec.actions);
        let played = replay(&pool, &rec).unwrap();
        let snaps = &played.steps;
        assert_eq!(snaps.len(), rec.actions.len() + 1);
        assert!(snaps.last().unwrap().over.is_some());
        assert_eq!(
            snaps[0].decision.as_ref().unwrap().chosen,
            Some(rec.actions[0])
        );
        // Both hands are visible to a reviewer.
        assert_eq!(snaps[0].board.players[1].hand.len(), 7);
        // Every card on the board is in the table, with its printed text.
        let hand = &snaps[0].board.players[0].hand;
        assert!(hand.iter().all(|o| played.cards.contains_key(&o.card)));
        assert!(
            played
                .cards
                .values()
                .any(|c| c.name == "Mountain" && c.type_line == "Basic Land — Mountain")
        );
        assert!(played.cards.values().any(|c| c.cost.contains("{R}")));
        // A file dropped into the store is picked up, and one removed is dropped.
        std::fs::copy(dir.join("g1.json"), dir.join("g2.json")).unwrap();
        assert_eq!(store.refresh().unwrap(), vec!["g2".to_string()]);
        std::fs::remove_file(dir.join("g1.json")).unwrap();
        assert_eq!(store.refresh().unwrap(), vec!["g1".to_string()]);
        assert_eq!(store.list("", 10).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
