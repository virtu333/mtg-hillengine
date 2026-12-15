//! How likely a player is to win from a position, fitted to finished games.
//!
//! `eval` scores a position with weights set by hand. This module scores
//! it with weights fitted to self-play: `hillsim value-fit` plays the
//! decks against each other, notes the position at the start of every
//! turn and who went on to win, and fits a logistic model to that. The
//! lookahead then reads its horizon as a chance of winning.
//!
//! The model is linear in two kinds of feature:
//!
//! - what each side has in general (life, lands, cards in hand, creatures
//!   and their size, the damage it threatens), as the active player's
//!   amount minus the other player's;
//! - one weight per card and zone: a copy on the battlefield, in hand, in
//!   the graveyard. This is where a card worth more than its size shows
//!   (an engine, a lord), and one worth less.
//!
//! A card the fit never saw falls back on the average weight of cards
//! of its kind and cost. The fit uses game results only: it never sees
//! outside matchup data.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use antikythera_core::card::{CardDef, CardPool, CounterKind, Keyword};
use antikythera_core::ids::PlayerId;
use antikythera_core::state::{GameState, ObjKind};
use antikythera_core::turn::Step;

use crate::eval;
use crate::profile;

/// Features that are one side's amount minus the other's.
pub const SIDE: usize = 26;
/// Features about the player whose turn it is.
pub const TURN: usize = 7;
pub const SCALARS: usize = SIDE + TURN;
/// Battlefield, hand, graveyard.
pub const ZONES: usize = 3;
pub const ZONE_NAMES: [&str; ZONES] = ["battlefield", "hand", "graveyard"];

pub const SCALAR_NAMES: [&str; SCALARS] = [
    "life 1-5",
    "life 6-10",
    "life 11-20",
    "life over 20",
    "lands 1-2",
    "lands 3-4",
    "lands 5-6",
    "lands over 6",
    "other mana sources",
    "spells in hand 1-2",
    "spells in hand 3-5",
    "spells in hand over 5",
    "a land in hand",
    "more lands in hand",
    "land drops still wanted",
    "creatures",
    "total power",
    "total toughness",
    "evasive power",
    "biggest power",
    "+1/+1 counters",
    "loyalty",
    "other permanents",
    "graveyard size",
    "library nearly empty",
    "untapped creatures",
    "on turn",
    "on turn, before the draw",
    "on turn with lethal damage on board",
    "facing lethal damage next turn",
    "share of their life my attack takes",
    "share of my life their attack takes",
    "hand-set evaluation",
];

fn piece(x: i32, from: i32, width: i32) -> f32 {
    (x - from).clamp(0, width) as f32 / width as f32
}

fn side_scalars(state: &GameState, p: PlayerId) -> [f32; SIDE] {
    let player = state.player(p);
    let mut lands = 0i32;
    let mut other_mana = 0i32;
    let mut creatures = 0i32;
    let mut untapped = 0i32;
    let mut power = 0i32;
    let mut toughness = 0i32;
    let mut evasive = 0i32;
    let mut biggest = 0i32;
    let mut counters = 0i32;
    let mut loyalty = 0i32;
    let mut others = 0i32;
    for id in state.permanents_of(p) {
        let o = &state.objects[id];
        let Some(c) = state.characteristics(id) else { continue };
        if c.is_land() {
            lands += 1;
        } else if profile::of(&state.pool, o.def).is(profile::MANA) {
            other_mana += 1;
        }
        if c.is_creature() {
            creatures += 1;
            if !o.tapped {
                untapped += 1;
            }
            let pw = c.power().max(0);
            power += pw;
            toughness += c.toughness().max(0);
            if c.has(Keyword::Flying) || c.has(Keyword::Unblockable) || c.has(Keyword::Menace) || c.has(Keyword::Trample) {
                evasive += pw;
            }
            biggest = biggest.max(pw);
            counters += i32::try_from(o.counters(CounterKind::PlusOnePlusOne)).unwrap_or(0);
        } else if c.is_planeswalker() {
            loyalty += i32::try_from(o.counters(CounterKind::Loyalty)).unwrap_or(0);
        } else if !c.is_land() {
            others += 1;
        }
    }
    let mut spells = 0i32;
    let mut hand_lands = 0i32;
    for id in &player.hand {
        if state.def_of(*id).is_some_and(CardDef::is_land) {
            hand_lands += 1;
        } else {
            spells += 1;
        }
    }
    let life = player.life;
    let library = i32::try_from(player.library.len()).unwrap_or(i32::MAX);
    let graveyard = i32::try_from(player.graveyard.len()).unwrap_or(i32::MAX);
    [
        piece(life, 0, 5),
        piece(life, 5, 5),
        piece(life, 10, 10),
        piece(life, 20, 20),
        piece(lands, 0, 2),
        piece(lands, 2, 2),
        piece(lands, 4, 2),
        piece(lands, 6, 4),
        piece(other_mana, 0, 4),
        piece(spells, 0, 2),
        piece(spells, 2, 3),
        piece(spells, 5, 4),
        piece(hand_lands, 0, 1),
        piece(hand_lands, 1, 3),
        hand_lands.min((5 - lands).max(0)) as f32 / 3.0,
        piece(creatures, 0, 8),
        power.min(24) as f32 / 8.0,
        toughness.min(24) as f32 / 8.0,
        evasive.min(16) as f32 / 8.0,
        biggest.min(12) as f32 / 8.0,
        counters.min(16) as f32 / 8.0,
        loyalty.min(12) as f32 / 6.0,
        piece(others, 0, 6),
        graveyard.min(20) as f32 / 10.0,
        piece(8 - library, 0, 8),
        piece(untapped, 0, 8),
    ]
}

