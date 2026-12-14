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
//! Seeds come from `--seed` and the opponent's cards, never from a file
//! name, and the layout never from the order of a file's lines.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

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
/// A list of another size than the base can't share its shuffle and is laid
/// out by name alone.
pub fn align(pool: &CardPool, lists: &[&[CardRef]]) -> Vec<Vec<CardRef>> {
    let Some(first) = lists.first() else { return Vec::new() };
    let n = first.len();
    let all: Vec<BTreeMap<Key, usize>> = lists.iter().map(|l| counts(pool, l)).collect();
    let mut common = all[0].clone();
    for (m, l) in all.iter().zip(lists).skip(1) {
        if l.len() == n {
            for (k, c) in &mut common {
                *c = (*c).min(m.get(k).copied().unwrap_or(0));
            }
        }
    }
    let rest: BTreeMap<Key, usize> = all[0].iter().map(|(k, c)| (k.clone(), c - common[k])).collect();
    let mut base = spread(&common);
    base.extend(spread(&rest));

    let mut out = Vec::with_capacity(lists.len());
    for (m, l) in all.iter().zip(lists) {
        if l.len() != n {
            out.push(spread(m));
            continue;
        }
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

/// The first seed against one opponent: the run's seed plus an offset from
/// the cards of the opponent's main deck. No name of a file and no order of
/// lines goes in, so a renamed or rewritten list plays the same games, and
/// each opponent has seeds of its own.
pub fn first_seed(seed: u64, pool: &CardPool, opponent: &DeckIn) -> u64 {
    let cards: Vec<String> = counts(pool, &opponent.main).iter().map(|((name, _), n)| format!("{n} {name}")).collect();
    let h = Sha256::digest(format!("compare\n{}", cards.join("\n")).as_bytes());
    // Below 2^48, like `run`'s pairing seeds.
    seed.wrapping_add(u64::from(u32::from_be_bytes([0, h[0], h[1], h[2]])) << 24)
}

/// A laid-out deck as a list file, one card a line in slot order: read
/// back, it plays the same games, so `trace` and `usage` can replay them.
pub fn list_text(pool: &CardPool, d: &DeckIn) -> String {
    let lines = |cs: &[CardRef]| cs.iter().map(|c| format!("1 {}\n", pool.get(*c).name)).collect::<String>();
    format!("{}\nsideboard\n{}", lines(&d.main), lines(&d.md.sideboard))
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
    Some(Delta {
        pairs: both.len() as u32,
        mean,
        se,
        lo: mean - 1.96 * se,
        hi: mean + 1.96 * se,
        unpaired_se: ((vb + vv) / n).sqrt(),
        same: d.iter().filter(|x| **x == 0.0).count() as f64 / n,
    })
}

/// Share of deals in which two lists of a deck open on the same seven
/// cards, over `pairs` seeds with the deck in each seat.
fn same_opening(pool: &Arc<CardPool>, a: &[CardRef], b: &[CardRef], opp: &[CardRef], first: u64, pairs: u32) -> f64 {
    let seven = |deck: &[CardRef], seat: usize, seed: u64| {
        let decks = if seat == 0 { vec![deck.to_vec(), opp.to_vec()] } else { vec![opp.to_vec(), deck.to_vec()] };
        let engine = Engine::new(pool.clone(), &GameConfig { decks, starting_life: 20, seed, logging: false, ..GameConfig::default() });
        let state = engine.state();
        let mut hand: Vec<String> = state.player(PlayerId(seat as u8)).hand.iter().map(|id| state.name_of(*id).to_string()).collect();
        hand.sort();
        hand
    };
    let mut same = 0u32;
    for i in 0..u64::from(pairs) {
        for seat in 0..2 {
            same += u32::from(seven(a, seat, first + i) == seven(b, seat, first + i));
        }
    }
    f64::from(same) / f64::from(2 * pairs.max(1))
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
    /// Every list and opponent as it was laid out (name, list file text),
    /// for `--lists-out`.
    #[serde(skip)]
    pub laid: Vec<(String, String)>,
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
    pub list: String,
}

#[derive(Serialize)]
pub struct Versus {
    pub opponent: String,
    pub hash: String,
    pub base_seed: u64,
    pub lists: Vec<ListResult>,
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

/// The lists laid out slot by slot, and what each changes. `lists[0]` is
/// the base.
pub fn lay(pool: &CardPool, lists: &[DeckIn]) -> Result<(Vec<DeckIn>, Vec<ListMeta>), String> {
    let base = lists.first().ok_or("compare: no lists")?;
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
    let mains = align(pool, &lists.iter().map(|l| l.main.as_slice()).collect::<Vec<_>>());
    let laid: Vec<DeckIn> = lists.iter().zip(mains).map(|(l, main)| l.laid_out(pool, main)).collect();
    let metas = lists
        .iter()
        .zip(&laid)
        .map(|(l, d)| ListMeta {
            name: l.name.clone(),
            hash: l.hash.clone(),
            slots: d.main.len(),
            changed_slots: changed(&laid[0].main, &d.main),
            swaps: swaps(pool, &base.main, &l.main),
            side_swaps: swaps(pool, &base.md.sideboard, &l.md.sideboard),
            list: l.text.clone(),
        })
        .collect();
    Ok((laid, metas))
}

/// Play every list against every opponent on the same seeds. `lists[0]` is
/// the base. `each` is called with every opponent's results as they come.
pub fn run(pool: &Arc<CardPool>, lists: &[DeckIn], opponents: &[DeckIn], o: &Options, mut each: impl FnMut(&Versus)) -> Result<Report, String> {
    let start = Instant::now();
    // Results and written lists go by name.
    let mut names: Vec<&str> = lists.iter().chain(opponents).map(|d| d.name.as_str()).collect();
    names.sort_unstable();
    if let Some(w) = names.windows(2).find(|w| w[0] == w[1]) {
        return Err(format!("two of the lists and opponents are named {}: give each file a name of its own", w[0]));
    }
    let (laid, metas) = lay(pool, lists)?;

    let mut versus = Vec::new();
    let mut written: Vec<(String, String)> = laid.iter().map(|d| (d.name.clone(), list_text(pool, d))).collect();
    for opp in opponents {
        let opp_laid = opp.laid_out(pool, align(pool, &[opp.main.as_slice()]).remove(0));
        written.push((opp_laid.name.clone(), list_text(pool, &opp_laid)));
        let first = first_seed(o.seed, pool, opp);
        let studies: Vec<Study> = if o.bo3 {
            // Plans come from the lists as written; only their decks are
            // laid out again, ours across the lists and the opponent's
            // across its answers to them.
            let mut ours: Vec<Plan> = lists.iter().map(|l| board::plan(pool, o.library, o.mode, o.core_outs, l, opp)).collect();
            let mut theirs: Vec<Plan> = lists.iter().map(|l| board::plan(pool, o.library, o.mode, o.core_outs, opp, l)).collect();
            align_plans(pool, &mut ours);
            align_plans(pool, &mut theirs);
            laid.iter()
                .zip(ours.iter().zip(&theirs))
                .map(|(d, (p, q))| {
                    let (a, b) = (Side { deck: d, pilot: o.pilot }, Side { deck: &opp_laid, pilot: o.vs_pilot });
                    crate::matches::run_matchup(pool, &a, &b, o.mode, [Some(p), Some(q)], first, o.pairs, o.trust)
                })
                .collect()
        } else {
            laid.iter()
                .map(|d| {
                    let (a, b) = (Side { deck: d, pilot: o.pilot }, Side { deck: &opp_laid, pilot: o.vs_pilot });
                    study::run_matchup(pool, &a, &b, first, o.pairs, o.trust)
                })
                .collect()
        };
        let results = studies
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
                    same_opening: (k > 0).then(|| same_opening(pool, &laid[0].main, &d.main, &opp_laid.main, first, o.pairs.min(500))),
                    sideboards: s.a.board.as_ref().map(|b| b.summary.clone()),
                    scores: s.by_pair.clone(),
                }
            })
            .collect();
        let v = Versus { opponent: opp.name.clone(), hash: opp.hash.clone(), base_seed: first, lists: results };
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
                    Overall { name: lists[k].name.clone(), mean, se, lo: mean - 1.96 * se, hi: mean + 1.96 * se }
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
            "{} variants were tried, so the best of them looks better than it is. Play the one you would pick again with another --seed before believing it.",
            lists.len() - 1
        ));
    }
    if !o.bo3 {
        caveats.push("Game 1 only: no sideboards and no match points.".to_string());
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
        laid: written,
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
        out.push_str(&format!("\n  {}: {main}{side}", l.name));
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
            Some(d) => format!(
                "  {:+.1} points [{:+.1}, {:+.1}] over {} pairs; same result in {:.0}% of them{}{}",
                d.mean * 100.0,
                d.lo * 100.0,
                d.hi * 100.0,
                d.pairs,
                d.same * 100.0,
                l.same_opening.map_or(String::new(), |s| format!(", same opening seven in {:.0}% of deals", s * 100.0)),
                l.pairing_worth.map_or(String::new(), |w| format!("; as precise as {w:.1} times the games unpaired")),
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

    fn reversed(list: &str) -> String {
        let (main, side) = list.split_once("\n\n").unwrap();
        format!("{}\n\n{side}", main.lines().rev().collect::<Vec<_>>().join("\n"))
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
        // One slot of sixty: most deals open on the same seven.
        assert!(fv.same_opening.unwrap() > 0.7, "{:?}", fv.same_opening);

        // Renamed and reordered lists, a renamed and reordered opponent.
        let renamed = [deck(&pool, "zz", &reversed(&base)), deck(&pool, "aa", &reversed(&one_swap(&base)))];
        let opp2 = [deck(&pool, "other-name", &reversed(&text("mono-green-landfall")))];
        let one_thread = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        let second = one_thread.install(|| run(&pool, &renamed, &opp2, &o, |_| {}).unwrap());
        let (sb, sv) = (&second.opponents[0].lists[0], &second.opponents[0].lists[1]);
        assert_eq!(first.opponents[0].base_seed, second.opponents[0].base_seed);
        assert_eq!((&fb.digest, &fv.digest), (&sb.digest, &sv.digest));
        assert_eq!((&fb.scores, &fv.scores), (&sb.scores, &sv.scores));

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
        assert_eq!(ls[0].digest, ls[1].digest);
        assert_eq!(ls[1].delta.as_ref().map(|d| (d.mean, d.se)), Some((0.0, 0.0)));
        assert!(ls[2].delta.is_some() && ls[2].sideboards.is_some());
    }

    #[test]
    fn lists_that_cannot_be_compared_are_refused() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let (library, trust) = (Library::load(&[]).unwrap(), Trust::default());
        let o = options(&library, &trust, 1);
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
        let id = |d: &DeckIn| study::study_id(&Side { deck: d, pilot: "skilled" }, &Side { deck: &g, pilot: "skilled" }, 1, 10, "game1", "");
        assert_ne!(id(&a), id(&b));
        // Laid out, they are the same study again.
        let lay = |d: &DeckIn| d.laid_out(&pool, align(&pool, &[d.main.as_slice()]).remove(0));
        assert_eq!(id(&lay(&a)), id(&lay(&b)));
        // And a laid-out list written to a file reads back as it was.
        let back = deck(&pool, "x", &list_text(&pool, &lay(&a)));
        assert_eq!((&back.main, &back.md.main, &back.order), (&lay(&a).main, &lay(&a).md.main, &lay(&a).order));
        assert_eq!(first_seed(1, &pool, &a), first_seed(1, &pool, &b));
        assert_ne!(first_seed(1, &pool, &a), first_seed(1, &pool, &g));
    }
}
