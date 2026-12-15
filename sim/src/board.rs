//! Sideboarding between games of a match.
//!
//! Each deck gets a plan per opponent: one post-board configuration for
//! when it is on the play and one for the draw. A plan comes from, in
//! order:
//!
//! 1. The newest frozen sideboard guide in the workspace for this exact
//!    75 (`--guides`, written by `npm run sim:guides`). The branch is the
//!    one for the opponent's archetype on that side, else the
//!    unknown-opponent branch. Branches with a condition ("saw Glissa")
//!    are skipped: the simulator can't tell, and the guide compiler
//!    guarantees a plain fallback.
//!
//! Whenever `--board guides` ends up with something other than the guide
//! as written (no guide file, no workspace version with this exact 75, no
//! frozen guide, an unusable guide, a side with no branch, conditional
//! branches skipped), the plan carries a note saying so. The note is part
//! of the plan's one-line summary, so it reaches stdout, the report JSON
//! (`note` and `summary`) and the workspace's Simulated grid.
//! 2. Otherwise a default plan (`default-v2`): each card is given a role
//!    from its Oracle text (creature removal, sweeper, counterspell scaled
//!    by what it can counter, discard, artifact and enchantment removal,
//!    graveyard hate, lifegain spells) and scored against the opponent's
//!    registered main deck.
//!    The best sideboard cards replace the weakest situational main-deck
//!    cards one for one while the gain is clear, eight swaps at most.
//!    Situational: an instant or sorcery with a role, or a noncreature
//!    permanent all of whose abilities have one. Threats and engines go
//!    out only for a larger gain, and only a few copies (`--core-outs`).
//!
//! A configuration is checked like the match crate checks it (the
//! registered 75, at least 60 in the main deck) and, for guides, the
//! sideboard cap of 15. A plan depends only on the two lists, the guide
//! and this code, so matches replay from their seeds.
//!
//! In a match the pilots sideboard before the play-or-draw choice (MTR
//! 2.2 allows that order). Since the pilots always choose to play, the
//! side is known: the loser of the last game will be on the play, and
//! after a drawn game whoever chose last chooses again.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use antikythera_core::card::{CardPool, CardRef, CardType};
use antikythera_match::{GameEntry, MatchDeck, check_sideboard};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::study::{DeckIn, sha_hex};

/// Most cards the default plan swaps.
const DEFAULT_MAX_SWAPS: usize = 8;
/// Smallest score gain for the default plan to swap out a situational card.
const DEFAULT_MIN_GAIN: f64 = 0.5;
/// Smallest score gain to swap out a threat or engine card: a sideboard
/// card has to be clearly better than the deck's own plan.
const DEFAULT_MIN_GAIN_CORE: f64 = 0.6;
/// Threat and engine copies the default plan takes out at most, unless
/// `--core-outs` says otherwise.
pub const DEFAULT_CORE_OUTS: usize = 4;
const MIN_MAIN: usize = 60;
const MAX_SIDE: usize = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Frozen guides where one fits, the default plan elsewhere.
    Guides,
    /// The default plan for every deck, guides ignored.
    Default,
    /// Nobody sideboards: post-board games are main-deck games.
    None,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "guides" => Some(Mode::Guides),
            "default" => Some(Mode::Default),
            "none" => Some(Mode::None),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Mode::Guides => "guides",
            Mode::Default => "default",
            Mode::None => "none",
        }
    }
}

