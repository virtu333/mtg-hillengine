//! Paired comparison of lists of one deck (`hillsim compare`).
//!
//! The engine shuffles a library by position, and `run` fills the
//! positions in the order a list names its cards. Two lists that differ
//! in one card therefore draw unrelated hands from the same seed, and
//! the difference of their win rates carries the noise of both.
//!
//! Here the lists are laid out slot by slot so that a card two lists
//! share sits in the same slot of both. From one seed both then shuffle
//! the same way: the shared cards come in the same order, and the games
//! are the same until a changed card is drawn or a choice differs. Each
//! seed pair is played with every list, and a variant is judged by its
//! difference from the base seed by seed.
//!
//! Seeds come from `--seed` and the opponent's main deck, never from a file
//! name, and the layout never from the order of a file's lines. A sideboard
//! guide is another matter: it belongs to one registered 75 and can name
//! its opponents, so in best of three with guides a changed or renamed list
//! may board by another plan than the base (the report says when).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use rayon::prelude::*;

use antikythera_core::card::{CardPool, CardRef};
use antikythera_core::engine::{Engine, GameConfig};
use antikythera_core::ids::PlayerId;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::board::{self, Library, Mode, Plan};
use crate::stats::Interval;
use crate::study::{self, DeckIn, ENGINE_REV, Side, Study};
use crate::trust::Trust;

type Key = (String, u32);

fn key(pool: &CardPool, c: CardRef) -> Key {
    (pool.get(c).name.clone(), c.0)
}

fn counts(pool: &CardPool, list: &[CardRef]) -> BTreeMap<Key, usize> {
    let mut m = BTreeMap::new();
    for c in list {
        *m.entry(key(pool, *c)).or_insert(0) += 1;
    }
    m
}

fn spread(m: &BTreeMap<Key, usize>) -> Vec<CardRef> {
    m.iter().flat_map(|((_, c), n)| std::iter::repeat_n(CardRef(*c), *n)).collect()
}

/// Lay lists out slot by slot. The first list is the base: the cards every
/// list has come first, by name, then the base's other cards, by name. Each
/// other list keeps every card it shares with the base in the base's slot,
/// and its own cards fill the slots that leaves, by name.
///
/// So the result does not depend on the order a list was written in, a list
/// differs from the base in exactly as many slots as it has cards the base
/// lacks, and with two lists it makes no difference which one is the base.
/// Variants are lined up with the base, not with each other, and the
/// base's own layout depends on which variants it is laid out with.
///
/// Lists of another size than the first can't share its shuffle. They are
/// laid out among themselves the same way, the first of each size as the
/// base of its size.
pub fn align(pool: &CardPool, lists: &[&[CardRef]]) -> Vec<Vec<CardRef>> {
    let mut out = vec![Vec::new(); lists.len()];
    let mut sizes: Vec<usize> = Vec::new();
    for l in lists {
        if !sizes.contains(&l.len()) {
            sizes.push(l.len());
        }
    }
    for size in sizes {
        let group: Vec<usize> = (0..lists.len()).filter(|i| lists[*i].len() == size).collect();
        let laid = align_one_size(pool, &group.iter().map(|i| lists[*i]).collect::<Vec<_>>());
        for (i, l) in group.into_iter().zip(laid) {
            out[i] = l;
        }
    }
    out
}

/// `align` for lists of one size.
fn align_one_size(pool: &CardPool, lists: &[&[CardRef]]) -> Vec<Vec<CardRef>> {
    let all: Vec<BTreeMap<Key, usize>> = lists.iter().map(|l| counts(pool, l)).collect();
    let mut common = all[0].clone();
    for m in all.iter().skip(1) {
        for (k, c) in &mut common {
            *c = (*c).min(m.get(k).copied().unwrap_or(0));
        }
    }
    let rest: BTreeMap<Key, usize> = all[0].iter().map(|(k, c)| (k.clone(), c - common[k])).collect();
    let mut base = spread(&common);
    base.extend(spread(&rest));

    let mut out = Vec::with_capacity(lists.len());
    for m in &all {
        let mut left = m.clone();
        let mut laid: Vec<Option<CardRef>> = base
            .iter()
            .map(|c| {
                let have = left.get_mut(&key(pool, *c))?;
                (*have > 0).then(|| {
                    *have -= 1;
                    *c
                })
            })
            .collect();
        let mut own = spread(&left).into_iter();
        for slot in &mut laid {
            if slot.is_none() {
                *slot = own.next();
            }
        }
        out.push(laid.into_iter().flatten().collect());
    }
    out
}

/// Slots in which two laid-out lists hold different cards.
pub fn changed(a: &[CardRef], b: &[CardRef]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x != y).count() + a.len().abs_diff(b.len())
}

/// What a variant adds to and takes from the base, by name.
fn swaps(pool: &CardPool, base: &[CardRef], variant: &[CardRef]) -> String {
    let (b, v) = (counts(pool, base), counts(pool, variant));
    let mut parts = Vec::new();
    for (k, n) in &b {
        let have = v.get(k).copied().unwrap_or(0);
        if have < *n {
            parts.push(format!("-{} {}", n - have, k.0));
        }
    }
    for (k, n) in &v {
        let had = b.get(k).copied().unwrap_or(0);
        if had < *n {
            parts.push(format!("+{} {}", n - had, k.0));
        }
    }
    parts.join(", ")
}

/// The first seed against one opponent, from the run's seed and the cards
/// of the opponent's main deck. No name of a file and no order of lines
/// goes in, so a renamed or rewritten list plays the same games. The run's
/// seed is hashed in, not added: `--seed 2` plays other deals than
/// `--seed 1`, not the same ones moved up by one.
pub fn first_seed(seed: u64, pool: &CardPool, opponent: &DeckIn) -> u64 {
    let cards: Vec<String> = counts(pool, &opponent.main).iter().map(|((name, _), n)| format!("{n} {name}")).collect();
    let h = Sha256::digest(format!("compare seed {seed}\n{}", cards.join("\n")).as_bytes());
    // 47 bits: exact in JSON, and no run of seeds comes near another.
    u64::from_be_bytes([0, 0, h[0], h[1], h[2], h[3], h[4], h[5]]) >> 1
}

/// A deck with its cards by name: how an opponent is laid out, and the
/// form a list's sideboard plan is worked out from, so that the order of a
/// file's lines can't reach a plan either.
fn by_name(pool: &CardPool, d: &DeckIn) -> DeckIn {
    d.laid_out(pool, align(pool, &[d.main.as_slice()]).remove(0))
}