/// The key a card's weights are filed under: its name, and for a token
/// its size too (two tokens can share a name).
pub fn card_key(def: &CardDef) -> String {
    if def.token {
        match (def.power, def.toughness) {
            (Some(p), Some(t)) => format!("{} token {p}/{t}", def.name),
            _ => format!("{} token", def.name),
        }
    } else {
        def.name.clone()
    }
}

/// Every feature of the position as (index, amount), from the side of
/// the player whose turn it is. Indices below `SCALARS` are the general
/// features; then three per card definition, one per zone.
pub fn visit(state: &GameState, mut f: impl FnMut(u32, f32)) {
    let a = state.active_player;
    let b = state.opponent(a);
    let sa = side_scalars(state, a);
    let sb = side_scalars(state, b);
    for k in 0..SIDE {
        let d = sa[k] - sb[k];
        if d != 0.0 {
            f(k as u32, d);
        }
    }
    f(SIDE as u32, 1.0);
    if matches!(state.step, Step::Untap | Step::Upkeep) {
        f(SIDE as u32 + 1, 1.0);
    }
    let (value, (mine, theirs)) = eval::evaluate_with_threats(state, a);
    let (my_life, their_life) = (state.player(a).life, state.player(b).life);
    if their_life > 0 && mine >= their_life {
        f(SIDE as u32 + 2, 1.0);
    }
    if my_life > 0 && theirs >= my_life {
        f(SIDE as u32 + 3, 1.0);
    }
    let share = |dmg: i32, life: i32| (dmg as f32 / life.max(1) as f32).min(1.0);
    if mine > 0 {
        f(SIDE as u32 + 4, share(mine, their_life));
    }
    if theirs > 0 {
        f(SIDE as u32 + 5, share(theirs, my_life));
    }
    // The hand-set evaluation as one more feature: the fit starts from
    // it and learns what it misses.
    let hand = (value / 20.0).clamp(-3.0, 3.0) as f32;
    if hand != 0.0 {
        f(SIDE as u32 + 6, hand);
    }
    let base = SCALARS as u32;
    for (p, sign) in [(a, 1.0f32), (b, -1.0f32)] {
        for id in state.permanents_of(p) {
            let o = &state.objects[id];
            let r = if o.kind == ObjKind::Token { o.def } else { o.card };
            f(base + r.0 * ZONES as u32, sign);
        }
        let player = state.player(p);
        for id in &player.hand {
            if let Some(o) = state.objects.get(*id) {
                f(base + o.card.0 * ZONES as u32 + 1, sign);
            }
        }
        for id in &player.graveyard {
            if let Some(o) = state.objects.get(*id) {
                f(base + o.card.0 * ZONES as u32 + 2, sign);
            }
        }
    }
}