// ---------- guide files ----------

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Entry {
    pub name: String,
    pub qty: u32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Branch {
    pub id: String,
    pub opponent: String,
    /// play, draw or either.
    pub side: String,
    #[serde(default)]
    pub condition: Option<String>,
    #[serde(default)]
    pub ins: Vec<Entry>,
    #[serde(default)]
    pub outs: Vec<Entry>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GuideIn {
    pub id: String,
    pub frozen: bool,
    #[serde(default)]
    pub updated_at: Option<String>,
    pub branches: Vec<Branch>,
}

/// One registered deck version, with its newest frozen guide if it has one.
#[derive(Clone, Debug, Deserialize)]
pub struct GuideDeck {
    /// The workspace's deck name, e.g. "Dimir Midrange".
    pub deck: String,
    #[serde(default)]
    pub version: Option<u32>,
    #[serde(default)]
    pub variant: Option<String>,
    pub main: Vec<Entry>,
    #[serde(default)]
    pub side: Vec<Entry>,
    #[serde(default)]
    pub guide: Option<GuideIn>,
}

#[derive(Debug, Deserialize)]
struct GuideFile {
    schema: u32,
    decks: Vec<GuideDeck>,
}

/// Every deck version from the guide files given, in file order.
#[derive(Default)]
pub struct Library {
    decks: Vec<GuideDeck>,
}

/// Card name as the lists compare it: the workspace's `cardKey` (accents
/// stripped, lowercase, curly apostrophes straight, spaces collapsed),
/// front face only.
pub fn norm_card(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    use unicode_normalization::char::is_combining_mark;
    let plain: String = name.nfd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase().replace(['\u{2019}', '\u{2018}'], "'");
    let front = FACES.split(&plain).next().unwrap_or(&plain).to_string();
    front.split_whitespace().collect::<Vec<_>>().join(" ")
}

static FACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*/{2,3}\s*").expect("static regex"));

/// Archetype name as branches compare it: letters and digits only.
fn norm_name(name: &str) -> String {
    name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

type Counts = BTreeMap<String, u32>;

fn counts_of_entries(es: &[Entry]) -> Counts {
    let mut m = Counts::new();
    for e in es {
        *m.entry(norm_card(&e.name)).or_default() += e.qty;
    }
    m.retain(|_, n| *n > 0);
    m
}

fn counts_of_cards(cards: &[CardRef], pool: &CardPool) -> Counts {
    let mut m = Counts::new();
    for c in cards {
        *m.entry(norm_card(&pool.get(*c).name)).or_default() += 1;
    }
    m
}

impl Library {
    pub fn is_empty(&self) -> bool {
        self.decks.is_empty()
    }

    /// The registered version closest to this 75, for a note when none
    /// matches exactly: its name and the cards that differ.
    fn nearest(&self, deck: &DeckIn, pool: &CardPool) -> Option<(&GuideDeck, u32, String)> {
        let main = counts_of_cards(&deck.md.main, pool);
        let side = counts_of_cards(&deck.md.sideboard, pool);
        let diff = |ours: &Counts, theirs: &Counts| -> (u32, Vec<String>) {
            let mut n = 0;
            let mut parts = Vec::new();
            for k in ours.keys().chain(theirs.keys().filter(|k| !ours.contains_key(*k))) {
                let (a, b) = (ours.get(k).copied().unwrap_or(0), theirs.get(k).copied().unwrap_or(0));
                if a != b {
                    n += a.abs_diff(b);
                    parts.push(format!("{}{} {k}", if a > b { "+" } else { "-" }, a.abs_diff(b)));
                }
            }
            (n, parts)
        };
        self.decks
            .iter()
            .map(|d| {
                let (nm, pm) = diff(&main, &counts_of_entries(&d.main));
                let (ns, ps) = diff(&side, &counts_of_entries(&d.side));
                let mut text = Vec::new();
                if !pm.is_empty() {
                    text.push(format!("main {}", pm.join(", ")));
                }
                if !ps.is_empty() {
                    text.push(format!("sideboard {}", ps.join(", ")));
                }
                (d, nm + ns, text.join("; "))
            })
            .min_by_key(|(_, n, _)| *n)
    }

    pub fn load(paths: &[std::path::PathBuf]) -> Result<Library, String> {
        let mut decks = Vec::new();
        for p in paths {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
            let f: GuideFile = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
            if f.schema != 1 {
                return Err(format!("{}: guide file schema {} (this hillsim reads 1)", p.display(), f.schema));
            }
            decks.extend(f.decks);
        }
        Ok(Library { decks })
    }


    /// The registered version with exactly this 75. Several can match (the
    /// same list in two decks, or a variant made main): prefer the one with
    /// the most recently frozen guide, then the last in the file.
    pub fn find(&self, deck: &DeckIn, pool: &CardPool) -> Option<&GuideDeck> {
        let main = counts_of_cards(&deck.md.main, pool);
        let side = counts_of_cards(&deck.md.sideboard, pool);
        let hits: Vec<&GuideDeck> = self
            .decks
            .iter()
            .filter(|d| counts_of_entries(&d.main) == main && counts_of_entries(&d.side) == side)
            .collect();
        let frozen = |d: &&&GuideDeck| d.guide.as_ref().is_some_and(|g| g.frozen);
        // max_by_key keeps the last of equals, so file order breaks ties.
        hits.iter()
            .filter(frozen)
            .max_by_key(|d| d.guide.as_ref().and_then(|g| g.updated_at.clone()).unwrap_or_default())
            .or(hits.last())
            .copied()
    }
}

// ---------- plans ----------

/// One post-board configuration.
#[derive(Clone, Debug, Serialize)]
pub struct Config {
    /// What it came from: a guide branch ("vs Dimir Midrange on the play",
    /// "Unknown opponent"), the default plan's name, or "main deck".
    pub branch: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_id: Option<String>,
    pub ins: Vec<(String, u32)>,
    pub outs: Vec<(String, u32)>,
    /// Card counts as played.
    pub main: u32,
    pub side: u32,
    #[serde(skip)]
    pub deck: MatchDeck,
}

#[derive(Clone, Debug, Serialize)]
pub struct GuideRef {
    pub deck: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// A deck's sideboarding against one opponent.
#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    /// guide, default or none.
    pub source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guide: Option<GuideRef>,
    /// The opponent as the plan saw it.
    pub opponent: String,
    pub play: Config,
    pub draw: Config,
    /// Where the plan differs from the team's guide as written, with
    /// `--board guides`: why no guide was used, or what of it was skipped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Hash of the source and both configurations; part of the study id.
    pub hash: String,
}

impl Plan {
    pub fn for_side(&self, on_play: bool) -> &Config {
        if on_play { &self.play } else { &self.draw }
    }
    /// One line for people: what this deck does after game 1, and the
    /// note when the plan isn't the guide as written.
    pub fn summary(&self) -> String {
        match &self.note {
            Some(n) => format!("{} (note: {n})", self.plan_line()),
            None => self.plan_line(),
        }
    }

    fn plan_line(&self) -> String {
        let swaps = |c: &Config| c.ins.iter().map(|(_, n)| n).sum::<u32>();
        match self.source {
            "none" => "no sideboarding".into(),
            "guide" => {
                let g = self.guide.as_ref().expect("guide plan has a guide");
                let v = g.version.map_or(String::new(), |v| format!(" v{v}"));
                let var = g.variant.as_ref().map_or(String::new(), |x| format!(" ({x})"));
                if self.play.branch == self.draw.branch {
                    format!("guide {}{v}{var}: {}, {} in", g.deck, self.play.branch, swaps(&self.play))
                } else {
                    format!(
                        "guide {}{v}{var}: {}, {} in; {}, {} in",
                        g.deck,
                        self.play.branch,
                        swaps(&self.play),
                        self.draw.branch,
                        swaps(&self.draw)
                    )
                }
            }
            _ => format!("default plan: {} in on the play, {} on the draw", swaps(&self.play), swaps(&self.draw)),
        }
    }
}

fn main_config(reg: &MatchDeck, label: &str) -> Config {
    Config {
        branch: label.into(),
        branch_id: None,
        ins: vec![],
        outs: vec![],
        main: reg.main.len() as u32,
        side: reg.sideboard.len() as u32,
        deck: reg.clone(),
    }
}

/// Apply swaps by name to the registered deck. Errors if a card isn't
/// there in that number or the result isn't legal.
fn materialize(reg: &MatchDeck, pool: &CardPool, ins: &[(String, u32)], outs: &[(String, u32)], label: String, id: Option<String>, cap_side: bool) -> Result<Config, String> {
    let mut main = reg.main.clone();
    let mut side = reg.sideboard.clone();
    let take = |from: &mut Vec<CardRef>, to: &mut Vec<CardRef>, name: &str, n: u32, what: &str| -> Result<(), String> {
        let key = norm_card(name);
        for _ in 0..n {
            let i = from.iter().position(|c| norm_card(&pool.get(*c).name) == key).ok_or_else(|| format!(": {what} {n} {name}, which isn't there"))?;
            to.push(from.remove(i));
        }
        Ok(())
    };
    for (name, n) in outs {
        take(&mut main, &mut side, name, *n, "takes out").map_err(|e| format!("{label}{e}"))?;
    }
    for (name, n) in ins {
        take(&mut side, &mut main, name, *n, "brings in").map_err(|e| format!("{label}{e}"))?;
    }
    let deck = MatchDeck { name: reg.name.clone(), main, sideboard: side };
    check_sideboard(reg, &deck, MIN_MAIN)?;
    if cap_side && deck.sideboard.len() > MAX_SIDE {
        return Err(format!("{label}: leaves {} cards in the sideboard", deck.sideboard.len()));
    }
    Ok(Config {
        branch: label,
        branch_id: id,
        ins: ins.to_vec(),
        outs: outs.to_vec(),
        main: deck.main.len() as u32,
        side: deck.sideboard.len() as u32,
        deck,
    })
}

fn entries(es: &[Entry]) -> Vec<(String, u32)> {
    es.iter().filter(|e| e.qty > 0).map(|e| (e.name.clone(), e.qty)).collect()
}

fn branch_label(b: &Branch) -> String {
    let who = if norm_name(&b.opponent) == "unknown" { "Unknown opponent".to_string() } else { format!("vs {}", b.opponent.trim()) };
    match b.side.as_str() {
        "play" | "draw" => format!("{who} on the {}", b.side),
        _ => who,
    }
}

/// The branch for this opponent and side: named first, then unknown.
fn pick_branch<'g>(g: &'g GuideIn, opp_names: &[String], on_play: bool) -> Option<&'g Branch> {
    let side = if on_play { "play" } else { "draw" };
    let plain = |b: &&Branch| b.condition.as_deref().is_none_or(|c| c.trim().is_empty());
    let for_opp = |names: &[String]| {
        let fits: Vec<&Branch> = g.branches.iter().filter(plain).filter(|b| names.contains(&norm_name(&b.opponent))).collect();
        fits.iter().find(|b| b.side == side).or_else(|| fits.iter().find(|b| b.side == "either")).copied()
    };
    for_opp(opp_names).or_else(|| for_opp(&["unknown".to_string()]))
}

/// A registered version as people name it: "Dimir Midrange v3 (Duress)".
fn version_name(d: &GuideDeck) -> String {
    let v = d.version.map_or(String::new(), |v| format!(" v{v}"));
    let var = d.variant.as_ref().map_or(String::new(), |x| format!(" ({x})"));
    format!("{}{v}{var}", d.deck)
}

/// Versions further than this from a list aren't named as the closest.
const NEAREST_MAX: u32 = 10;

/// Conditional branches that would otherwise apply to this opponent: the
/// simulator can't tell whether the condition held, so they are skipped.
/// Unknown-opponent ones count only when no plain branch names the
/// opponent.
fn skipped_conditions(g: &GuideIn, opp_names: &[String]) -> Vec<String> {
    let conditional = |b: &Branch| b.condition.as_deref().is_some_and(|c| !c.trim().is_empty());
    let named = |b: &Branch| opp_names.contains(&norm_name(&b.opponent));
    let unknown_applies = !g.branches.iter().any(|b| !conditional(b) && named(b));
    g.branches
        .iter()
        .filter(|b| conditional(b))
        .filter(|b| named(b) || (unknown_applies && norm_name(&b.opponent) == "unknown"))
        .map(|b| format!("{} if {}", branch_label(b), b.condition.as_deref().unwrap_or("").trim()))
        .collect()
}

/// Plan for `me` against `opp`. With `Mode::Guides`, an opponent name
/// that matches branches under both its file name and its workspace deck
/// name uses the file name's.
/// `core_outs` caps the threat and engine copies the default plan takes out.
pub fn plan(pool: &CardPool, lib: &Library, mode: Mode, core_outs: usize, me: &DeckIn, opp: &DeckIn) -> Plan {
    let reg = &me.md;
    let opp_ws = lib.find(opp, pool);
    let opponent = opp_ws.map_or_else(|| opp.name.clone(), |d| d.deck.clone());
    let finish = |source: &'static str, guide: Option<GuideRef>, play: Config, draw: Config, notes: Vec<String>| {
        let key = |c: &Config| {
            let mut m = counts_of_cards(&c.deck.main, pool).into_iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>();
            m.sort();
            format!("{}|{}", c.branch, m.join(";"))
        };
        let hash = sha_hex(&format!("{source} {} play {} draw {}", guide.as_ref().map_or("", |g| g.id.as_str()), key(&play), key(&draw)))[..12].to_string();
        let note = (!notes.is_empty()).then(|| notes.join("; "));
        Plan { source, guide, opponent: opponent.clone(), play, draw, note, hash }
    };
    if mode == Mode::None || reg.sideboard.is_empty() {
        let c = main_config(reg, "main deck");
        let notes = if mode != Mode::None { vec!["the list has no sideboard".to_string()] } else { vec![] };
        return finish("none", None, c.clone(), c, notes);
    }
    let mut notes = Vec::new();
    if mode == Mode::Guides {
        match lib.find(me, pool) {
            None if lib.is_empty() => notes.push("no guide file given (--guides), so the default plan".to_string()),
            None => notes.push(match lib.nearest(me, pool) {
                Some((d, n, diff)) if n <= NEAREST_MAX => {
                    format!("no workspace version has this exact 75, so the default plan; closest is {}, {n} card{} off ({diff})", version_name(d), if n == 1 { "" } else { "s" })
                }
                _ => "no workspace version has this exact 75, so the default plan".to_string(),
            }),
            Some(ws) => match ws.guide.as_ref().filter(|g| g.frozen) {
                None => notes.push(format!("{} has no frozen guide, so the default plan", version_name(ws))),
                Some(g) => {
                    let mut names = vec![norm_name(&opp.name)];
                    if let Some(d) = opp_ws {
                        names.push(norm_name(&d.deck));
                    }
                    let skipped = skipped_conditions(g, &names);
                    let build = |on_play: bool| -> Result<Config, String> {
                        match pick_branch(g, &names, on_play) {
                            Some(b) => materialize(reg, pool, &entries(&b.ins), &entries(&b.outs), branch_label(b), Some(b.id.clone()), true),
                            None => Ok(main_config(reg, NO_BRANCH)),
                        }
                    };
                    match (build(true), build(false)) {
                        (Ok(play), Ok(draw)) => {
                            for (side, c) in [("play", &play), ("draw", &draw)] {
                                if c.branch == NO_BRANCH {
                                    notes.push(format!("the guide has no plain branch for this opponent on the {side}, so the main deck"));
                                }
                            }
                            if !skipped.is_empty() {
                                notes.push(format!("conditional branches skipped: {}", skipped.join(", ")));
                            }
                            let gr = GuideRef { deck: ws.deck.clone(), version: ws.version, variant: ws.variant.clone(), id: g.id.clone(), updated_at: g.updated_at.clone() };
                            return finish("guide", Some(gr), play, draw, notes);
                        }
                        (Err(e), _) | (_, Err(e)) => notes.push(format!("guide {} not usable ({e}), so the default plan", g.id)),
                    }
                }
            },
        }
    }
    let play = default_config(pool, reg, &opp.md, true, core_outs);
    let draw = default_config(pool, reg, &opp.md, false, core_outs);
    finish("default", None, play, draw, notes)
}