/// Two-sided 95% point of Student's t.
fn t95(df: usize) -> f64 {
    const T: [f64; 30] = [
        12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160, 2.145, 2.131, 2.120, 2.110, 2.101, 2.093, 2.086, 2.080, 2.074,
        2.069, 2.064, 2.060, 2.056, 2.052, 2.048, 2.045, 2.042,
    ];
    match df {
        0 => f64::INFINITY,
        1..=30 => T[df - 1],
        // Within 0.003 of the tables from here on.
        _ => 1.96 + 2.4 / df as f64,
    }
}

/// A variant against the base over the seed pairs both resolved.
#[derive(Clone, Debug, Serialize)]
pub struct Delta {
    /// Seed pairs used.
    pub pairs: u32,
    /// Mean of variant minus base, as a share (0.05 is five points).
    pub mean: f64,
    /// Standard error of the mean from the differences seed by seed.
    pub se: f64,
    /// 95% range (Student's t over the seed pairs).
    pub lo: f64,
    pub hi: f64,
    /// The standard error the same games would give without pairing.
    pub unpaired_se: f64,
    /// Share of seed pairs where both lists scored the same.
    pub same: f64,
}

impl Delta {
    /// How many times the games an unpaired comparison would need for the
    /// same precision. `None` when no seed pair differs.
    pub fn worth(&self) -> Option<f64> {
        (self.se > 0.0).then(|| (self.unpaired_se / self.se).powi(2))
    }
}

pub fn delta(base: &[Option<f64>], variant: &[Option<f64>]) -> Option<Delta> {
    let both: Vec<(f64, f64)> = base.iter().zip(variant).filter_map(|(b, v)| Some(((*b)?, (*v)?))).collect();
    let n = both.len() as f64;
    if both.len() < 2 {
        return None;
    }
    let var = |xs: &[f64]| {
        let m = xs.iter().sum::<f64>() / n;
        (m, xs.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (n - 1.0))
    };
    let d: Vec<f64> = both.iter().map(|(b, v)| v - b).collect();
    let (mean, vd) = var(&d);
    let (_, vb) = var(&both.iter().map(|p| p.0).collect::<Vec<_>>());
    let (_, vv) = var(&both.iter().map(|p| p.1).collect::<Vec<_>>());
    let se = (vd / n).sqrt();
    let t = t95(both.len() - 1);
    Some(Delta {
        pairs: both.len() as u32,
        mean,
        se,
        lo: mean - t * se,
        hi: mean + t * se,
        unpaired_se: ((vb + vv) / n).sqrt(),
        same: d.iter().filter(|x| **x == 0.0).count() as f64 / n,
    })
}

/// Share of game-1 deals in which two lists of a deck open on the same
/// seven cards, over the first `pairs` seed pairs.
fn same_opening(pool: &Arc<CardPool>, a: &[CardRef], b: &[CardRef], opp: &[CardRef], first: u64, pairs: u32, bo3: bool) -> f64 {
    let seven = |deck: &[CardRef], seat: usize, seed: u64| {
        let decks = if seat == 0 { vec![deck.to_vec(), opp.to_vec()] } else { vec![opp.to_vec(), deck.to_vec()] };
        let engine = Engine::new(pool.clone(), &GameConfig { decks, starting_life: 20, seed, logging: false, ..GameConfig::default() });
        let state = engine.state();
        let mut hand: Vec<String> = state.player(PlayerId(seat as u8)).hand.iter().map(|id| state.name_of(*id).to_string()).collect();
        hand.sort();
        hand
    };
    let (mut same, mut deals) = (0u32, 0u32);
    for i in 0..u64::from(pairs) {
        // A game-1 pair deals the list once in each seat. Both matches of a
        // pair deal game 1 the same way: the list in seat 0 on the game's
        // seed, whoever plays first.
        let seats: &[(usize, u64)] = if bo3 { &[(0, antikythera_match::game_seed(first + i, 1))] } else { &[(0, first + i), (1, first + i)] };
        for (seat, seed) in seats {
            same += u32::from(seven(a, *seat, *seed) == seven(b, *seat, *seed));
            deals += 1;
        }
    }
    f64::from(same) / f64::from(deals.max(1))
}

pub struct Options<'a> {
    pub bo3: bool,
    pub pairs: u32,
    pub seed: u64,
    pub pilot: &'a str,
    pub vs_pilot: &'a str,
    pub mode: Mode,
    pub core_outs: usize,
    pub library: &'a Library,
    pub trust: &'a Trust,
}

#[derive(Serialize)]
pub struct Report {
    pub tool: &'static str,
    pub version: &'static str,
    pub engine: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    /// Sideboarding mode (best of three), or none.
    pub board: &'static str,
    pub pairs: u32,
    pub seed: u64,
    pub pilot: String,
    pub vs_pilot: String,
    pub lists: Vec<ListMeta>,
    pub opponents: Vec<Versus>,
    /// Each variant against the base over all opponents, an opponent
    /// counting the same whatever its games. Empty with one opponent.
    pub overall: Vec<Overall>,
    pub caveats: Vec<String>,
    pub seconds: f64,
}

#[derive(Serialize)]
pub struct ListMeta {
    pub name: String,
    pub hash: String,
    /// Main-deck cards.
    pub slots: usize,
    /// Main-deck slots that differ from the base's.
    pub changed_slots: usize,
    /// Main-deck cards taken from and added to the base.
    pub swaps: String,
    /// Sideboard cards taken from and added to the base's.
    pub side_swaps: String,
    /// Cards the list adds or cuts that the card check has not verified
    /// (with `--trust`).
    pub unverified: Vec<String>,
    pub list: String,
    /// The list as it was played in game 1, a layout file: one card a line
    /// in library order (`--lists-out` writes it).
    pub layout: String,
}

#[derive(Serialize)]
pub struct Versus {
    pub opponent: String,
    pub hash: String,
    pub base_seed: u64,
    pub list: String,
    /// The opponent as it was played in game 1 (a layout file).
    pub layout: String,
    pub lists: Vec<ListResult>,
    /// What the single studies say that the lines above don't.
    pub notes: Vec<String>,
}

#[derive(Serialize)]
pub struct ListResult {
    pub name: String,
    pub study: String,
    pub digest: String,
    pub replay_check: String,
    pub win_rate: Interval,
    pub unresolved: u32,
    /// Against the base. `None` for the base itself.
    pub delta: Option<Delta>,
    /// Games an unpaired comparison would need, as a multiple of these.
    pub pairing_worth: Option<f64>,
    /// Share of deals that open on the same seven cards as the base's.
    pub same_opening: Option<f64>,
    /// What the list does after game 1 (best of three).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sideboards: Option<String>,
    /// What the opponent does against this list after game 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opponent_sideboards: Option<String>,
    /// The list's score in each seed pair (the mean of its two games or
    /// matches; null without a result), in seed order.
    pub scores: Vec<Option<f64>>,
}