/// Fitted weights, ready to score positions.
pub struct Model {
    scalars: [f32; SCALARS],
    /// Per card definition and zone.
    cards: Vec<[f32; ZONES]>,
    /// A file of the strategic model (`strat`) holds these weights and
    /// none of the above.
    strat: Option<crate::strat::Model>,
}

impl Model {
    /// Read weights in the text form `write` makes, resolving card keys
    /// against `pool`. Cards the file doesn't name get the file's
    /// fallback for their kind and cost.
    pub fn parse(text: &str, pool: &CardPool) -> Result<Model, String> {
        if text.lines().next().is_some_and(|l| l.trim() == crate::strat::HEADER) {
            return Ok(Model { scalars: [0.0; SCALARS], cards: Vec::new(), strat: Some(crate::strat::Model::parse(text)?) });
        }
        let mut scalars = [0.0f32; SCALARS];
        let mut by_key: HashMap<&str, [Option<f32>; ZONES]> = HashMap::new();
        // Fallbacks by zone, creature or not, and mana value up to 7.
        let mut generic = [[[0.0f32; 8]; 2]; ZONES];
        let mut seen_scalars = 0;
        for (n, line) in text.lines().enumerate() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            let bad = || format!("value weights line {}: {line}", n + 1);
            let num = |s: &str| s.parse::<f32>().map_err(|_| bad());
            match cols.as_slice() {
                ["s", name, w] => {
                    let i = SCALAR_NAMES.iter().position(|x| x == name).ok_or_else(bad)?;
                    scalars[i] = num(w)?;
                    seen_scalars += 1;
                }
                ["c", zone, key, w, ..] => {
                    let z = ZONE_NAMES.iter().position(|x| x == zone).ok_or_else(bad)?;
                    by_key.entry(key).or_insert([None; ZONES])[z] = Some(num(w)?);
                }
                ["g", zone, kind, mv, w] => {
                    let z = ZONE_NAMES.iter().position(|x| x == zone).ok_or_else(bad)?;
                    let k = usize::from(*kind == "creature");
                    let m: usize = mv.parse().map_err(|_| bad())?;
                    generic[z][k][m.min(7)] = num(w)?;
                }
                _ => return Err(bad()),
            }
        }
        if seen_scalars != SCALARS {
            return Err(format!("value weights: {seen_scalars} general weights, expected {SCALARS}"));
        }
        let mut cards = vec![[0.0f32; ZONES]; pool.len()];
        for (r, def) in pool.iter() {
            let key = card_key(def);
            let named = by_key.get(key.as_str()).copied().unwrap_or([None; ZONES]);
            let k = usize::from(def.is_creature());
            let m = (def.mana_cost.mana_value() as usize).min(7);
            for z in 0..ZONES {
                let fallback = if def.is_land() || def.token { 0.0 } else { generic[z][k][m] };
                cards[r.0 as usize][z] = named[z].unwrap_or(fallback);
            }
        }
        Ok(Model { scalars, cards, strat: None })
    }

    /// The strategic model, when the weights are of that kind.
    pub fn strat(&self) -> Option<&crate::strat::Model> {
        self.strat.as_ref()
    }

    /// The chance that `me` wins from here, as the model sees it.
    pub fn win_probability(&self, state: &GameState, me: PlayerId) -> f64 {
        if let Some(m) = &self.strat {
            return m.win_probability(state, me);
        }
        let mut logit = 0.0f32;
        visit(state, |i, v| {
            let i = i as usize;
            logit += v * if i < SCALARS {
                self.scalars[i]
            } else {
                let c = i - SCALARS;
                self.cards.get(c / ZONES).map_or(0.0, |w| w[c % ZONES])
            };
        });
        let p = 1.0 / (1.0 + f64::from(-logit).exp());
        if state.active_player == me { p } else { 1.0 - p }
    }
}

/// The weights shipped with hillsim. The file sits with the sources so
/// that a study's id changes when the weights do (`build.rs`).
pub const SHIPPED: &str = include_str!("value_weights.tsv");