/// The label of a side a guide has no branch for.
const NO_BRANCH: &str = "main deck (the guide has no branch for this side)";

// ---------- the default plan ----------

/// Plan name in reports; bump when the rules below change.
const DEFAULT_NAME: &str = "default-v3";

#[derive(Clone, Copy, Debug, Default)]
struct Roles {
    sweeper: bool,
    removal: bool,
    /// A counterspell: the share of the opponent's nonland cards it can
    /// counter (1.0 for "counter target spell").
    counter: Option<f64>,
    discard: bool,
    art_ench: bool,
    graveyard: bool,
    lifegain: bool,
}

impl Roles {
    fn any(&self) -> bool {
        self.sweeper || self.removal || self.counter.is_some() || self.discard || self.art_ench || self.graveyard || self.lifegain
    }
}

fn re(s: &str) -> Regex {
    Regex::new(s).expect("static regex")
}

/// Targets of the card's own side, which are never removal or hate:
/// "target creature you control", "target card you own".
static OWN_TARGET: LazyLock<Regex> = LazyLock::new(|| re(r"target [a-z ,\-]*? you (control|own)"));
/// Additional costs ("As an additional cost to cast this spell, sacrifice a creature").
static COST_LINE: LazyLock<Regex> = LazyLock::new(|| re(r"as an additional cost to cast this spell, [^.]*\."));
static SWEEPER: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(destroy|exile) all (other )?(nonland )?(creatures|permanents)|damage to each (other )?creature|all (other )?creatures get -|each creature gets -|each creature your opponents control gets -")
});
static REMOVAL: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(destroy|exile) target ([a-z ,]* )?(nonland permanent|creature\b)|damage to (any target|target ([a-z ]* )?creature\b)|target ([a-z ]* )?creature\b[a-z ]* gets -\d+/-\d+|fights? (target|up to one target)|(each opponent|target opponent|target player) sacrifices")
});
static COUNTER: LazyLock<Regex> = LazyLock::new(|| re(r"counter target ([^.]*?)spell([^.]*)"));
static DISCARD: LazyLock<Regex> = LazyLock::new(|| re(r"target (player|opponent) reveals|target (player|opponent) discards|each opponent discards|look at target (player|opponent)'s hand"));
static ART_ENCH: LazyLock<Regex> =
    LazyLock::new(|| re(r"(destroy|exile) (target|up to one target|each|all) [a-z ,]*(artifact|enchantment|noncreature permanent)"));