#[derive(Serialize)]
pub struct Overall {
    pub name: String,
    pub mean: f64,
    pub se: f64,
    pub lo: f64,
    pub hi: f64,
}

/// Lay the mains of one configuration out across plans (the first is the
/// base's).
fn align_plans(pool: &CardPool, plans: &mut [Plan]) {
    for on_play in [true, false] {
        let mains: Vec<Vec<CardRef>> = plans.iter().map(|p| p.for_side(on_play).deck.main.clone()).collect();
        let laid = align(pool, &mains.iter().map(Vec::as_slice).collect::<Vec<_>>());
        for (p, main) in plans.iter_mut().zip(laid) {
            if on_play { p.play.deck.main = main } else { p.draw.deck.main = main }
        }
    }
}

/// What can't be compared, said before anything is played or printed.
pub fn check(pool: &CardPool, lists: &[DeckIn], opponents: &[DeckIn], seed: u64, pairs: u32) -> Result<(), String> {
    let base = lists.first().ok_or("compare: no lists")?;
    if pairs < 2 {
        return Err("compare needs at least 2 seed pairs: a difference has no range from fewer".to_string());
    }
    // Opponents on the same seeds would play the same deals, and the row
    // over all opponents would count them as separate evidence.
    let firsts: Vec<u64> = opponents.iter().map(|opp| first_seed(seed, pool, opp)).collect();
    for (i, a) in opponents.iter().enumerate() {
        if let Some(j) = (0..i).find(|j| firsts[*j].abs_diff(firsts[i]) < u64::from(pairs)) {
            return Err(format!(
                "{} and {} would play on the same seeds (seeds come from an opponent's main deck): leave one out, or run it on its own",
                opponents[j].name, a.name
            ));
        }
    }
    // Results and written lists go by name.
    let mut names: Vec<&str> = lists.iter().chain(opponents).map(|d| d.name.as_str()).collect();
    names.sort_unstable();
    if let Some(w) = names.windows(2).find(|w| w[0] == w[1]) {
        return Err(format!("two of the lists and opponents are named {}: give each file a name of its own", w[0]));
    }
    for l in &lists[1..] {
        if l.main.len() != base.main.len() {
            return Err(format!(
                "{} has {} main-deck cards and {} has {}: lists of different sizes can't share a shuffle",
                l.name,
                l.main.len(),
                base.name,
                base.main.len()
            ));
        }
    }
    Ok(())
}

/// The lists laid out slot by slot, and what each changes. `lists[0]` is
/// the base.
pub fn lay(pool: &CardPool, lists: &[DeckIn], trust: &Trust) -> Result<(Vec<DeckIn>, Vec<ListMeta>), String> {
    check(pool, lists, &[], 0, 2)?;
    let base = &lists[0];
    let mains = align(pool, &lists.iter().map(|l| l.main.as_slice()).collect::<Vec<_>>());
    let laid: Vec<DeckIn> = lists.iter().zip(mains).map(|(l, main)| l.laid_out(pool, main)).collect();
    let metas = lists
        .iter()
        .zip(&laid)
        .map(|(l, d)| {
            let moved = |a: &[CardRef], b: &[CardRef]| -> Vec<String> {
                let (x, y) = (counts(pool, a), counts(pool, b));
                x.keys().chain(y.keys()).filter(|k| x.get(*k) != y.get(*k)).map(|k| k.0.clone()).collect()
            };
            let mut touched = moved(&base.main, &l.main);
            touched.extend(moved(&base.md.sideboard, &l.md.sideboard));
            touched.sort();
            touched.dedup();
            ListMeta {
                name: l.name.clone(),
                hash: l.hash.clone(),
                slots: d.main.len(),
                changed_slots: changed(&laid[0].main, &d.main),
                swaps: swaps(pool, &base.main, &l.main),
                side_swaps: swaps(pool, &base.md.sideboard, &l.md.sideboard),
                unverified: if trust.is_empty() { Vec::new() } else { trust.below_verified(&touched).into_iter().map(|c| c.name).collect() },
                list: l.text.clone(),
                layout: d.layout_text(pool),
            }
        })
        .collect();
    Ok((laid, metas))
}

/// A sideboard plan by its cards: the summary of a study counts them, and
/// two plans of the same size are not the same plan.
fn plan_text(p: &Plan) -> String {
    let cards = |c: &board::Config| {
        let part = |sign: char, cs: &[(String, u32)]| cs.iter().map(|(name, n)| format!("{sign}{n} {name}")).collect::<Vec<_>>();
        let all = [part('+', &c.ins), part('-', &c.outs)].concat();
        if all.is_empty() { "no changes".to_string() } else { all.join(", ") }
    };
    let label = |c: &board::Config| match (p.source, &p.guide) {
        ("guide", Some(g)) => format!("guide {}, {}", g.deck, c.branch),
        _ => c.branch.clone(),
    };
    let (play, draw) = (cards(&p.play), cards(&p.draw));
    if p.source == "none" {
        "no sideboarding".to_string()
    } else if play == draw && p.play.branch == p.draw.branch {
        format!("{}: {play}", label(&p.play))
    } else {
        format!("on the play {}: {play}; on the draw {}: {draw}", label(&p.play), label(&p.draw))
    }
}

/// What the studies of one opponent say beyond the lines `describe` prints,
/// each said once with the lists it holds for.
fn notes(studies: &[Study], names: &[&str]) -> Vec<String> {
    let mut by_text: Vec<(String, Vec<&str>)> = Vec::new();
    for (s, name) in studies.iter().zip(names) {
        for c in &s.caveats {
            // Said by the report itself, or by the lines of each list.
            if c == study::PILOT_CAVEAT
                || c.starts_with("Game 1 only")
                || c.starts_with("Sideboarding: ")
                || c.starts_with("No card-correctness results loaded")
                || c.contains("ended without a result")
            {
                continue;
            }
            match by_text.iter_mut().find(|(t, _)| t == c) {
                Some((_, who)) => who.push(name),
                None => by_text.push((c.clone(), vec![name])),
            }
        }
    }
    by_text.into_iter().map(|(c, who)| if who.len() == studies.len() { c } else { format!("{}: {c}", who.join(", ")) }).collect()
}