static MODEL: OnceLock<Option<Model>> = OnceLock::new();
/// Each file read so far: its path, the model or why it did not read,
/// and the hash of its text.
type Loaded = (&'static str, Result<&'static Model, String>, Option<String>);
static FILES: Mutex<Vec<Loaded>> = Mutex::new(Vec::new());

/// Weights read from a file, for trying a fit before shipping it. Read
/// once per process and path.
pub fn from_file(path: &'static str, pool: &CardPool) -> Option<&'static Model> {
    loaded(path, pool, true).0.ok()
}

/// What tells the weights read from `path` from any other weights: 12
/// hex digits of the SHA-256 of the file's text, None when there was no
/// text to read. It is the hash of the very text `from_file`'s model was
/// read from, since a file is read once per process, so a study's id can
/// name the weights its games were played with.
pub fn file_hash(path: &'static str, pool: &CardPool) -> Option<String> {
    loaded(path, pool, false).1
}

/// Whether the weights at `path` read, and why not. The same reading
/// that `from_file` plays by: a file changed after this check is not
/// read again.
pub fn check_file(path: &'static str, pool: &CardPool) -> Result<(), String> {
    loaded(path, pool, false).0.map(|_| ())
}

/// `warn` says so on stderr when the file is first read and does not
/// read; a caller that takes the error says it itself.
fn loaded(path: &'static str, pool: &CardPool, warn: bool) -> (Result<&'static Model, String>, Option<String>) {
    let mut files = FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, m, h)) = files.iter().find(|(p, _, _)| *p == path) {
        return (m.clone(), h.clone());
    }
    let text = std::fs::read_to_string(path);
    let hash = text.as_ref().ok().map(|t| crate::study::sha_hex(t)[..12].to_string());
    let model = text.map_err(|e| format!("{path}: {e}")).and_then(|t| Model::parse(&t, pool)).map(|m| &*Box::leak(Box::new(m)));
    if warn && let Err(e) = &model {
        eprintln!("hillsim: {e}; using the hand-set evaluation");
    }
    files.push((path, model.clone(), hash.clone()));
    (model, hash)
}

/// One shared copy of a path given in a pilot's name.
pub fn intern(path: &str) -> &'static str {
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(n) = names.iter().find(|n| **n == path) {
        return n;
    }
    let n: &'static str = Box::leak(path.to_string().into_boxed_str());
    names.push(n);
    n
}

/// The shipped model, parsed once per process against `pool`. None when
/// the shipped file holds no weights.
pub fn shipped(pool: &CardPool) -> Option<&'static Model> {
    MODEL
        .get_or_init(|| {
            if SHIPPED.lines().all(|l| l.starts_with('#') || l.trim().is_empty()) {
                return None;
            }
            match Model::parse(SHIPPED, pool) {
                Ok(m) => Some(m),
                Err(e) => {
                    eprintln!("hillsim: {e}; using the hand-set evaluation");
                    None
                }
            }
        })
        .as_ref()
}

// ----- fitting -----

/// One position: its features, and whether the player on turn won.
pub struct Sample {
    pub idx: Vec<u32>,
    pub val: Vec<f32>,
    pub won: bool,
}

pub fn sample(state: &GameState) -> Sample {
    let mut s = Sample { idx: Vec::with_capacity(64), val: Vec::with_capacity(64), won: false };
    visit(state, |i, v| {
        s.idx.push(i);
        s.val.push(v);
    });
    s
}

pub struct Fit {
    pub weights: Vec<f32>,
    /// Times each feature was non-zero in the fitting samples.
    pub seen: Vec<u32>,
    /// Log loss and accuracy on the samples held back.
    pub held_loss: f64,
    pub held_accuracy: f64,
    /// The same for "the player on turn wins as often as on average".
    pub base_loss: f64,
}

fn logit(w: &[f32], s: &Sample) -> f32 {
    s.idx.iter().zip(&s.val).map(|(i, v)| w[*i as usize] * v).sum()
}