static GRAVEYARD: LazyLock<Regex> = LazyLock::new(|| {
    re(r"exile (all cards from|all graveyards|each opponent's graveyard|target player's graveyard|[a-z ,]*from (a|target player's|an opponent's|each opponent's) graveyard)|graveyards? can't|cards in graveyards")
});
static LIFEGAIN: LazyLock<Regex> = LazyLock::new(|| re(r"you gain \d+ life"));
static USES_GRAVEYARD: LazyLock<Regex> = LazyLock::new(|| re(r"from your graveyard|\bescape\b|\bflashback\b|\bunearth\b|\bdisturb\b|\bharmonize\b|\bdelve\b|\bmill\b"));
static MANA_VALUE: LazyLock<Regex> = LazyLock::new(|| re(r"mana value (\d+)( or less| or greater)?"));

/// Card text as the roles read it: lowercase, the card's own targets and
/// additional costs taken out.
fn clean(text: &str) -> String {
    let t = text.to_lowercase();
    let t = COST_LINE.replace_all(&t, "");
    OWN_TARGET.replace_all(&t, "own target").into_owned()
}

/// What a counterspell's words allow it to counter, as a share of the
/// opponent's nonland cards. `qual` is the text between "counter target"
/// and "spell", `rest` the text after it.
fn counter_share(qual: &str, rest: &str, opp: &[&antikythera_core::card::CardDef]) -> f64 {
    use antikythera_core::mana::Color;
    if opp.is_empty() {
        return 0.0;
    }
    let colors: Vec<Color> = [("white", Color::White), ("blue", Color::Blue), ("black", Color::Black), ("red", Color::Red), ("green", Color::Green)]
        .into_iter()
        .filter(|(w, _)| qual.contains(w))
        .map(|(_, c)| c)
        .collect();
    let mv = MANA_VALUE.captures(rest).or_else(|| MANA_VALUE.captures(qual)).map(|c| {
        let n: u32 = c[1].parse().unwrap_or(0);
        (n, c.get(2).map_or("", |m| m.as_str().trim()).to_string())
    });
    let types = |d: &antikythera_core::card::CardDef| -> bool {
        let creature = d.types.contains(CardType::Creature);
        let spell = d.types.contains(CardType::Instant) || d.types.contains(CardType::Sorcery);
        if qual.contains("noncreature") {
            !creature
        } else if qual.contains("creature") {
            creature
        } else if qual.contains("instant") || qual.contains("sorcery") {
            spell
        } else if qual.contains("artifact") || qual.contains("enchantment") {
            d.types.contains(CardType::Artifact) || d.types.contains(CardType::Enchantment)
        } else {
            true
        }
    };
    let hit = opp
        .iter()
        .filter(|d| types(d))
        .filter(|d| colors.is_empty() || colors.iter().any(|c| d.colors().contains(*c)))
        .filter(|d| match &mv {
            None => true,
            Some((n, how)) => {
                let v = d.mana_cost.mana_value();
                match how.as_str() {
                    "or less" => v <= *n,
                    "or greater" => v >= *n,
                    _ => v == *n,
                }
            }
        })
        .count();
    hit as f64 / opp.len() as f64
}