/// Play every list against every opponent on the same seeds. `lists[0]` is
/// the base. `each` is called with every opponent's results as they come.
pub fn run(pool: &Arc<CardPool>, lists: &[DeckIn], opponents: &[DeckIn], o: &Options, mut each: impl FnMut(&Versus)) -> Result<Report, String> {
    let start = Instant::now();
    check(pool, lists, opponents, o.seed, o.pairs)?;
    let (laid, metas) = lay(pool, lists, o.trust)?;
    let firsts: Vec<u64> = opponents.iter().map(|opp| first_seed(o.seed, pool, opp)).collect();
    let names: Vec<&str> = lists.iter().map(|l| l.name.as_str()).collect();
    // Plans are worked out from each list by name, whatever the layout.
    let canon: Vec<DeckIn> = lists.iter().map(|l| by_name(pool, l)).collect();

    let mut versus = Vec::new();
    for (opp, first) in opponents.iter().zip(firsts) {
        let opp_laid = by_name(pool, opp);
        let studies: Vec<Study> = if o.bo3 {
            // Only the decks of the plans are laid out again, ours across
            // the lists and the opponent's across its answers to them.
            let mut ours: Vec<Plan> = canon.iter().map(|l| board::plan(pool, o.library, o.mode, o.core_outs, l, &opp_laid)).collect();
            let mut theirs: Vec<Plan> = canon.iter().map(|l| board::plan(pool, o.library, o.mode, o.core_outs, &opp_laid, l)).collect();
            align_plans(pool, &mut ours);
            align_plans(pool, &mut theirs);
            laid.par_iter()
                .zip(ours.par_iter().zip(&theirs))
                .map(|(d, (p, q))| {
                    let (a, b) = (Side { deck: d, pilot: o.pilot }, Side { deck: &opp_laid, pilot: o.vs_pilot });
                    crate::matches::run_matchup(pool, &a, &b, o.mode, [Some(p), Some(q)], first, o.pairs, o.trust)
                })
                .collect()
        } else {
            laid.par_iter()
                .map(|d| {
                    let (a, b) = (Side { deck: d, pilot: o.pilot }, Side { deck: &opp_laid, pilot: o.vs_pilot });
                    study::run_matchup(pool, &a, &b, first, o.pairs, o.trust)
                })
                .collect()
        };
        let results: Vec<ListResult> = studies
            .iter()
            .zip(&laid)
            .enumerate()
            .map(|(k, (s, d))| {
                let delta = (k > 0).then(|| delta(&studies[0].by_pair, &s.by_pair)).flatten();
                ListResult {
                    name: d.name.clone(),
                    study: s.id.clone(),
                    digest: s.digest.clone(),
                    replay_check: s.replay_check.clone(),
                    win_rate: s.win_rate,
                    unresolved: s.unresolved.total(),
                    pairing_worth: delta.as_ref().and_then(Delta::worth),
                    delta,
                    same_opening: (k > 0).then(|| same_opening(pool, &laid[0].main, &d.main, &opp_laid.main, first, o.pairs.min(500), o.bo3)),
                    sideboards: s.a.board.as_ref().map(|b| plan_text(&b.plan)),
                    opponent_sideboards: s.b.board.as_ref().map(|b| plan_text(&b.plan)),
                    scores: s.by_pair.clone(),
                }
            })
            .collect();
        let mut notes = notes(&studies, &names);
        // Where a plan isn't the team's guide as written, say so.
        for (s, n) in studies.iter().zip(&names) {
            for (who, d) in [(*n, &s.a), (opp.name.as_str(), &s.b)] {
                if let Some(note) = d.board.as_ref().and_then(|b| b.plan.note.as_ref()) {
                    let line = format!("{who}'s sideboard plan: {note}");
                    if !notes.contains(&line) {
                        notes.push(line);
                    }
                }
            }
        }
        // A variant's difference from the base is the cards only when both
        // sides of the table board the same way against both.
        let kind = |s: &Study| s.a.board.as_ref().map_or("none", |b| b.plan.source);
        if studies.iter().any(|s| kind(s) != kind(&studies[0])) {
            let kinds: Vec<String> = studies.iter().zip(&names).map(|(s, n)| format!("{n} {}", kind(s))).collect();
            notes.push(format!(
                "The lists don't take their sideboard plans from the same kind of source ({}). A guide belongs to one registered 75; a list without one gets the default plan, and the difference includes that.",
                kinds.join(", ")
            ));
        }
        let other: Vec<&str> = results.iter().skip(1).filter(|l| l.opponent_sideboards != results[0].opponent_sideboards).map(|l| l.name.as_str()).collect();
        if !other.is_empty() {
            notes.push(format!(
                "{} sideboards differently against {} than against {}: their difference from it includes the opponent's change of plan.",
                opp.name,
                other.join(", "),
                names[0]
            ));
        }
        let v = Versus { opponent: opp.name.clone(), hash: opp.hash.clone(), base_seed: first, list: opp.text.clone(), layout: opp_laid.layout_text(pool), lists: results, notes };
        each(&v);
        versus.push(v);
    }

    let overall = if versus.len() > 1 {
        (1..lists.len())
            .filter_map(|k| {
                let ds: Vec<&Delta> = versus.iter().filter_map(|v| v.lists[k].delta.as_ref()).collect();
                (ds.len() == versus.len()).then(|| {
                    let n = ds.len() as f64;
                    let mean = ds.iter().map(|d| d.mean).sum::<f64>() / n;
                    let se = ds.iter().map(|d| d.se * d.se).sum::<f64>().sqrt() / n;
                    // The fewest pairs any opponent gave decide the width.
                    let t = t95(ds.iter().map(|d| d.pairs as usize).min().unwrap_or(1) - 1);
                    Overall { name: lists[k].name.clone(), mean, se, lo: mean - t * se, hi: mean + t * se }
                })
            })
            .collect()
    } else {
        Vec::new()
    };

    let mut caveats = vec![
        study::PILOT_CAVEAT.to_string(),
        "A difference is the card in this pilot's hands: a card the pilot plays badly loses here whatever it is worth. Look at `hillsim usage` for the changed cards before believing one.".to_string(),
    ];
    if lists.len() > 2 {
        caveats.push(format!(
            "{} variants were tried, so the best of them looks better than it is. Play the one you would pick again with another --seed (any other number gives other deals) before believing it.",
            lists.len() - 1
        ));
    }
    if !o.bo3 {
        caveats.push("Game 1 only: no sideboards and no match points.".to_string());
    }
    if o.trust.is_empty() {
        caveats.push("No card-correctness results loaded (--trust): whether the engine plays the swapped cards right is unchecked.".to_string());
    } else {
        let all: Vec<&str> = metas.iter().flat_map(|m| m.unverified.iter().map(String::as_str)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        if !all.is_empty() {
            caveats.push(format!("Not verified by the card check among the cards the lists differ in: {}.", all.join(", ")));
        }
    }
    Ok(Report {
        tool: "hillsim compare",
        version: env!("CARGO_PKG_VERSION"),
        engine: ENGINE_REV,
        label: "exploratory simulation",
        unit: if o.bo3 { "bo3" } else { "game1" },
        board: if o.bo3 { o.mode.label() } else { "none" },
        pairs: o.pairs,
        seed: o.seed,
        pilot: o.pilot.to_string(),
        vs_pilot: o.vs_pilot.to_string(),
        lists: metas,
        opponents: versus,
        overall,
        caveats,
        seconds: start.elapsed().as_secs_f64(),
    })
}

/// The header: what is compared and what each variant changes.
pub fn describe_lists(lists: &[ListMeta], o: &Options) -> String {
    let mut out = format!(
        "compare {} (base) with {} over {} seed pairs an opponent ({}), pilot {}{}",
        lists[0].name,
        if lists.len() == 2 { "1 variant".to_string() } else { format!("{} variants", lists.len() - 1) },
        o.pairs,
        if o.bo3 { "best of three" } else { "game 1" },
        o.pilot,
        if o.vs_pilot == o.pilot { String::new() } else { format!(" against {}", o.vs_pilot) }
    );
    for l in &lists[1..] {
        let main = if l.swaps.is_empty() { "the same main deck".to_string() } else { format!("{} ({} of {} slots differ)", l.swaps, l.changed_slots, l.slots) };
        // Game 1 never sees a sideboard.
        let side = if l.side_swaps.is_empty() || !o.bo3 { String::new() } else { format!("; sideboard {}", l.side_swaps) };
        let unchecked = if l.unverified.is_empty() { String::new() } else { format!("; not verified: {}", l.unverified.join(", ")) };
        out.push_str(&format!("\n  {}: {main}{side}{unchecked}", l.name));
    }
    out
}

/// One opponent's lines.
pub fn describe(v: &Versus, unit: &str) -> String {
    let what = if unit == "bo3" { "matches" } else { "games" };
    let width = v.lists.iter().map(|l| l.name.len()).max().unwrap_or(0);
    let mut out = format!("vs {} (seeds from {})", v.opponent, v.base_seed);
    for l in &v.lists {
        let rate = format!("{:<width$}  {:5.1}%", l.name, l.win_rate.p * 100.0);
        let more = match &l.delta {
            None if l.same_opening.is_none() => format!(" [{:.1}-{:.1}] of {} {what}", l.win_rate.lo * 100.0, l.win_rate.hi * 100.0, 2 * l.scores.iter().flatten().count()),
            None => "  no difference to give: too few seed pairs with a result".to_string(),
            // No pair differs: the lists played the same, which is no
            // measurement of a difference of nothing.
            Some(d) if d.se == 0.0 => format!(
                "  the same result as the base in all {} pairs{}",
                d.pairs,
                l.same_opening.map_or(String::new(), |s| format!("; same opening seven in {:.0}% of game-1 deals", s * 100.0)),
            ),
            Some(d) => format!(
                "  {:+.1} points [{:+.1}, {:+.1}] over {} pairs; same result in {:.0}% of them{}{}",
                d.mean * 100.0,
                d.lo * 100.0,
                d.hi * 100.0,
                d.pairs,
                d.same * 100.0,
                l.same_opening.map_or(String::new(), |s| format!(", same opening seven in {:.0}% of game-1 deals", s * 100.0)),
                l.pairing_worth.map_or(String::new(), |w| format!("; as precise as {w:.1} times the {what} unpaired")),
            ),
        };
        out.push_str(&format!("\n  {rate}{more}"));
        if l.unresolved > 0 {
            out.push_str(&format!("\n  {:<width$}  {} {what} without a result", "", l.unresolved));
        }
        if !l.replay_check.starts_with("ok") {
            out.push_str(&format!("\n  {:<width$}  {}", "", l.replay_check));
        }
        if let Some(s) = &l.sideboards {
            out.push_str(&format!("\n  {:<width$}  sideboards: {s}", ""));
        }
        if l.opponent_sideboards != v.lists[0].opponent_sideboards
            && let Some(s) = &l.opponent_sideboards
        {
            out.push_str(&format!("\n  {:<width$}  {} against it: {s}", "", v.opponent));
        }
    }
    if let Some(s) = &v.lists[0].opponent_sideboards {
        out.push_str(&format!("\n  {} sideboards against {}: {s}", v.opponent, v.lists[0].name));
    }
    for n in &v.notes {
        out.push_str(&format!("\n  note: {n}"));
    }
    out
}

pub fn describe_overall(r: &Report) -> String {
    if r.overall.is_empty() {
        return String::new();
    }
    let width = r.overall.iter().map(|l| l.name.len()).max().unwrap_or(0);
    let mut out = format!("all {} opponents, each counting the same", r.opponents.len());
    for l in &r.overall {
        out.push_str(&format!("\n  {:<width$}  {:+.1} points [{:+.1}, {:+.1}]", l.name, l.mean * 100.0, l.lo * 100.0, l.hi * 100.0));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DECKS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../harness/decks/meta-2026-12-14");

    /// A list of the meta folder without its comment lines.
    fn text(name: &str) -> String {
        let all = std::fs::read_to_string(format!("{DECKS}/{name}.txt")).unwrap();
        all.lines().filter(|l| !l.starts_with('#')).collect::<Vec<_>>().join("\n")
    }

    fn deck(pool: &CardPool, name: &str, text: &str) -> DeckIn {
        study::deck_from_text(pool, name, text).unwrap()
    }

    /// The list with one main-deck card (of the first line that has more
    /// than one copy) taken out for a card of the sideboard's first line.
    fn one_swap(list: &str) -> String {
        let (main, side) = list.split_once("\n\n").expect("a list with a sideboard");
        let take = |line: &str| line.split_once(' ').map(|(n, name)| (n.parse::<u32>().unwrap(), name.to_string())).unwrap();
        let mut lines: Vec<String> = main.lines().map(str::to_string).collect();
        let i = lines.iter().position(|l| take(l).0 > 1).unwrap();
        let (n, name) = take(&lines[i]);
        lines[i] = format!("{} {name}", n - 1);
        let side_line = side.lines().find(|l| l.chars().next().is_some_and(|c| c.is_ascii_digit())).unwrap();
        lines.push(format!("1 {}", take(side_line).1));
        format!("{}\n\n{side}", lines.join("\n"))
    }

    /// The same list with the lines of its main deck and of its sideboard
    /// in the opposite order.
    fn reversed(list: &str) -> String {
        let (main, side) = list.split_once("\n\n").unwrap();
        let (head, cards): (Vec<&str>, Vec<&str>) = side.lines().partition(|l| !l.chars().next().is_some_and(|c| c.is_ascii_digit()));
        let back = |ls: Vec<&str>| ls.into_iter().rev().collect::<Vec<_>>().join("\n");
        format!("{}\n\n{}\n{}", back(main.lines().collect()), head.join("\n"), back(cards))
    }

    fn options<'a>(library: &'a Library, trust: &'a Trust, pairs: u32) -> Options<'a> {
        Options { bo3: false, pairs, seed: 3, pilot: "skilled-fast", vs_pilot: "skilled-fast", mode: Mode::None, core_outs: 0, library, trust }
    }

    #[test]
    fn a_list_keeps_what_it_shares_with_the_base_in_place() {
        let pool = antikythera_dsl::builtin_pool();
        let base = text("4c-control");
        let b = deck(&pool, "b", &base);
        let v = deck(&pool, "v", &one_swap(&base));
        let w = deck(&pool, "w", &one_swap(&one_swap(&base)));
        assert_ne!(b.hash, v.hash);

        let two = align(&pool, &[&b.main, &v.main]);
        assert_eq!(changed(&two[0], &two[1]), 1);
        assert_eq!(counts(&pool, &two[0]), counts(&pool, &b.main));
        assert_eq!(counts(&pool, &two[1]), counts(&pool, &v.main));
        // As written, the lists differ wherever the cut moved a card up.
        assert!(changed(&b.main, &v.main) > 20, "{}", changed(&b.main, &v.main));

        // Which list is the base makes no difference with two.
        let swapped = align(&pool, &[&v.main, &b.main]);
        assert_eq!((&two[0], &two[1]), (&swapped[1], &swapped[0]));

        // Nor does the order a list is written in.
        let r = deck(&pool, "r", &reversed(&base));
        assert_ne!(r.main, b.main);
        assert_eq!(align(&pool, &[&r.main, &v.main]), two);

        // With three, each still differs from the base only where its cards do.
        let three = align(&pool, &[&b.main, &v.main, &w.main]);
        assert_eq!(changed(&three[0], &three[1]), 1);
        assert_eq!(changed(&three[0], &three[2]), 2);
        assert_eq!(counts(&pool, &three[2]), counts(&pool, &w.main));

        // Lists of another size (a plan that brings in more than it takes
        // out) are lined up with each other.
        let more = |d: &DeckIn| d.main.iter().copied().chain(std::iter::once(d.md.sideboard[0])).collect::<Vec<_>>();
        let (bigger, bigger_v) = (more(&b), more(&v));
        let mixed = align(&pool, &[&b.main, &bigger, &v.main, &bigger_v]);
        assert_eq!((mixed[0].len(), mixed[1].len()), (60, 61));
        assert_eq!(changed(&mixed[0], &mixed[2]), 1);
        assert_eq!(changed(&mixed[1], &mixed[3]), 1);
        assert_eq!(counts(&pool, &mixed[3]), counts(&pool, &bigger_v));
    }

    #[test]
    fn differences_are_taken_seed_by_seed() {
        let s = |xs: &[f64]| xs.iter().map(|x| Some(*x)).collect::<Vec<_>>();
        // The variant is half a point better in one pair of four.
        let d = delta(&s(&[0.0, 0.5, 1.0, 0.5]), &s(&[0.0, 1.0, 1.0, 0.5])).unwrap();
        assert!((d.mean - 0.125).abs() < 1e-12, "{d:?}");
        assert!((d.se - 0.125).abs() < 1e-12, "{d:?}");
        assert!((d.same - 0.75).abs() < 1e-12);
        assert!(d.unpaired_se > 2.0 * d.se, "{d:?}");
        // A pair either list has no result in is left out of both.
        let mut b = s(&[0.0, 0.5, 1.0, 0.5, 1.0]);
        b[4] = None;
        let e = delta(&b, &s(&[0.0, 1.0, 1.0, 0.5, 0.0])).unwrap();
        assert_eq!(e.pairs, 4);
        assert!((e.mean - d.mean).abs() < 1e-12);
        // Equal lists: nothing to divide by.
        let z = delta(&s(&[0.0, 1.0, 0.5]), &s(&[0.0, 1.0, 0.5])).unwrap();
        assert!(z.mean == 0.0 && z.se == 0.0 && z.worth().is_none());
        // Four pairs have three degrees of freedom: the range is 3.182
        // standard errors each way, not 1.96.
        assert!((d.hi - d.mean - 3.182 * d.se).abs() < 1e-12, "{d:?}");
        assert!((t95(399) - 1.966).abs() < 0.001 && (t95(60) - 2.000).abs() < 0.003 && t95(100_000) < 1.9601);
        // One pair is no measurement.
        assert!(delta(&s(&[0.5]), &s(&[1.0])).is_none());
    }

    /// The same cards under another name and in another order play the
    /// same games, on any number of threads; and the base and a variant
    /// trade places with the sign of the difference.
    #[test]
    fn names_order_threads_and_roles_change_nothing() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let (library, trust) = (Library::load(&[]).unwrap(), Trust::default());
        let pairs = if cfg!(debug_assertions) { 4 } else { 24 };
        let o = options(&library, &trust, pairs);
        let base = text("4c-control");
        let opp = [deck(&pool, "green", &text("mono-green-landfall"))];
        let b = deck(&pool, "base", &base);
        let v = deck(&pool, "variant", &one_swap(&base));

        let first = run(&pool, &[b.clone(), v.clone()], &opp, &o, |_| {}).unwrap();
        let (fb, fv) = (&first.opponents[0].lists[0], &first.opponents[0].lists[1]);
        assert!(fb.replay_check.starts_with("ok") && fv.replay_check.starts_with("ok"));
        assert_eq!(first.lists[1].changed_slots, 1);
        // What a person reads.
        let head = describe_lists(&first.lists, &o);
        assert!(head.contains("base (base) with 1 variant") && head.contains("variant: -1 Consult the Star Charts, +1 Beza, the Bounding Spring (1 of 60 slots differ)"), "{head}");
        let lines = describe(&first.opponents[0], "game1");
        assert!(lines.starts_with("vs green (seeds from ") && lines.contains(&format!("of {} games", 2 * pairs)), "{lines}");
        assert!(lines.contains(" points [") || lines.contains("the same result as the base in all"), "{lines}");
        assert!(first.caveats.iter().any(|c| c.contains("--trust")), "{:?}", first.caveats);
        // One slot of sixty: about seven deals in eight open on the same
        // seven (1 - 7/60). The report's share is over this run's own
        // deals, too few to hold it to that (three of eight on these seeds
        // in a debug build), so the claim is checked on 300 deals of the
        // same seeds, and the report on being the count for its own deals.
        let (laid, _) = lay(&pool, &[b.clone(), v.clone()], o.trust).unwrap();
        let green = by_name(&pool, &opp[0]);
        let share = |pairs: u32| same_opening(&pool, &laid[0].main, &laid[1].main, &green.main, first.opponents[0].base_seed, pairs, false);
        assert!(share(150) > 0.8, "{}", share(150));
        assert_eq!(fv.same_opening, Some(share(pairs)));

        // Renamed and reordered lists, a renamed and reordered opponent.
        let renamed = [deck(&pool, "zz", &reversed(&base)), deck(&pool, "aa", &reversed(&one_swap(&base)))];
        let opp2 = [deck(&pool, "other-name", &reversed(&text("mono-green-landfall")))];
        let one_thread = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        let second = one_thread.install(|| run(&pool, &renamed, &opp2, &o, |_| {}).unwrap());
        let (sb, sv) = (&second.opponents[0].lists[0], &second.opponents[0].lists[1]);
        assert_eq!(first.opponents[0].base_seed, second.opponents[0].base_seed);
        assert_eq!((&fb.digest, &fv.digest), (&sb.digest, &sv.digest));
        assert_eq!((&fb.scores, &fv.scores), (&sb.scores, &sv.scores));
        assert_eq!((&fb.study, &fv.study), (&sb.study, &sv.study));

        // The variant as the base.
        let turned = run(&pool, &[v.clone(), b.clone()], &opp, &o, |_| {}).unwrap();
        let (tv, tb) = (&turned.opponents[0].lists[0], &turned.opponents[0].lists[1]);
        assert_eq!((&tb.digest, &tv.digest), (&fb.digest, &fv.digest));
        let (d, t) = (fv.delta.as_ref().unwrap(), tb.delta.as_ref().unwrap());
        assert!(d.mean == -t.mean && d.se == t.se, "{d:?} {t:?}");

        // A list against itself: no difference in any seed pair.
        let twin = run(&pool, &[b.clone(), deck(&pool, "twin", &reversed(&base))], &opp, &o, |_| {}).unwrap();
        let d = twin.opponents[0].lists[1].delta.as_ref().unwrap();
        assert!(d.mean == 0.0 && d.se == 0.0 && d.same == 1.0, "{d:?}");
        assert_eq!(twin.opponents[0].lists[1].same_opening, Some(1.0));
    }

    /// Best of three: the sideboarded decks are laid out too, and a list
    /// against itself plays the same matches.
    #[test]
    fn matches_pair_up_as_well() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let (library, trust) = (Library::load(&[]).unwrap(), Trust::default());
        let pairs = if cfg!(debug_assertions) { 2 } else { 8 };
        let o = Options { bo3: true, mode: Mode::Default, core_outs: board::DEFAULT_CORE_OUTS, ..options(&library, &trust, pairs) };
        let base = text("4c-control");
        let opp = [deck(&pool, "green", &text("mono-green-landfall"))];
        let lists = [deck(&pool, "base", &base), deck(&pool, "twin", &reversed(&base)), deck(&pool, "variant", &one_swap(&base))];
        let r = run(&pool, &lists, &opp, &o, |_| {}).unwrap();
        let ls = &r.opponents[0].lists;
        assert_eq!(r.unit, "bo3");
        assert_eq!((&ls[0].digest, &ls[0].study), (&ls[1].digest, &ls[1].study));
        assert_eq!(ls[1].delta.as_ref().map(|d| (d.mean, d.se)), Some((0.0, 0.0)));
        assert!(ls[2].delta.is_some() && ls[2].sideboards.is_some() && ls[2].opponent_sideboards.is_some());
        let lines = describe(&r.opponents[0], "bo3");
        assert!(lines.contains("sideboards: ") && lines.contains("green sideboards against base: "), "{lines}");

        // The decks after sideboarding are lined up like the main decks: a
        // variant's differ from the base's in the cards they differ in and
        // in no other slot.
        for (us, them) in [(true, false), (false, true)] {
            let mut plans: Vec<Plan> = lists
                .iter()
                .map(|l| if us { board::plan(&pool, &library, o.mode, o.core_outs, l, &opp[0]) } else { board::plan(&pool, &library, o.mode, o.core_outs, &opp[0], l) })
                .collect();
            let before = plans.clone();
            align_plans(&pool, &mut plans);
            for on_play in [true, false] {
                let main = |p: &Plan| p.for_side(on_play).deck.main.clone();
                for (p, q) in plans.iter().zip(&before) {
                    assert_eq!(counts(&pool, &main(p)), counts(&pool, &main(q)), "us {us} them {them}");
                }
                let (b, v) = (main(&plans[0]), main(&plans[2]));
                if b.len() == v.len() {
                    let (cb, cv) = (counts(&pool, &b), counts(&pool, &v));
                    let cards_apart: usize = cv.iter().map(|(k, n)| n.saturating_sub(cb.get(k).copied().unwrap_or(0))).sum();
                    assert_eq!(changed(&b, &v), cards_apart);
                }
                assert_eq!(main(&plans[0]), main(&plans[1]));
            }
        }
    }

    /// Two opponents play on seeds of their own and both count in the row
    /// over all of them; opponents that would share seeds are refused.
    #[test]
    fn opponents_have_seeds_of_their_own() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let (library, trust) = (Library::load(&[]).unwrap(), Trust::default());
        let pairs = if cfg!(debug_assertions) { 3 } else { 12 };
        let o = options(&library, &trust, pairs);
        let base = text("4c-control");
        let lists = [deck(&pool, "base", &base), deck(&pool, "variant", &one_swap(&base))];
        let green = text("mono-green-landfall");
        let opps = [deck(&pool, "green", &green), deck(&pool, "prowess", &text("izzet-prowess"))];
        let r = run(&pool, &lists, &opps, &o, |_| {}).unwrap();
        let (x, y) = (&r.opponents[0], &r.opponents[1]);
        assert!(x.base_seed.abs_diff(y.base_seed) > 1 << 20 && x.base_seed < 1 << 47 && y.base_seed < 1 << 47);
        // Each opponent's layout reads back as the deck that was played.
        assert_eq!(deck(&pool, "g", &x.layout).main, by_name(&pool, &opps[0]).main);
        match (&x.lists[1].delta, &y.lists[1].delta) {
            (Some(d), Some(e)) => {
                let all = &r.overall[0];
                assert_eq!(all.name, "variant");
                assert!((all.mean - (d.mean + e.mean) / 2.0).abs() < 1e-12);
                assert!((all.se - (d.se * d.se + e.se * e.se).sqrt() / 2.0).abs() < 1e-12);
                assert!(describe_overall(&r).starts_with("all 2 opponents"));
            }
            _ => assert!(r.overall.is_empty()),
        }

        // Another run seed is other deals, not these moved by one.
        let o2 = Options { seed: o.seed + 1, ..options(&library, &trust, pairs) };
        assert!(first_seed(o.seed, &pool, &opps[0]).abs_diff(first_seed(o2.seed, &pool, &opps[0])) > 1 << 20);

        // The same main deck under another name and with another sideboard
        // is the same opponent on the same seeds.
        let (main, side) = green.split_once("\n\n").unwrap();
        let fewer = side.lines().filter(|l| !l.starts_with('1')).collect::<Vec<_>>().join("\n");
        let again = [deck(&pool, "green", &green), deck(&pool, "green-again", &format!("{main}\n\n{fewer}"))];
        assert_ne!(again[0].hash, again[1].hash);
        let e = run(&pool, &lists, &again, &o, |_| {}).err().unwrap();
        assert!(e.contains("green and green-again would play on the same seeds"), "{e}");
    }

    #[test]
    fn lists_that_cannot_be_compared_are_refused() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let (library, trust) = (Library::load(&[]).unwrap(), Trust::default());
        let o = options(&library, &trust, 2);
        let base = text("4c-control");
        let opp = [deck(&pool, "green", &text("mono-green-landfall"))];
        let b = deck(&pool, "base", &base);
        // One card more in the main deck.
        let (main, side) = base.split_once("\n\n").unwrap();
        let bigger = deck(&pool, "bigger", &format!("{main}\n1 Island\n\n{side}"));
        let e = run(&pool, &[b.clone(), bigger], &opp, &o, |_| {}).err().unwrap();
        assert!(e.contains("different sizes"), "{e}");
        let e = run(&pool, &[b.clone(), deck(&pool, "base", &one_swap(&base))], &opp, &o, |_| {}).err().unwrap();
        assert!(e.contains("named base"), "{e}");
        // A difference needs two seed pairs.
        for pairs in [0, 1] {
            let e = run(&pool, &[b.clone(), deck(&pool, "v", &one_swap(&base))], &opp, &options(&library, &trust, pairs), |_| {}).err().unwrap();
            assert!(e.contains("at least 2 seed pairs"), "{e}");
        }
    }

    /// A list written by `--lists-out` reads back slot for slot and plays
    /// the games the comparison played, also where the copies of a card
    /// are apart (an ordinary list file can't say that).
    #[test]
    fn written_layouts_play_the_same_games() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let (library, trust) = (Library::load(&[]).unwrap(), Trust::default());
        let pairs = if cfg!(debug_assertions) { 3 } else { 12 };
        let o = options(&library, &trust, pairs);
        let base = text("4c-control");
        let lists = [deck(&pool, "base", &base), deck(&pool, "one", &one_swap(&base)), deck(&pool, "two", &one_swap(&one_swap(&base)))];
        let opp = [deck(&pool, "green", &text("mono-green-landfall"))];
        let r = run(&pool, &lists, &opp, &o, |_| {}).unwrap();
        let (laid, _) = lay(&pool, &lists, &trust).unwrap();
        let v = &r.opponents[0];
        let them = deck(&pool, "green", &v.layout);
        let mut apart = 0;
        for ((meta, d), played) in r.lists.iter().zip(&laid).zip(&v.lists) {
            assert!(meta.layout.starts_with(study::LAYOUT_MARK));
            let back = deck(&pool, &meta.name, &meta.layout);
            assert_eq!((&back.main, &back.md.main, &back.md.sideboard, &back.order, &back.hash), (&d.main, &d.md.main, &d.md.sideboard, &d.order, &d.hash), "{}", meta.name);
            // The same lines without the mark are an ordinary list: the
            // same cards, the copies of each card together.
            let plain = deck(&pool, &meta.name, &meta.layout.replace(study::LAYOUT_MARK, ""));
            assert_eq!(plain.hash, d.hash);
            apart += usize::from(plain.main != d.main);
            let again = study::run_matchup(&pool, &Side { deck: &back, pilot: o.pilot }, &Side { deck: &them, pilot: o.vs_pilot }, v.base_seed, pairs, &trust);
            assert_eq!((&again.digest, &again.id, &again.by_pair), (&played.digest, &played.study, &played.scores), "{}", meta.name);
        }
        assert!(apart >= 2, "the layouts should have copies of a card apart: {apart}");
    }

    /// The order of a list is part of what a study played.
    #[test]
    fn a_reordered_list_is_another_study() {
        let pool = antikythera_dsl::builtin_pool();
        let base = text("4c-control");
        let (a, b) = (deck(&pool, "x", &base), deck(&pool, "x", &reversed(&base)));
        let g = deck(&pool, "g", &text("mono-green-landfall"));
        assert_eq!(a.hash, b.hash);
        assert_ne!(a.order, b.order);
        let id = |d: &DeckIn| study::study_id(&pool, &Side { deck: d, pilot: "skilled" }, &Side { deck: &g, pilot: "skilled" }, 1, 10, "game1", "");
        assert_ne!(id(&a), id(&b));
        // Laid out, they are the same study again.
        let lay = |d: &DeckIn| d.laid_out(&pool, align(&pool, &[d.main.as_slice()]).remove(0));
        assert_eq!(id(&lay(&a)), id(&lay(&b)));
        // And a laid-out list written to a file reads back as it was.
        let back = deck(&pool, "x", &lay(&a).layout_text(&pool));
        assert_eq!((&back.main, &back.md.main, &back.order), (&lay(&a).main, &lay(&a).md.main, &lay(&a).order));
        assert_eq!(first_seed(1, &pool, &a), first_seed(1, &pool, &b));
        assert_ne!(first_seed(1, &pool, &a), first_seed(1, &pool, &g));
    }
}