/// Logistic regression by AdaGrad. `train` and `held` are positions from
/// different games. Card weights are pulled towards zero by `l2`, so a
/// card seen a handful of times stays near the fallback.
pub fn fit(train: &[Sample], held: &[Sample], dim: usize, l2: f32, epochs: u32, seed: u64) -> Fit {
    let mut w = vec![0.0f32; dim];
    let mut g2 = vec![1e-6f32; dim];
    let mut seen = vec![0u32; dim];
    for s in train {
        for i in &s.idx {
            seen[*i as usize] += 1;
        }
    }
    let mut order: Vec<u32> = (0..u32::try_from(train.len()).unwrap_or(u32::MAX)).collect();
    let mut rng = seed | 1;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let rate = 0.05f32;
    for _ in 0..epochs {
        for i in (1..order.len()).rev() {
            let j = (next() % (i as u64 + 1)) as usize;
            order.swap(i, j);
        }
        for k in &order {
            let s = &train[*k as usize];
            let p = 1.0 / (1.0 + (-logit(&w, s)).exp());
            let err = p - f32::from(u8::from(s.won));
            for (i, v) in s.idx.iter().zip(&s.val) {
                let i = *i as usize;
                let reg = if i >= SCALARS { l2 * w[i] } else { 0.0 };
                let g = err * v + reg;
                g2[i] += g * g;
                w[i] -= rate * g / g2[i].sqrt();
            }
        }
    }
    let rate_won = train.iter().filter(|s| s.won).count() as f64 / train.len().max(1) as f64;
    let mut loss = 0.0;
    let mut base = 0.0;
    let mut right = 0usize;
    for s in held {
        let p = f64::from(1.0 / (1.0 + (-logit(&w, s)).exp())).clamp(1e-6, 1.0 - 1e-6);
        loss -= if s.won { p.ln() } else { (1.0 - p).ln() };
        base -= if s.won { rate_won.ln() } else { (1.0 - rate_won).ln() };
        if (p >= 0.5) == s.won {
            right += 1;
        }
    }
    let n = held.len().max(1) as f64;
    Fit { weights: w, seen, held_loss: loss / n, held_accuracy: right as f64 / n, base_loss: base / n }
}

/// The fitted weights as text: general weights, a weight per card and
/// zone seen at least `min_seen` times, and fallbacks by kind and cost.
pub fn write(fit: &Fit, pool: &CardPool, min_seen: u32, header: &str) -> String {
    let mut out = String::new();
    for line in header.lines() {
        out.push_str("# ");
        out.push_str(line);
        out.push('\n');
    }
    for (i, name) in SCALAR_NAMES.iter().enumerate() {
        out.push_str(&format!("s\t{name}\t{:.4}\n", fit.weights[i]));
    }
    // Several definitions can share a key (a card's faces, like tokens):
    // their samples are pooled by taking the most seen.
    let mut rows: HashMap<(usize, String), (f32, u32)> = HashMap::new();
    let mut sums = [[[0.0f64; 8]; 2]; ZONES];
    let mut counts = [[[0.0f64; 8]; 2]; ZONES];
    for (r, def) in pool.iter() {
        for z in 0..ZONES {
            let i = SCALARS + r.0 as usize * ZONES + z;
            let n = fit.seen.get(i).copied().unwrap_or(0);
            if n < min_seen {
                continue;
            }
            let w = fit.weights[i];
            let e = rows.entry((z, card_key(def))).or_insert((w, n));
            if n > e.1 {
                *e = (w, n);
            }
            if !def.is_land() && !def.token {
                let k = usize::from(def.is_creature());
                let m = (def.mana_cost.mana_value() as usize).min(7);
                sums[z][k][m] += f64::from(w) * f64::from(n);
                counts[z][k][m] += f64::from(n);
            }
        }
    }
    let mut keys: Vec<&(usize, String)> = rows.keys().collect();
    keys.sort();
    for k in keys {
        let (w, n) = rows[k];
        out.push_str(&format!("c\t{}\t{}\t{w:.4}\t{n}\n", ZONE_NAMES[k.0], k.1));
    }
    for z in 0..ZONES {
        for (k, kind) in ["other", "creature"].iter().enumerate() {
            for m in 0..8 {
                if counts[z][k][m] > 0.0 {
                    out.push_str(&format!("g\t{}\t{kind}\t{m}\t{:.4}\n", ZONE_NAMES[z], sums[z][k][m] / counts[z][k][m]));
                }
            }
        }
    }
    out
}