/// Roles of a card's text (or one line of it).
fn roles(text: &str, instant_or_sorcery: bool, opp: &[&antikythera_core::card::CardDef]) -> Roles {
    let t = clean(text);
    Roles {
        sweeper: SWEEPER.is_match(&t),
        removal: REMOVAL.is_match(&t),
        counter: COUNTER.captures(&t).map(|c| counter_share(&c[1], &c[2], opp)),
        discard: DISCARD.is_match(&t),
        art_ench: ART_ENCH.is_match(&t),
        graveyard: GRAVEYARD.is_match(&t),
        // Lifegain spells, not permanents that gain life as they work.
        lifegain: instant_or_sorcery && LIFEGAIN.is_match(&t),
    }
}

/// Whether a card is there for one kind of opponent, so it may go out: an
/// instant or sorcery with a role, or a noncreature permanent all of whose
/// abilities have one (Rest in Peace, not The Ooze or a Case).
fn situational(d: &antikythera_core::card::CardDef, opp: &[&antikythera_core::card::CardDef]) -> bool {
    if d.types.contains(CardType::Creature) || d.types.contains(CardType::Planeswalker) || d.types.contains(CardType::Battle) {
        return false;
    }
    if d.types.contains(CardType::Instant) || d.types.contains(CardType::Sorcery) {
        return roles(&d.oracle_text, true, opp).any();
    }
    let mut lines = d.oracle_text.lines().map(str::trim).filter(|l| !l.is_empty()).peekable();
    lines.peek().is_some() && lines.all(|l| roles(l, false, opp).any())
}

/// What the opponent's registered main deck looks like.
#[derive(Clone, Debug, Default)]
struct Profile<'p> {
    creatures: f64,
    spells: f64,
    art_ench: f64,
    graveyard: f64,
    mean_mv: f64,
    nonland: Vec<&'p antikythera_core::card::CardDef>,
}

fn profile<'p>(deck: &MatchDeck, pool: &'p CardPool) -> Profile<'p> {
    let mut p = Profile::default();
    let mut mv = 0.0;
    for c in &deck.main {
        let d = pool.get(*c);
        if d.types.contains(CardType::Land) {
            continue;
        }
        p.nonland.push(d);
        mv += f64::from(d.mana_cost.mana_value());
        if d.types.contains(CardType::Creature) {
            p.creatures += 1.0;
        }
        if d.types.contains(CardType::Instant) || d.types.contains(CardType::Sorcery) {
            p.spells += 1.0;
        }
        if d.types.contains(CardType::Artifact) || d.types.contains(CardType::Enchantment) {
            p.art_ench += 1.0;
        }
        if USES_GRAVEYARD.is_match(&d.oracle_text.to_lowercase()) {
            p.graveyard += 1.0;
        }
    }
    p.mean_mv = if p.nonland.is_empty() { 0.0 } else { mv / p.nonland.len() as f64 };
    p
}

/// Worth of a card with no situational role, and the floor for threats.
const BASELINE: f64 = 0.7;

/// What the default plan may do with a main-deck card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// There for one kind of opponent: goes out when something does better.
    Situational,
    /// A threat or an engine card: goes out only for a clear gain, and only
    /// a few copies (`--core-outs`).
    Core,
}

/// How much a card is worth in this matchup, on a rough 0-2 scale, and
/// what kind of card it is. Threats (creatures, planeswalkers, battles)
/// are never worth less than a card with no role, then adjusted for the
/// matchup: expensive cards are worse against aggro, planeswalkers and
/// bigger creatures better against control.
fn score(pool: &CardPool, c: CardRef, opp: &Profile, on_play: bool) -> (f64, Kind) {
    let d = pool.get(c);
    let r = roles(&d.oracle_text, d.types.contains(CardType::Instant) || d.types.contains(CardType::Sorcery), &opp.nonland);
    let threat = d.types.contains(CardType::Creature) || d.types.contains(CardType::Planeswalker) || d.types.contains(CardType::Battle);
    let aggro = opp.creatures >= 16.0 && opp.mean_mv <= 2.8;
    let control = opp.creatures <= 10.0;
    let mut vals: Vec<f64> = Vec::new();
    if r.sweeper {
        vals.push(((opp.creatures - 8.0) / 8.0).clamp(0.0, 1.6));
    }
    if r.removal {
        vals.push(0.3 + opp.creatures / 20.0);
    }
    if let Some(share) = r.counter {
        vals.push((0.2 + opp.spells / 15.0) * share);
    }
    if r.discard {
        vals.push(0.2 + opp.spells / 18.0);
    }
    if r.art_ench {
        vals.push(((opp.art_ench - 2.0) / 8.0).max(0.0));
    }
    if r.graveyard {
        vals.push(((opp.graveyard - 4.0) / 6.0).max(0.0));
    }
    if r.lifegain && vals.is_empty() {
        vals.push(0.2 + opp.creatures / 25.0);
    }
    let mut s = vals.into_iter().fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v)))).unwrap_or(BASELINE);
    let mv = d.mana_cost.mana_value();
    if threat {
        s = s.max(BASELINE);
        if control && d.types.contains(CardType::Planeswalker) {
            s += 0.3;
        } else if control && d.types.contains(CardType::Creature) && mv >= 3 {
            s += 0.1;
        }
    }
    if aggro && mv >= 5 {
        s -= 0.3;
    } else if aggro && mv == 4 {
        s -= 0.15;
    }
    if aggro && !on_play && mv <= 2 {
        s += 0.1;
    }
    (s, if situational(d, &opp.nonland) { Kind::Situational } else { Kind::Core })
}

fn default_config(pool: &CardPool, reg: &MatchDeck, opp: &MatchDeck, on_play: bool, core_outs: usize) -> Config {
    let p = profile(opp, pool);
    let scored = |cards: &[CardRef]| {
        let mut v: Vec<(f64, Kind, u32, String)> = cards
            .iter()
            .filter(|c| !pool.get(**c).types.contains(CardType::Land))
            .map(|c| {
                let d = pool.get(*c);
                let (s, k) = score(pool, *c, &p, on_play);
                (s, k, d.mana_cost.mana_value(), d.name.clone())
            })
            .collect();
        // Weakest first; among equals the more expensive card, then by name,
        // so the plan doesn't depend on list order.
        v.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| b.2.cmp(&a.2)).then_with(|| a.3.cmp(&b.3)));
        v
    };
    let outs_c = scored(&reg.main);
    let mut ins_c = scored(&reg.sideboard);
    ins_c.reverse();
    let (mut ins, mut outs): (BTreeMap<String, u32>, BTreeMap<String, u32>) = Default::default();
    let mut used = vec![false; outs_c.len()];
    let mut core = 0;
    for i in ins_c.iter().take(DEFAULT_MAX_SWAPS) {
        // The weakest main-deck card this one clearly beats.
        let pick = outs_c.iter().enumerate().find(|(k, o)| {
            !used[*k]
                && match o.1 {
                    Kind::Situational => i.0 - o.0 >= DEFAULT_MIN_GAIN,
                    Kind::Core => core < core_outs && i.0 - o.0 >= DEFAULT_MIN_GAIN_CORE,
                }
        });
        let Some((k, o)) = pick else { break };
        used[k] = true;
        if o.1 == Kind::Core {
            core += 1;
        }
        *ins.entry(i.3.clone()).or_default() += 1;
        *outs.entry(o.3.clone()).or_default() += 1;
    }
    let ins: Vec<(String, u32)> = ins.into_iter().collect();
    let outs: Vec<(String, u32)> = outs.into_iter().collect();
    if ins.is_empty() {
        return main_config(reg, DEFAULT_NAME);
    }
    materialize(reg, pool, &ins, &outs, DEFAULT_NAME.into(), None, false).expect("default swaps are one for one from the deck itself")
}

// ---------- in a match ----------

/// Who will be on the play in the next game, given the games so far,
/// when both pilots always choose to play. `None` before game 1.
pub fn next_on_play(games: &[GameEntry]) -> Option<usize> {
    let last = games.last()?;
    Some(match last.end.winner() {
        Some(w) => 1 - w,
        // MTR 2.2: after a drawn game the same player chooses again.
        None => games.iter().rev().find_map(|g| g.chooser).unwrap_or(1 - last.on_play),
    })
}

/// A plan in a few lines, for `hillsim board`.
pub fn describe(p: &Plan, me: &str) -> String {
    let mut s = format!("{me} vs {}: {}", p.opponent, p.summary());
    for (label, c) in [("play", &p.play), ("draw", &p.draw)] {
        if c.ins.is_empty() {
            continue;
        }
        let f = |v: &[(String, u32)]| v.iter().map(|(n, q)| format!("{q} {n}")).collect::<Vec<_>>().join(", ");
        s.push_str(&format!("\n  on the {label}: in {}; out {}", f(&c.ins), f(&c.outs)));
    }
    s
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::study::load_deck;

    pub(crate) fn meta(pool: &CardPool, name: &str) -> DeckIn {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/decks/meta-2026-12-14").join(format!("{name}.txt"));
        load_deck(pool, &path).unwrap()
    }

    fn entries_of(md: &[CardRef], pool: &CardPool) -> serde_json::Value {
        let m = MatchDeck::counts(md, pool);
        serde_json::Value::Array(m.into_iter().map(|(n, q)| serde_json::json!({ "name": n, "qty": q })).collect())
    }

    /// A guide file with Dimir Midrange's list and a guide: different
    /// plans on the play and the draw against Azorius Control, a
    /// conditional branch the simulator must skip, and an unknown branch.
    pub(crate) fn library(pool: &CardPool, dm: &DeckIn, ac: &DeckIn, extra: serde_json::Value) -> Library {
        let mut branches = serde_json::json!([
            { "id": "u", "opponent": "unknown", "side": "either", "ins": [{ "name": "Annul", "qty": 1 }], "outs": [{ "name": "Spell Snare", "qty": 1 }] },
            { "id": "p", "opponent": "Azorius Control", "side": "play", "ins": [{ "name": "Duress", "qty": 3 }], "outs": [{ "name": "Requiting Hex", "qty": 3 }] },
            { "id": "d", "opponent": "Azorius Control", "side": "draw", "ins": [{ "name": "Duress", "qty": 3 }, { "name": "Annul", "qty": 1 }], "outs": [{ "name": "Requiting Hex", "qty": 3 }, { "name": "Bitter Triumph", "qty": 1 }] },
            { "id": "c", "opponent": "Azorius Control", "side": "either", "condition": "saw Wan Shi Tong", "ins": [{ "name": "Flashfreeze", "qty": 2 }], "outs": [{ "name": "Bitter Triumph", "qty": 2 }] }
        ]);
        if let serde_json::Value::Array(more) = extra {
            branches.as_array_mut().unwrap().extend(more);
        }
        let file = serde_json::json!({ "schema": 1, "decks": [
            { "deck": "Dimir Midrange", "version": 3, "main": entries_of(&dm.md.main, pool), "side": entries_of(&dm.md.sideboard, pool),
              "guide": { "id": "g1", "frozen": true, "branches": branches } },
            { "deck": "Azorius Control", "version": 1, "main": entries_of(&ac.md.main, pool), "side": entries_of(&ac.md.sideboard, pool), "guide": null }
        ]});
        let path = std::env::temp_dir().join(format!("hillsim-guides-{}-{}.json", std::process::id(), sha_hex(&file.to_string())));
        std::fs::write(&path, file.to_string()).unwrap();
        let lib = Library::load(std::slice::from_ref(&path)).unwrap();
        let _ = std::fs::remove_file(path);
        lib
    }

    fn copies(pool: &CardPool, c: &Config, name: &str) -> usize {
        c.deck.main.iter().filter(|r| norm_card(&pool.get(**r).name) == norm_card(name)).count()
    }

    #[test]
    fn guide_branches_by_opponent_and_side() {
        let pool = antikythera_dsl::builtin_pool();
        let (dm, ac, red) = (meta(&pool, "dimir-midrange"), meta(&pool, "azorius-control"), meta(&pool, "mono-red-aggro"));
        let lib = library(&pool, &dm, &ac, serde_json::json!([]));
        let p = plan(&pool, &lib, Mode::Guides, DEFAULT_CORE_OUTS, &dm, &ac);
        assert_eq!(p.source, "guide");
        assert_eq!(p.opponent, "Azorius Control");
        assert_eq!(p.play.branch_id.as_deref(), Some("p"));
        assert_eq!(p.draw.branch_id.as_deref(), Some("d"));
        assert_eq!((copies(&pool, &p.play, "Duress"), copies(&pool, &p.play, "Requiting Hex")), (3, 0));
        assert_eq!(copies(&pool, &p.draw, "Annul"), 1);
        assert_eq!((p.play.main, p.play.side, p.draw.main, p.draw.side), (60, 15, 60, 15));
        // An opponent without a branch gets the unknown-opponent plan.
        let q = plan(&pool, &lib, Mode::Guides, DEFAULT_CORE_OUTS, &dm, &red);
        assert_eq!((q.play.branch.as_str(), q.draw.branch_id.as_deref()), ("Unknown opponent", Some("u")));
        // Default mode ignores the guide; none never changes the deck.
        assert_eq!(plan(&pool, &lib, Mode::Default, DEFAULT_CORE_OUTS, &dm, &ac).source, "default");
        let none = plan(&pool, &lib, Mode::None, DEFAULT_CORE_OUTS, &dm, &ac);
        assert_eq!((none.source, none.play.ins.len()), ("none", 0));
        // A deck without a frozen guide gets the default plan, and says so.
        let r = plan(&pool, &lib, Mode::Guides, DEFAULT_CORE_OUTS, &ac, &dm);
        assert_eq!(r.source, "default");
        assert!(r.note.as_deref().unwrap().contains("Azorius Control v1 has no frozen guide"), "{:?}", r.note);
        // The plan hash names the configurations.
        assert_ne!(p.hash, q.hash);
        assert_eq!(p.hash, plan(&pool, &lib, Mode::Guides, DEFAULT_CORE_OUTS, &dm, &ac).hash);
    }

    /// A guide file from raw deck entries.
    fn library_of(file: serde_json::Value) -> Library {
        let path = std::env::temp_dir().join(format!("hillsim-guides-{}-{}.json", std::process::id(), sha_hex(&file.to_string())));
        std::fs::write(&path, file.to_string()).unwrap();
        let lib = Library::load(std::slice::from_ref(&path)).unwrap();
        let _ = std::fs::remove_file(path);
        lib
    }

    #[test]
    fn every_fallback_from_a_guide_is_noted() {
        let pool = antikythera_dsl::builtin_pool();
        let (dm, ac, red) = (meta(&pool, "dimir-midrange"), meta(&pool, "azorius-control"), meta(&pool, "mono-red-aggro"));
        let notes = |lib: &Library, me: &DeckIn, opp: &DeckIn| {
            let p = plan(&pool, lib, Mode::Guides, DEFAULT_CORE_OUTS, me, opp);
            // Whatever the note says is in the one-line summary too.
            if let Some(n) = &p.note {
                assert!(p.summary().contains(n.as_str()), "{}", p.summary());
            }
            (p.source, p.note.unwrap_or_default())
        };

        // No guide file at all.
        let (src, n) = notes(&Library::default(), &dm, &ac);
        assert_eq!(src, "default");
        assert!(n.contains("no guide file"), "{n}");

        // The guide was used, but a conditional branch for this opponent was skipped.
        let lib = library(&pool, &dm, &ac, serde_json::json!([]));
        let (src, n) = notes(&lib, &dm, &ac);
        assert_eq!(src, "guide");
        assert!(n.contains("conditional branches skipped: vs Azorius Control if saw Wan Shi Tong"), "{n}");
        // Against an opponent the conditional branch doesn't name, nothing to say.
        assert_eq!(notes(&lib, &dm, &red), ("guide", String::new()));

        // An unknown-opponent conditional is skipped only where the unknown branch is what applies.
        let lib = library(&pool, &dm, &ac, serde_json::json!([
            { "id": "uc", "opponent": "unknown", "side": "either", "condition": "they have flyers", "ins": [], "outs": [] }
        ]));
        assert!(notes(&lib, &dm, &red).1.contains("Unknown opponent if they have flyers"));
        assert!(!notes(&lib, &dm, &ac).1.contains("flyers"));

        // A side with no branch plays the main deck, and says so.
        let lib = library_of(serde_json::json!({ "schema": 1, "decks": [
            { "deck": "Dimir Midrange", "version": 3, "main": entries_of(&dm.md.main, &pool), "side": entries_of(&dm.md.sideboard, &pool),
              "guide": { "id": "g2", "frozen": true, "branches": [
                { "id": "p", "opponent": "Azorius Control", "side": "play", "ins": [{ "name": "Duress", "qty": 1 }], "outs": [{ "name": "Requiting Hex", "qty": 1 }] }
              ] } }
        ]}));
        let (src, n) = notes(&lib, &dm, &ac);
        assert_eq!(src, "guide");
        assert!(n.contains("no plain branch for this opponent on the draw"), "{n}");

        // The registered version's guide isn't frozen.
        let lib = library_of(serde_json::json!({ "schema": 1, "decks": [
            { "deck": "Dimir Midrange", "version": 3, "main": entries_of(&dm.md.main, &pool), "side": entries_of(&dm.md.sideboard, &pool),
              "guide": { "id": "g3", "frozen": false, "branches": [] } }
        ]}));
        let (src, n) = notes(&lib, &dm, &ac);
        assert_eq!(src, "default");
        assert!(n.contains("Dimir Midrange v3 has no frozen guide"), "{n}");

        // The list is one card off the registered 75: the note names the closest version and the card.
        let mut main = entries_of(&dm.md.main, &pool);
        let first = main.as_array_mut().unwrap().iter_mut().find(|e| e["qty"].as_u64().unwrap() > 1 && e["name"] != "Island").unwrap();
        let cut = first["name"].as_str().unwrap().to_string();
        first["qty"] = serde_json::json!(first["qty"].as_u64().unwrap() - 1);
        main.as_array_mut().unwrap().push(serde_json::json!({ "name": "Island", "qty": 1 }));
        let lib = library_of(serde_json::json!({ "schema": 1, "decks": [
            { "deck": "Dimir Midrange", "version": 4, "main": main, "side": entries_of(&dm.md.sideboard, &pool),
              "guide": { "id": "g4", "frozen": true, "branches": [{ "id": "u", "opponent": "unknown", "side": "either", "ins": [], "outs": [] }] } }
        ]}));
        let (src, n) = notes(&lib, &dm, &ac);
        assert_eq!(src, "default");
        assert!(n.contains("closest is Dimir Midrange v4, 2 cards off"), "{n}");
        assert!(n.contains(&format!("+1 {}", norm_card(&cut))), "{n}");

        // Default and none modes chose not to use guides: nothing to note.
        assert_eq!(plan(&pool, &Library::default(), Mode::Default, DEFAULT_CORE_OUTS, &dm, &ac).note, None);
        assert_eq!(plan(&pool, &Library::default(), Mode::None, DEFAULT_CORE_OUTS, &dm, &ac).note, None);
    }

    #[test]
    fn a_broken_guide_falls_back_to_the_default_plan() {
        let pool = antikythera_dsl::builtin_pool();
        let (dm, ac) = (meta(&pool, "dimir-midrange"), meta(&pool, "azorius-control"));
        // Brings in a card the sideboard doesn't have.
        let lib = library(&pool, &dm, &ac, serde_json::json!([
            { "id": "bad", "opponent": "Mono Red Aggro", "side": "either", "ins": [{ "name": "Lightning Bolt", "qty": 1 }], "outs": [{ "name": "Spell Snare", "qty": 1 }] }
        ]));
        let red = meta(&pool, "mono-red-aggro");
        let p = plan(&pool, &lib, Mode::Guides, DEFAULT_CORE_OUTS, &dm, &red);
        assert_eq!(p.source, "default");
        assert!(p.note.as_deref().unwrap().contains("Lightning Bolt"), "{:?}", p.note);
    }

    #[test]
    fn names_compare_like_the_workspace() {
        assert_eq!(norm_card("Tishana\u{2019}s Tidebinder"), norm_card("Tishana's Tidebinder"));
        assert_eq!(norm_card("J\u{f6}tun Grunt"), "jotun grunt");
        assert_eq!(norm_card("Fire//Ice"), norm_card("Fire // Ice"));
        assert_eq!(norm_name("Dimir Midrange"), norm_name("dimir-midrange"));
    }

    /// The review's cases: restricted counters, the card's own targets,
    /// engines that happen to gain life or exile from graveyards.
    #[test]
    fn default_roles_read_the_card_not_just_a_phrase() {
        let pool = antikythera_dsl::builtin_pool();
        let ac = meta(&pool, "azorius-control");
        let red = meta(&pool, "mono-red-aggro");
        let card = |n: &str| pool.get(pool.lookup(n).unwrap());
        let (pa, pr) = (profile(&ac.md, &pool), profile(&red.md, &pool));
        let ff = card("Flashfreeze");
        assert_eq!(roles(&ff.oracle_text, true, &pa.nonland).counter, Some(0.0), "Flashfreeze can't counter Azorius spells");
        assert!(roles(&ff.oracle_text, true, &pr.nonland).counter.unwrap() > 0.9);
        let dd = card("Daydream");
        assert!(!roles(&dd.oracle_text, true, &pa.nonland).removal, "{}", dd.oracle_text);
        assert!(!situational(card("The Ooze"), &pa.nonland));
        assert!(!situational(card("Case of the Uneaten Feast"), &pa.nonland));
        assert!(situational(card("Requiting Hex"), &pa.nonland));
    }

    /// Threats and engines can go out, a few copies at most, and not at
    /// all with `--core-outs 0`.
    #[test]
    fn default_plan_cuts_a_few_threats_for_clear_gains() {
        let pool = antikythera_dsl::builtin_pool();
        let (red, momo) = (meta(&pool, "mono-red-aggro"), meta(&pool, "azorius-momo"));
        let lib = Library::default();
        let opp = profile(&momo.md, &pool);
        let core_out = |p: &Plan| {
            p.play.outs.iter().filter(|(n, _)| !situational(pool.get(pool.lookup(n).unwrap()), &opp.nonland)).map(|(_, q)| *q as usize).sum::<usize>()
        };
        let p = plan(&pool, &lib, Mode::Default, DEFAULT_CORE_OUTS, &red, &momo);
        assert!((1..=DEFAULT_CORE_OUTS).contains(&core_out(&p)), "{:?}", p.play.outs);
        let none = plan(&pool, &lib, Mode::Default, 0, &red, &momo);
        assert_eq!(core_out(&none), 0, "{:?}", none.play.outs);
    }

    #[test]
    fn default_plans_are_legal_for_every_pairing() {
        let pool = antikythera_dsl::builtin_pool();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/decks/meta-2026-12-14");
        let mut decks: Vec<DeckIn> = std::fs::read_dir(dir).unwrap().map(|e| load_deck(&pool, &e.unwrap().path()).unwrap()).collect();
        decks.sort_by(|a, b| a.name.cmp(&b.name));
        let lib = Library::default();
        let mut swapped = 0;
        for a in &decks {
            for b in &decks {
                let p = plan(&pool, &lib, Mode::Guides, DEFAULT_CORE_OUTS, a, b);
                for c in [&p.play, &p.draw] {
                    check_sideboard(&a.md, &c.deck, MIN_MAIN).unwrap();
                    assert_eq!(c.deck.main.len(), a.md.main.len());
                    assert!(c.ins.iter().map(|x| x.1).sum::<u32>() as usize <= DEFAULT_MAX_SWAPS);
                    swapped += usize::from(!c.ins.is_empty());
                }
            }
        }
        assert!(swapped > 100, "the default plan should swap in most pairings: {swapped}");
    }
}
