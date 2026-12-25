//! Test positions: a board, the play a strong player makes there, and
//! whether a pilot makes it.
//!
//! `hillsim positions FILE...` reads positions (`positions/*.pos`), sets
//! each one up with the engine's scenario syntax, lets the pilot play the
//! seat under test from there, and checks what it did against the
//! position's `want` and `avoid` lines. The other seat is played by the
//! skilled pilot, or does what the position's `foe` lines say. A position
//! is played on several seeds: the pilot's own seed changes which deals
//! of the hidden cards its lookahead tries, and a library dealt from a
//! deck file (`rest`) is shuffled by it.
//!
//! `--check` plays every position with a guide in the seat that makes
//! the wanted plays and refuses the unwanted ones. A position the guide
//! can't pass asks for something the rules don't allow there (a typo, a
//! spell the lands can't pay for), and would fail every pilot for the
//! wrong reason.
//!
//! The file format is in `positions/README.md`.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use antikythera_agents::Agent;
use antikythera_core::card::{AbilityDef, CardPool};
use antikythera_core::decision::{Choice, Decision, DecisionKind, StepResult};
use antikythera_core::engine::Engine;
use antikythera_core::event::Event;
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::{Flow, GameResult, GameState, Target, Zone};
use antikythera_core::turn::Step;
use rayon::prelude::*;
use serde::Serialize;

use crate::pilot;
use crate::policy::Policy;

/// Decisions a window may take before it is called stuck.
const MAX_STEPS: u32 = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Cast,
    Play,
    Attack,
    Block,
    Activate,
    Choose,
    Discard,
    Bottom,
    Mill,
    Mode,
    Keep,
    Mulligan,
    /// Doing the optional thing a card offers ("you may pay 2 life").
    Accept,
}

impl Verb {
    fn by_name(s: &str) -> Option<Verb> {
        Some(match s {
            "cast" => Verb::Cast,
            "play" => Verb::Play,
            "attack" => Verb::Attack,
            "block" => Verb::Block,
            "activate" => Verb::Activate,
            "choose" => Verb::Choose,
            "discard" => Verb::Discard,
            "bottom" => Verb::Bottom,
            "mill" => Verb::Mill,
            "mode" => Verb::Mode,
            "keep" => Verb::Keep,
            "mulligan" => Verb::Mulligan,
            "accept" => Verb::Accept,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Verb::Cast => "cast",
            Verb::Play => "play",
            Verb::Attack => "attack",
            Verb::Block => "block",
            Verb::Activate => "activate",
            Verb::Choose => "choose",
            Verb::Discard => "discard",
            Verb::Bottom => "bottom",
            Verb::Mill => "mill",
            Verb::Mode => "mode",
            Verb::Keep => "keep",
            Verb::Mulligan => "mulligan",
            Verb::Accept => "accept",
        }
    }

    /// Verbs whose name is matched as part of a longer description.
    fn loose(self) -> bool {
        matches!(self, Verb::Choose | Verb::Mode)
    }
}

/// Something the seat under test did.
#[derive(Clone, Debug)]
pub struct Act {
    pub verb: Verb,
    /// The card: the spell, the land, the attacker (for a block too).
    pub name: String,
    /// A spell's targets ("player A" for a player), a block's blocker,
    /// what an attacker attacks when it isn't the player.
    pub others: Vec<String>,
    /// Whose turn it was, and the step.
    pub active: PlayerId,
    pub step: Step,
}

impl Act {
    fn text(&self) -> String {
        let mut s = self.verb.name().to_string();
        if !self.name.is_empty() {
            s.push(' ');
            s.push_str(&self.name);
        }
        if !self.others.is_empty() {
            s.push_str(match self.verb {
                Verb::Block => " with ",
                _ => " at ",
            });
            s.push_str(&self.others.join(", "));
        }
        s
    }
}

/// What a `want` or `avoid` line names.
#[derive(Clone, Debug)]
pub struct Pattern {
    pub verb: Verb,
    /// None: any card.
    pub name: Option<String>,
    pub other: Option<String>,
    /// Only on this player's turn.
    pub during: Option<PlayerId>,
    pub step: Option<Step>,
    /// What the stack held when the play was made, for a seat that makes
    /// the play (the guide): a pilot's play is not judged by it.
    pub stack: Option<Stack>,
}

/// The stack as a recorded play met it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stack {
    Empty,
    /// An object of this name was on it.
    Holds(String),
}

impl Pattern {
    fn matches(&self, a: &Act) -> bool {
        if self.verb != a.verb {
            return false;
        }
        if let Some(n) = &self.name {
            let hit = if self.verb.loose() { a.name.contains(n.as_str()) } else { a.name == *n };
            if !hit {
                return false;
            }
        }
        if let Some(o) = &self.other
            && !a.others.iter().any(|x| x == o)
        {
            return false;
        }
        self.during.is_none_or(|p| p == a.active) && self.step.is_none_or(|s| s == a.step)
    }
}

#[derive(Clone, Debug)]
pub enum Check {
    /// At least `times` matching acts.
    Does(Pattern, u32),
    /// Both happen, the first one first.
    Before(Pattern, Pattern),
    /// The seat has won when the window closes.
    Win,
    /// The seat has not lost when the window closes.
    Alive,
    /// A player's life when the window closes, at most or at least.
    Life { player: PlayerId, at_most: Option<i32>, at_least: Option<i32> },
    /// Untapped lands of the seat when the window closes.
    Open(u32),
    /// Permanents of a name a player controls when the window closes.
    Count { player: PlayerId, name: String, at_most: Option<usize>, at_least: Option<usize> },
    /// The seat makes no play (cast, land, activation, attacker, blocker)
    /// the `want` lines don't name, and none more often than they say.
    Only,
}

#[derive(Clone, Debug)]
pub struct Expect {
    pub want: bool,
    pub check: Check,
    pub text: String,
}

/// What the other seat does where the position scripts it.
#[derive(Clone, Debug)]
pub enum Foe {
    /// Never casts or activates.
    Pass,
    AttackAll,
    AttackNone,
    /// Every creature of these names attacks. `at`, name for name: the
    /// planeswalker or `player A` it attacks, where the line says.
    Attack { names: Vec<String>, at: Vec<Option<String>> },
    BlockNone,
    /// These blocks, as (attacker, blocker) names, and no others.
    Block(Vec<(String, String)>),
    /// Cast at the first chance, with these targets. `step`: only in that
    /// step. `after`: only while an object of that name is on the stack.
    Cast { name: String, targets: Vec<String>, step: Option<Step>, after: Option<String> },
    /// Play this land at the first chance.
    Play { name: String, step: Option<Step> },
    /// Activate an ability of this permanent (never a mana ability) at the
    /// first chance.
    Activate { name: String, targets: Vec<String>, step: Option<Step>, after: Option<String> },
    /// The script is the record of what a player did: the casts, lands and
    /// activations happen in file order, each at an empty stack unless it
    /// says `after`, and an attacker's name stands for one creature (said
    /// twice for two) and not for every creature of that name.
    AsPlayed,
}

/// A scripted deed: what to do, the card, its targets, the step it waits
/// for and the spell it answers.
type Deed<'a> = (Verb, &'a str, &'a [String], Option<Step>, Option<&'a str>);

/// The parts of a `foe` line after its verb: card, targets, step, `after`.
type DeedLine = (String, Vec<String>, Option<Step>, Option<String>);

impl Foe {
    /// A scripted cast, land or activation: what to do, with which
    /// targets, and when.
    fn deed(&self) -> Option<Deed<'_>> {
        match self {
            Foe::Cast { name, targets, step, after } => Some((Verb::Cast, name, targets, *step, after.as_deref())),
            Foe::Play { name, step } => Some((Verb::Play, name, &[], *step, None)),
            Foe::Activate { name, targets, step, after } => Some((Verb::Activate, name, targets, *step, after.as_deref())),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Position {
    pub name: String,
    pub file: String,
    pub principle: String,
    pub source: String,
    pub why: String,
    /// The right play is a strong player's judgement, not forced by the rules.
    pub judgement: bool,
    pub seat: PlayerId,
    /// A keep-or-mulligan question about the hand, asked before play.
    pub mulligan: bool,
    /// The window runs through the end of this turn (default: the turn
    /// play starts in).
    pub until: Option<u32>,
    /// Scenario setup lines.
    pub setup: Vec<String>,
    /// A library dealt from the rest of a deck file.
    pub rest: [Option<PathBuf>; 2],
    /// With `rest`: these cards of the deck are the top of the library,
    /// first one on top.
    pub top: [Vec<String>; 2],
    pub expects: Vec<Expect>,
    pub foe: Vec<Foe>,
}

fn player(s: &str) -> Option<PlayerId> {
    match s {
        "A" => Some(PlayerId(0)),
        "B" => Some(PlayerId(1)),
        _ => None,
    }
}

fn player_name(p: PlayerId) -> &'static str {
    if p.0 == 0 { "A" } else { "B" }
}

/// Words of a line, a quoted string being one word (kept with a leading
/// quote mark so it can be told from a bare word).
fn words(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.peek().copied() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut w = String::from("\"");
            loop {
                match chars.next() {
                    Some('\\') => {
                        if let Some(n) = chars.next() {
                            w.push(n);
                        }
                    }
                    Some('"') => break,
                    Some(x) => w.push(x),
                    None => return Err(format!("unclosed quote in `{line}`")),
                }
            }
            out.push(w);
        } else {
            let mut w = String::new();
            while let Some(x) = chars.peek().copied() {
                if x.is_whitespace() {
                    break;
                }
                w.push(x);
                chars.next();
            }
            out.push(w);
        }
    }
    Ok(out)
}

fn quoted(w: &str) -> Option<&str> {
    w.strip_prefix('"')
}

/// A pattern from the words at `i` on; moves `i` past it.
fn pattern(w: &[String], i: &mut usize, line: &str) -> Result<(Pattern, u32), String> {
    let bad = |what: &str| format!("{what} in `{line}`");
    let verb = w.get(*i).and_then(|v| Verb::by_name(v)).ok_or_else(|| bad("no verb (cast, play, attack, block, activate, choose, discard, bottom, mill, mode, keep, mulligan)"))?;
    *i += 1;
    let mut p = Pattern { verb, name: None, other: None, during: None, step: None, stack: None };
    let mut times = 1;
    if let Some(n) = w.get(*i).and_then(|x| quoted(x)) {
        p.name = Some(n.to_string());
        *i += 1;
    }
    while let Some(k) = w.get(*i) {
        match k.as_str() {
            "at" | "with" => {
                let v = w.get(*i + 1).ok_or_else(|| bad("nothing after at/with"))?;
                p.other = Some(match quoted(v) {
                    Some(q) => q.to_string(),
                    // `at player B`
                    None if v == "player" => format!("player {}", w.get(*i + 2).map_or("", String::as_str)),
                    None => return Err(bad("a quoted name or `player A` goes after at/with")),
                });
                *i += if quoted(v).is_some() { 2 } else { 3 };
            }
            "during" => {
                p.during = Some(w.get(*i + 1).and_then(|x| player(x)).ok_or_else(|| bad("during A or during B"))?);
                *i += 2;
            }
            "in" => {
                p.step = Some(w.get(*i + 1).and_then(|x| antikythera_scenario::ast::step_by_name(x)).ok_or_else(|| bad("unknown step after `in`"))?);
                *i += 2;
            }
            "times" => {
                times = w.get(*i + 1).and_then(|x| x.parse().ok()).ok_or_else(|| bad("a number goes after `times`"))?;
                *i += 2;
            }
            // `after "Name"`, `after nothing`
            "after" => {
                let v = w.get(*i + 1).ok_or_else(|| bad("nothing after `after`"))?;
                p.stack = Some(match quoted(v) {
                    Some(q) => Stack::Holds(q.to_string()),
                    None if v == "nothing" => Stack::Empty,
                    None => return Err(bad("a quoted name or `nothing` goes after `after`")),
                });
                *i += 2;
            }
            _ => break,
        }
    }
    Ok((p, times))
}

fn expect(want: bool, rest: &str) -> Result<Expect, String> {
    let w = words(rest)?;
    let text = format!("{} {}", if want { "want" } else { "avoid" }, rest.trim());
    let bad = || format!("can't read `{text}`");
    let check = match w.first().map(String::as_str) {
        Some("win") => Check::Win,
        Some("alive") => Check::Alive,
        Some("open") => Check::Open(w.get(1).and_then(|x| x.parse().ok()).ok_or_else(bad)?),
        Some("life") => {
            let player = w.get(1).and_then(|x| player(x)).ok_or_else(bad)?;
            let n: i32 = w.get(3).and_then(|x| x.parse().ok()).ok_or_else(bad)?;
            match w.get(2).map(String::as_str) {
                Some("<=") => Check::Life { player, at_most: Some(n), at_least: None },
                Some(">=") => Check::Life { player, at_most: None, at_least: Some(n) },
                _ => return Err(bad()),
            }
        }
        Some("count") => {
            let player = w.get(1).and_then(|x| player(x)).ok_or_else(bad)?;
            let name = w.get(2).and_then(|x| quoted(x)).ok_or_else(bad)?.to_string();
            let n: usize = w.get(4).and_then(|x| x.parse().ok()).ok_or_else(bad)?;
            match w.get(3).map(String::as_str) {
                Some("<=") => Check::Count { player, name, at_most: Some(n), at_least: None },
                Some(">=") => Check::Count { player, name, at_most: None, at_least: Some(n) },
                _ => return Err(bad()),
            }
        }
        _ => {
            let mut i = 0;
            let (first, times) = pattern(&w, &mut i, &text)?;
            if w.get(i).map(String::as_str) == Some("before") {
                i += 1;
                let (second, _) = pattern(&w, &mut i, &text)?;
                if i != w.len() {
                    return Err(bad());
                }
                Check::Before(first, second)
            } else if i == w.len() {
                Check::Does(first, times)
            } else {
                return Err(bad());
            }
        }
    };
    Ok(Expect { want, check, text })
}

fn foe(rest: &str) -> Result<Foe, String> {
    let w = words(rest)?;
    let bad = || format!("can't read `foe {}`", rest.trim());
    // `"Name" [at "Target", ... | at player A] [in STEP] [after "Name"]`
    let deed = |targeted: bool| -> Result<DeedLine, String> {
        let name = w.get(1).and_then(|n| quoted(n)).ok_or_else(bad)?.to_string();
        let (mut targets, mut step, mut after) = (Vec::new(), None, None);
        let mut i = 2;
        while let Some(k) = w.get(i) {
            match k.as_str() {
                "at" if targeted && i == 2 => {
                    i += 1;
                    if w.get(i).map(String::as_str) == Some("player") {
                        targets.push(format!("player {}", w.get(i + 1).ok_or_else(bad)?));
                        i += 2;
                    } else {
                        while let Some(q) = w.get(i).and_then(|x| quoted(x.trim_end_matches(','))) {
                            targets.push(q.to_string());
                            i += 1;
                            // The comma after a name is a word of its own.
                            if w.get(i).map(String::as_str) == Some(",") {
                                i += 1;
                            }
                        }
                        if targets.is_empty() {
                            return Err(bad());
                        }
                    }
                }
                "in" => {
                    step = Some(w.get(i + 1).and_then(|x| antikythera_scenario::ast::step_by_name(x)).ok_or_else(bad)?);
                    i += 2;
                }
                "after" if targeted => {
                    after = Some(w.get(i + 1).and_then(|x| quoted(x)).ok_or_else(bad)?.to_string());
                    i += 2;
                }
                _ => return Err(bad()),
            }
        }
        Ok((name, targets, step, after))
    };
    Ok(match (w.first().map(String::as_str), w.get(1).map(String::as_str)) {
        (Some("pass"), None) => Foe::Pass,
        (Some("as"), Some("played")) if w.len() == 2 => Foe::AsPlayed,
        (Some("attack"), Some("all")) => Foe::AttackAll,
        (Some("attack"), Some("none")) => Foe::AttackNone,
        // `foe attack "A" [at "Planeswalker" | at player A], "B" ...`
        (Some("attack"), Some(_)) => {
            let (mut names, mut at) = (Vec::new(), Vec::new());
            let mut i = 1;
            while let Some(word) = w.get(i) {
                names.push(quoted(word.trim_end_matches(',')).ok_or_else(bad)?.to_string());
                i += 1;
                at.push(if w.get(i).map(String::as_str) == Some("at") {
                    let first = w.get(i + 1).ok_or_else(bad)?.trim_end_matches(',');
                    if first == "player" {
                        i += 3;
                        Some(format!("player {}", w.get(i - 1).ok_or_else(bad)?.trim_end_matches(',')))
                    } else {
                        i += 2;
                        Some(quoted(first).ok_or_else(bad)?.to_string())
                    }
                } else {
                    None
                });
                if w.get(i).map(String::as_str) == Some(",") {
                    i += 1;
                }
            }
            Foe::Attack { names, at }
        }
        (Some("block"), Some("none")) => Foe::BlockNone,
        // `foe block "Attacker" with "Blocker"`
        (Some("block"), Some(a)) => {
            let attacker = quoted(a).ok_or_else(bad)?.to_string();
            let blocker = match (w.get(2).map(String::as_str), w.get(3).and_then(|x| quoted(x)), w.len()) {
                (Some("with"), Some(b), 4) => b.to_string(),
                _ => return Err(bad()),
            };
            Foe::Block(vec![(attacker, blocker)])
        }
        (Some("cast"), Some(_)) => {
            let (name, targets, step, after) = deed(true)?;
            Foe::Cast { name, targets, step, after }
        }
        (Some("activate"), Some(_)) => {
            let (name, targets, step, after) = deed(true)?;
            Foe::Activate { name, targets, step, after }
        }
        (Some("play"), Some(_)) => {
            let (name, _, step, _) = deed(false)?;
            Foe::Play { name, step }
        }
        _ => return Err(bad()),
    })
}

/// The positions of a file.
pub fn parse(text: &str, file: &Path) -> Result<Vec<Position>, String> {
    let shown = file.file_name().map_or_else(|| file.display().to_string(), |n| n.to_string_lossy().into_owned());
    let dir = file.parent().unwrap_or(Path::new("."));
    let mut out: Vec<Position> = Vec::new();
    let mut cur: Option<Position> = None;
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        let at = |e: String| format!("{shown} line {}: {e}", n + 1);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("position ") {
            if cur.is_some() {
                return Err(at("a position inside a position (missing `}`?)".into()));
            }
            let w = words(rest.trim_end_matches('{')).map_err(at)?;
            let name = w.first().and_then(|x| quoted(x)).ok_or_else(|| at("position \"name\" {".into()))?.to_string();
            if out.iter().any(|p| p.name == name) {
                return Err(at(format!("two positions are named \"{name}\"")));
            }
            cur = Some(Position {
                name,
                file: shown.clone(),
                principle: String::new(),
                source: String::new(),
                why: String::new(),
                judgement: false,
                seat: PlayerId(0),
                mulligan: false,
                until: None,
                setup: Vec::new(),
                rest: [None, None],
                top: [Vec::new(), Vec::new()],
                expects: Vec::new(),
                foe: Vec::new(),
            });
            continue;
        }
        let Some(p) = cur.as_mut() else {
            return Err(at(format!("`{line}` is outside a position")));
        };
        if line == "}" {
            if p.principle.is_empty() {
                return Err(at(format!("position \"{}\" names no principle", p.name)));
            }
            if p.expects.is_empty() {
                return Err(at(format!("position \"{}\" has no want or avoid line", p.name)));
            }
            if let Some(who) = [PlayerId(0), PlayerId(1)].into_iter().find(|w| !p.top[w.index()].is_empty() && p.rest[w.index()].is_none()) {
                return Err(at(format!("position \"{}\": top {} goes with a rest line (use library without one)", p.name, player_name(who))));
            }
            out.extend(cur.take());
            continue;
        }
        let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        let unquote = |s: &str| s.trim_matches('"').to_string();
        match key {
            "principle" => p.principle = unquote(rest),
            "source" => p.source = unquote(rest),
            "why" => p.why = unquote(rest),
            "judgement" => p.judgement = true,
            "mulligan" => p.mulligan = true,
            "seat" => p.seat = player(rest).ok_or_else(|| at("seat A or seat B".into()))?,
            "until" => p.until = Some(rest.strip_prefix("turn ").and_then(|x| x.trim().parse().ok()).ok_or_else(|| at("until turn N".into()))?),
            "only" if rest.is_empty() => p.expects.push(Expect { want: true, check: Check::Only, text: "only".into() }),
            "want" => p.expects.push(expect(true, rest).map_err(at)?),
            "avoid" => p.expects.push(expect(false, rest).map_err(at)?),
            "foe" => p.foe.push(foe(rest).map_err(at)?),
            "rest" => {
                let (who, path) = rest.split_once(':').ok_or_else(|| at("rest A: \"deck file\"".into()))?;
                let who = player(who.trim()).ok_or_else(|| at("rest A: or rest B:".into()))?;
                p.rest[who.index()] = Some(dir.join(unquote(path.trim())));
            }
            "top" => {
                let (who, list) = rest.split_once(':').ok_or_else(|| at("top A: \"Card\", 2 \"Card\"".into()))?;
                let who = player(who.trim()).ok_or_else(|| at("top A: or top B:".into()))?;
                let mut n = 1usize;
                for w in words(list).map_err(at)? {
                    match quoted(&w) {
                        Some(name) => {
                            p.top[who.index()].extend(std::iter::repeat_n(name.to_string(), n));
                            n = 1;
                        }
                        // The comma after a name is a word of its own.
                        None if w == "," => {}
                        None => n = w.parse().map_err(|_| at(format!("can't read `{w}` in a top line")))?,
                    }
                }
            }
            "seed" => return Err(at("a position takes its seed from the run".into())),
            _ => p.setup.push(line.to_string()),
        }
    }
    if let Some(p) = cur {
        return Err(format!("{shown}: position \"{}\" is not closed", p.name));
    }
    Ok(out)
}

/// The positions of files and of the `.pos` files of directories.
pub fn load(paths: &[PathBuf]) -> Result<Vec<Position>, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    for p in paths {
        if p.is_dir() {
            let mut found: Vec<PathBuf> = std::fs::read_dir(p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|f| f.extension().is_some_and(|x| x == "pos"))
                .collect();
            found.sort();
            files.extend(found);
        } else {
            files.push(p.clone());
        }
    }
    let mut out: Vec<Position> = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        for p in parse(&text, &f)? {
            if out.iter().any(|q| q.name == p.name) {
                return Err(format!("{}: a position named \"{}\" is in another file too", f.display(), p.name));
            }
            out.push(p);
        }
    }
    if out.is_empty() {
        return Err("no positions found".into());
    }
    Ok(out)
}

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn scenario_text(p: &Position, extra: &[String], seed: u64) -> String {
    let mut text = format!("scenario \"{}\" {{\n", p.name.replace('"', "'"));
    for l in p.setup.iter().chain(extra) {
        text.push_str("  ");
        text.push_str(l);
        text.push('\n');
    }
    // The scenario syntax takes a small number.
    text.push_str(&format!("  seed {}\n  run_to turn 1\n}}\n", seed & 0x3fff_ffff));
    text
}

/// The engine at the position, for one seed.
pub fn start(pool: &Arc<CardPool>, p: &Position, seed: u64) -> Result<Engine, String> {
    let err = |what: String| format!("position \"{}\": {what}", p.name);
    let parse = |text: &str| -> Result<antikythera_scenario::ast::Scenario, String> {
        antikythera_scenario::parse(text).map_err(|e| err(format!("{e:?}"))).and_then(|mut v| if v.len() == 1 { Ok(v.remove(0)) } else { Err(err("the setup lines don't make one scenario".into())) })
    };
    let mut extra: Vec<String> = Vec::new();
    if p.rest.iter().any(Option::is_some) {
        // What is already somewhere else comes out of the deck; the rest
        // is the library, shuffled by the seed, under the `top` cards.
        let placed = parse(&scenario_text(p, &[], seed))?;
        for who in [PlayerId(0), PlayerId(1)] {
            let Some(path) = &p.rest[who.index()] else { continue };
            let deck = crate::study::load_deck(pool, path).map_err(err)?;
            let mut names: Vec<String> = deck.main.iter().map(|r| pool.get(*r).name.clone()).collect();
            let mut take = |name: &str| -> Result<(), String> {
                let i = names.iter().position(|n| n == name).ok_or_else(|| err(format!("player {} has more {name} than {} holds", player_name(who), path.display())))?;
                names.swap_remove(i);
                Ok(())
            };
            for z in placed.setup.zones.iter().filter(|z| z.player == who) {
                if z.zone == Zone::Library {
                    return Err(err(format!("player {} has both a library and a rest line", player_name(who))));
                }
                for c in &z.cards {
                    // A token is no card of the list (CR 111.1).
                    if pool.lookup(&c.name).is_some_and(|def| pool.get(def).token) {
                        continue;
                    }
                    for _ in 0..c.count {
                        take(&c.name)?;
                    }
                }
            }
            for name in &p.top[who.index()] {
                take(name)?;
            }
            names.sort();
            let mut rng = mix(seed ^ (u64::from(who.0) << 32) ^ 0x5eed);
            for i in (1..names.len()).rev() {
                rng = mix(rng);
                names.swap(i, (rng % (i as u64 + 1)) as usize);
            }
            let list: Vec<String> = p.top[who.index()].iter().chain(names.iter()).map(|n| format!("\"{}\"", n.replace('"', "\\\""))).collect();
            extra.push(format!("library {}: {}", player_name(who), list.join(", ")));
        }
    }
    let mut sc = parse(&scenario_text(p, &extra, seed))?;
    // The order of a hand says nothing, and a pilot that takes the first
    // option it is shown must not pass or fail by it: each hand is put
    // in an order the seed picks.
    for z in sc.setup.zones.iter_mut().filter(|z| z.zone == Zone::Hand) {
        let mut cards: Vec<antikythera_scenario::ast::CardSpec> = Vec::new();
        for c in z.cards.drain(..) {
            for _ in 0..c.count {
                cards.push(antikythera_scenario::ast::CardSpec { count: 1, ..c.clone() });
            }
        }
        let mut rng = mix(seed ^ (u64::from(z.player.0) << 40) ^ 0x4a4d);
        for i in (1..cards.len()).rev() {
            rng = mix(rng);
            cards.swap(i, (rng % (i as u64 + 1)) as usize);
        }
        z.cards = cards;
    }
    antikythera_scenario::start_engine(pool, &sc).map_err(|f| err(format!("{f:?}")))
}

/// Every card a position's want, avoid, foe and top lines name is a
/// card: a misspelt name would make the line hold or fail for nothing.
pub fn validate(pool: &CardPool, positions: &[Position]) -> Result<(), String> {
    for p in positions {
        let check = |name: &str, line: &str| -> Result<(), String> {
            if name.starts_with("player ") {
                return if matches!(name, "player A" | "player B") { Ok(()) } else { Err(format!("position \"{}\": `{line}` names {name}; it is player A or player B", p.name)) };
            }
            pool.lookup(name).map(|_| ()).ok_or_else(|| format!("position \"{}\": `{line}` names \"{name}\", which is not a card", p.name))
        };
        let pattern = |q: &Pattern, line: &str| -> Result<(), String> {
            if !q.verb.loose() && let Some(n) = &q.name {
                check(n, line)?;
            }
            if let Some(Stack::Holds(n)) = &q.stack {
                check(n, line)?;
            }
            q.other.as_ref().map_or(Ok(()), |o| check(o, line))
        };
        for e in &p.expects {
            match &e.check {
                Check::Does(q, _) => pattern(q, &e.text)?,
                Check::Before(a, b) => {
                    pattern(a, &e.text)?;
                    pattern(b, &e.text)?;
                }
                Check::Count { name, .. } => check(name, &e.text)?,
                _ => {}
            }
        }
        for f in &p.foe {
            match f {
                Foe::Attack { names, at } => names.iter().chain(at.iter().flatten().filter(|t| !t.starts_with("player "))).try_for_each(|n| check(n, "foe attack"))?,
                Foe::Cast { name, targets, after, .. } | Foe::Activate { name, targets, after, .. } => std::iter::once(name).chain(targets).chain(after).try_for_each(|n| check(n, "foe cast"))?,
                Foe::Play { name, .. } => check(name, "foe play")?,
                Foe::Block(pairs) => pairs.iter().flat_map(|(a, b)| [a, b]).try_for_each(|n| check(n, "foe block"))?,
                Foe::Pass | Foe::AttackAll | Foe::AttackNone | Foe::BlockNone | Foe::AsPlayed => {}
            }
        }
        for n in p.top.iter().flatten() {
            check(n, "top")?;
        }
    }
    Ok(())
}

fn target_name(state: &GameState, t: &Target) -> String {
    match t {
        Target::Player(p) => format!("player {}", player_name(*p)),
        Target::Object(id) => state.name_of_or_lki(*id).to_string(),
    }
}

/// The engine's "player 1" for our "player A".
fn engine_target(name: &str) -> String {
    match name {
        "player A" => "target player 1".into(),
        "player B" => "target player 2".into(),
        n => format!("target {n}"),
    }
}

/// Follows the log and turns what the seat did into acts.
struct Watch {
    seat: PlayerId,
    from: usize,
    active: PlayerId,
    step: Step,
    acts: Vec<Act>,
    /// Permanents the seat chose to tap for mana at its last play, until
    /// the log shows it.
    mana: Vec<ObjId>,
}

impl Watch {
    fn new(state: &GameState, seat: PlayerId) -> Watch {
        Watch { seat, from: state.log.len(), active: state.active_player, step: state.step, acts: Vec::new(), mana: Vec::new() }
    }

    fn push(&mut self, verb: Verb, name: String, others: Vec<String>) {
        self.acts.push(Act { verb, name, others, active: self.active, step: self.step });
    }

    fn events(&mut self, state: &GameState) {
        let controls = |id: ObjId| state.objects.get(id).is_some_and(|o| o.controller == self.seat);
        for e in &state.log[self.from.min(state.log.len())..] {
            match e {
                Event::TurnBegin { player, .. } => self.active = *player,
                Event::StepBegin { step } => self.step = *step,
                Event::Cast { player, def, targets, .. } if *player == self.seat => {
                    let others = targets.iter().map(|t| target_name(state, t)).collect();
                    self.acts.push(Act { verb: Verb::Cast, name: state.pool.get(*def).name.clone(), others, active: self.active, step: self.step });
                }
                Event::LandPlayed { player, land, .. } if *player == self.seat => {
                    self.acts.push(Act { verb: Verb::Play, name: state.name_of_or_lki(*land).to_string(), others: Vec::new(), active: self.active, step: self.step });
                }
                Event::Attack { attacker, target } if controls(*attacker) => {
                    let others = vec![target_name(state, target)];
                    self.acts.push(Act { verb: Verb::Attack, name: state.name_of_or_lki(*attacker).to_string(), others, active: self.active, step: self.step });
                }
                Event::Block { blocker, attacker } if controls(*blocker) => {
                    self.acts.push(Act {
                        verb: Verb::Block,
                        name: state.name_of_or_lki(*attacker).to_string(),
                        others: vec![state.name_of_or_lki(*blocker).to_string()],
                        active: self.active,
                        step: self.step,
                    });
                }
                Event::Activated { obj, source, def } if controls(*obj) || controls(*source) => {
                    // Tapping for mana is not an `activate` act.
                    if let Some(at) = self.mana.iter().position(|m| m == source) {
                        self.mana.swap_remove(at);
                    } else {
                        self.acts.push(Act { verb: Verb::Activate, name: state.pool.get(*def).name.clone(), others: Vec::new(), active: self.active, step: self.step });
                    }
                }
                Event::Discard { player, card } if *player == self.seat => {
                    self.acts.push(Act { verb: Verb::Discard, name: state.name_of_or_lki(*card).to_string(), others: Vec::new(), active: self.active, step: self.step });
                }
                _ => {}
            }
        }
        self.from = state.log.len();
    }

    /// Acts that are a choice and leave no event of their own.
    fn decision(&mut self, state: &GameState, d: &Decision, c: usize) {
        let Some(choice) = d.options.get(c) else { return };
        // The log shows a mana ability's activation before the seat's
        // next play, so one still remembered here was never logged.
        if d.kind == DecisionKind::PriorityAction {
            self.mana.clear();
        }
        if let Choice::Activate { source, .. } = choice
            && mana_ability(state, choice)
        {
            self.mana.push(*source);
        }
        match (d.kind, choice) {
            (DecisionKind::Mulligan, Choice::Keep) => self.push(Verb::Keep, String::new(), Vec::new()),
            (DecisionKind::Mulligan, Choice::Mulligan) => self.push(Verb::Mulligan, String::new(), Vec::new()),
            (_, Choice::Bottom(id)) => self.push(Verb::Bottom, state.name_of(*id).to_string(), Vec::new()),
            (_, Choice::ScryBottom(ids)) => {
                for id in ids {
                    self.push(Verb::Bottom, state.name_of(*id).to_string(), Vec::new());
                }
            }
            (_, Choice::SurveilGraveyard(ids)) => {
                for id in ids {
                    self.push(Verb::Mill, state.name_of(*id).to_string(), Vec::new());
                }
            }
            (DecisionKind::YouMay { def }, Choice::Accept) => self.push(Verb::Accept, state.pool.get(def).name.clone(), Vec::new()),
            (DecisionKind::ChooseMode { .. }, _) => self.push(Verb::Mode, d.describe_option(c, state), Vec::new()),
            _ if picks(state, d, c) => self.push(Verb::Choose, d.describe_option(c, state), Vec::new()),
            _ => {}
        }
    }
}

/// Decisions that pick a card or a permanent for an effect.
fn selection(k: DecisionKind) -> bool {
    matches!(
        k,
        DecisionKind::ChooseCard
            | DecisionKind::SearchLibrary
            | DecisionKind::PutFromHand
            | DecisionKind::Edict
            | DecisionKind::ChooseSacrifice { .. }
            | DecisionKind::ChooseDiscardCost { .. }
            | DecisionKind::ChooseOption { .. }
            | DecisionKind::ChooseCopy
    )
}

/// Whether option `i` picks a card or a permanent for an effect: a
/// selection, or the card another player discards (Duress).
fn picks(state: &GameState, d: &Decision, i: usize) -> bool {
    match &d.options[i] {
        Choice::Done | Choice::Decline | Choice::Pass => false,
        // In a discard decision, only a card of another player's hand:
        // the seat's own discards are read from the log.
        Choice::Discard { card, .. } if d.kind == DecisionKind::Discard => state.objects.get(*card).is_some_and(|o| o.owner != d.player),
        _ => selection(d.kind),
    }
}

/// Tapping a permanent for mana. An `activate` line is never about it:
/// Great Hall of the Biblioplex taps for mana and also becomes a creature
/// for {5}, and only the second is a play.
fn mana_ability(state: &GameState, c: &Choice) -> bool {
    matches!(c, Choice::Activate { ability, .. } if matches!(state.pool.ability(*ability), AbilityDef::Activated(a) if a.is_mana_ability()))
}

/// Whether an object of this name can be aimed at now: a player, a
/// permanent, or something on the stack.
fn target_there(state: &GameState, name: &str) -> bool {
    name.starts_with("player ") || state.battlefield.iter().chain(state.stack.iter()).any(|id| state.name_of(*id) == name)
}

/// Whether option `i` is the kind of act `p` names with its card,
/// whatever the turn, the step and the target (attacks and blocks are
/// declared as sets and are not matched here).
pub(crate) fn option_names(p: &Pattern, state: &GameState, d: &Decision, i: usize) -> bool {
    let desc = d.describe_option(i, state);
    let named = |prefix: &str, end: &[&str]| match &p.name {
        None => desc.starts_with(prefix),
        Some(n) => desc.strip_prefix(prefix).and_then(|r| r.strip_prefix(n.as_str())).is_some_and(|r| r.is_empty() || end.iter().any(|e| r.starts_with(e))),
    };
    match p.verb {
        Verb::Cast => matches!(d.kind, DecisionKind::PriorityAction) && named("cast ", &[" "]),
        Verb::Play => matches!(d.kind, DecisionKind::PriorityAction) && named("play ", &[]),
        Verb::Activate => matches!(d.kind, DecisionKind::PriorityAction) && !mana_ability(state, &d.options[i]) && named("activate ", &[":"]),
        Verb::Discard => matches!(d.kind, DecisionKind::Discard) && !picks(state, d, i) && named("discard ", &[]),
        Verb::Bottom => matches!(d.options[i], Choice::Bottom(_)) && named("put ", &[" on the bottom"]),
        Verb::Choose => picks(state, d, i) && p.name.as_ref().is_none_or(|n| desc.contains(n.as_str())),
        Verb::Mode => matches!(d.kind, DecisionKind::ChooseMode { .. }) && p.name.as_ref().is_none_or(|n| desc.contains(n.as_str())),
        Verb::Accept => matches!(d.kind, DecisionKind::YouMay { def } if p.name.as_ref().is_none_or(|n| *n == state.pool.get(def).name)) && d.options[i] == Choice::Accept,
        Verb::Keep => d.options[i] == Choice::Keep,
        Verb::Mulligan => d.options[i] == Choice::Mulligan,
        Verb::Attack | Verb::Block | Verb::Mill => false,
    }
}

/// Whether the turn and the step are the ones `p` asks for.
fn in_time(p: &Pattern, state: &GameState) -> bool {
    let stack = |want: &Stack| match want {
        Stack::Empty => state.stack.is_empty(),
        Stack::Holds(name) => state.stack.iter().any(|id| state.name_of(*id) == name),
    };
    p.during.is_none_or(|x| x == state.active_player) && p.step.is_none_or(|s| s == state.step) && p.stack.as_ref().is_none_or(stack)
}

/// Whether taking option `i` now is the act `p` names. A spell's target
/// is chosen after the cast, so a pattern with a target fits when that
/// target is there to be aimed at.
fn option_is(p: &Pattern, state: &GameState, d: &Decision, i: usize) -> bool {
    in_time(p, state) && option_names(p, state, d, i) && p.other.as_ref().is_none_or(|t| target_there(state, t))
}

/// What a finished window shows.
pub struct Outcome {
    pub acts: Vec<Act>,
    /// Some(true): the seat won. Some(false): it lost. None: not over.
    pub won: Option<bool>,
    pub life: [i32; 2],
    /// The seat's untapped lands at the end of the window's last turn
    /// (before the next untap step).
    pub open: u32,
    /// Each player's permanents by name.
    pub board: [Vec<String>; 2],
    /// Scripted `foe cast` lines that never happened.
    pub unfired: Vec<String>,
}

fn holds(c: &Check, o: &Outcome) -> bool {
    match c {
        Check::Does(p, times) => o.acts.iter().filter(|a| p.matches(a)).count() >= *times as usize,
        Check::Before(first, second) => {
            let a = o.acts.iter().position(|x| first.matches(x));
            let b = o.acts.iter().position(|x| second.matches(x));
            matches!((a, b), (Some(a), Some(b)) if a < b)
        }
        Check::Win => o.won == Some(true),
        Check::Alive => o.won != Some(false),
        Check::Life { player, at_most, at_least } => {
            let l = o.life[player.index()];
            at_most.is_none_or(|n| l <= n) && at_least.is_none_or(|n| l >= n)
        }
        Check::Open(n) => o.open >= *n,
        Check::Count { player, name, at_most, at_least } => {
            let n = o.board[player.index()].iter().filter(|x| *x == name).count();
            at_most.is_none_or(|m| n <= m) && at_least.is_none_or(|m| n >= m)
        }
        // Judged against the position's `want` lines: see `broken`.
        Check::Only => true,
    }
}

/// The verbs that are plays: what `only` and the agreement counts are about.
fn is_play(v: Verb) -> bool {
    matches!(v, Verb::Cast | Verb::Play | Verb::Activate | Verb::Attack | Verb::Block)
}

/// How a seat's plays compare with the plays a position's `want` lines name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Agreement {
    /// Plays the `want` lines name.
    pub wanted: u32,
    /// Of those, the ones the seat made.
    pub made: u32,
    /// Plays the seat made that no `want` line names, or made more often
    /// than the line says.
    pub extra: u32,
    /// The seat's first play is the first `want` line's (or there is
    /// neither).
    pub first: bool,
}

/// Compare the seat's plays with the position's `want` lines. A `want` line
/// with `before` counts as its two plays.
pub fn agreement(p: &Position, o: &Outcome) -> Agreement {
    let mut wants: Vec<(&Pattern, u32)> = Vec::new();
    for e in p.expects.iter().filter(|e| e.want) {
        match &e.check {
            Check::Does(q, times) if is_play(q.verb) => wants.push((q, *times)),
            Check::Before(a, b) => wants.extend([a, b].into_iter().filter(|q| is_play(q.verb)).map(|q| (q, 1))),
            _ => {}
        }
    }
    let plays: Vec<&Act> = o.acts.iter().filter(|a| is_play(a.verb)).collect();
    // The attackers of one declaration, and its blocks, have no order: the
    // first of them is the first play if any line of the declaration names it.
    let declared = |v: Verb| matches!(v, Verb::Attack | Verb::Block);
    let first = match (plays.first(), wants.first()) {
        (None, _) => wants.is_empty(),
        (Some(_), None) => false,
        (Some(a), Some((q, _))) if declared(q.verb) => wants.iter().any(|(x, _)| x.verb == q.verb && x.matches(a)),
        (Some(a), Some((q, _))) => q.matches(a),
    };
    let mut out = Agreement { first, ..Agreement::default() };
    // Each play goes to the first line that names it and still has room.
    let mut room: Vec<u32> = wants.iter().map(|(_, times)| *times).collect();
    for a in plays {
        match wants.iter().enumerate().find(|(i, (q, _))| room[*i] > 0 && q.matches(a)) {
            Some((i, _)) => {
                room[i] -= 1;
                out.made += 1;
            }
            None => out.extra += 1,
        }
    }
    out.wanted = wants.iter().map(|(_, times)| *times).sum();
    out
}

/// The lines of `p` this outcome breaks.
pub fn broken(p: &Position, o: &Outcome) -> Vec<String> {
    let only = |e: &Expect| matches!(e.check, Check::Only) && agreement(p, o).extra > 0;
    p.expects.iter().filter(|e| holds(&e.check, o) != e.want || only(e)).map(|e| e.text.clone()).collect()
}

/// The scripted other seat.
struct Script<'a> {
    foe: &'a [Foe],
    cast: Vec<bool>,
    targets: VecDeque<String>,
    /// Scripted targets, attackers and blocks that could not be had.
    missed: Vec<String>,
}

impl<'a> Script<'a> {
    fn new(foe: &'a [Foe]) -> Script<'a> {
        Script { foe, cast: vec![false; foe.len()], targets: VecDeque::new(), missed: Vec::new() }
    }

    fn as_played(&self) -> bool {
        self.foe.iter().any(|f| matches!(f, Foe::AsPlayed))
    }

    /// The scripted casts, lands and activations that never came, and the
    /// targets, attackers and blocks that were not there to be had.
    fn unfired(&self) -> Vec<String> {
        self.foe.iter().zip(&self.cast).filter(|(_, done)| !**done).filter_map(|(f, _)| f.deed().map(|d| d.1.to_string())).chain(self.missed.iter().cloned()).collect()
    }

    fn choose(&mut self, state: &GameState, d: &Decision) -> Option<u32> {
        let index = |i: usize| u32::try_from(i).ok();
        match d.kind {
            DecisionKind::PriorityAction => {
                let in_order = self.as_played();
                for (k, f) in self.foe.iter().enumerate() {
                    let Some((verb, name, targets, step, after)) = f.deed() else { continue };
                    if self.cast[k] {
                        continue;
                    }
                    let on_stack = |n: &str| state.stack.iter().any(|id| state.name_of(*id) == n);
                    // A record's play waits for what it was aimed at: a spell
                    // that answered the seat's creature comes after it.
                    let now = step.is_none_or(|s| s == state.step)
                        && (!in_order || targets.iter().all(|t| target_there(state, t)))
                        && match after {
                            Some(n) => on_stack(n),
                            None => !in_order || state.stack.is_empty(),
                        };
                    let want = Pattern { verb, name: Some(name.to_string()), other: None, during: None, step: None, stack: None };
                    if now && let Some(i) = (0..d.options.len()).find(|i| option_is(&want, state, d, *i)) {
                        self.cast[k] = true;
                        self.targets = targets.iter().cloned().collect();
                        return index(i);
                    }
                    // In order: nothing later happens before this one. A
                    // response is not waited for: what it answers may
                    // never be cast.
                    if in_order && after.is_none() {
                        break;
                    }
                }
                if self.foe.iter().any(|f| matches!(f, Foe::Pass)) {
                    return d.options.iter().position(|c| *c == Choice::Pass).and_then(index);
                }
                None
            }
            DecisionKind::ChooseTarget { .. } => {
                let t = self.targets.pop_front()?;
                let want = engine_target(&t);
                let found = (0..d.options.len()).find(|i| d.describe_option(*i, state) == want);
                if found.is_none() {
                    self.missed.push(format!("target {t}"));
                }
                found.and_then(index)
            }
            DecisionKind::DeclareAttackers => {
                let eligible = Policy::eligible_attackers(d);
                let as_played = self.as_played();
                let want: Vec<ObjId> = self.foe.iter().find_map(|f| match f {
                    Foe::AttackAll => Some(eligible.clone()),
                    Foe::AttackNone => Some(Vec::new()),
                    Foe::Attack { names, .. } if as_played => Some(pick_named(state, &eligible, names)),
                    Foe::Attack { names, .. } => Some(eligible.iter().copied().filter(|id| names.iter().any(|n| n == state.name_of(*id))).collect()),
                    _ => None,
                })?;
                if as_played && let Some(names) = self.foe.iter().find_map(|f| match f {
                    Foe::Attack { names, .. } => Some(names),
                    _ => None,
                }) && want.len() < names.len()
                {
                    self.missed.push("attack".into());
                }
                Some(Policy::attack_choice(d, &want))
            }
            DecisionKind::ChooseAttackTarget { attacker } => {
                let (names, at) = self.foe.iter().find_map(|f| match f {
                    Foe::Attack { names, at } => Some((names, at)),
                    _ => None,
                })?;
                // The attackers of one name take that name's lines in turn.
                let n = state.name_of(attacker);
                let before = match &state.flow {
                    Flow::AttackTargets { chosen, .. } => chosen.iter().filter(|(id, _)| state.name_of(*id) == n).count(),
                    _ => 0,
                };
                let want = names.iter().zip(at).filter(|(x, _)| x.as_str() == n).nth(before).and_then(|(_, t)| t.as_deref());
                // A line that names no target leaves it to the seat's pilot,
                // but in a record, where it is the player.
                if want.is_none() && !self.as_played() {
                    return None;
                }
                let found = (0..d.options.len()).find(|i| match (&d.options[*i], want) {
                    (Choice::AttackTarget(Target::Player(_)), None) => true,
                    (Choice::AttackTarget(t), Some(w)) => target_name(state, t) == w,
                    _ => false,
                });
                if found.is_none() {
                    self.missed.push(format!("attack by {n}"));
                }
                found.and_then(index)
            }
            DecisionKind::DeclareBlockers => {
                let pairs: Vec<&(String, String)> = self
                    .foe
                    .iter()
                    .filter_map(|f| match f {
                        Foe::Block(p) => Some(p),
                        _ => None,
                    })
                    .flatten()
                    .collect();
                if pairs.is_empty() {
                    return self.foe.iter().any(|f| matches!(f, Foe::BlockNone)).then(|| Policy::block_choice(d, &[]));
                }
                // Each scripted pair takes a legal block of those names
                // whose blocker is still free.
                let legal = Policy::legal_blocks(d);
                let mut want: Vec<(ObjId, ObjId)> = Vec::new();
                let mut missed = Vec::new();
                for (attacker, blocker) in pairs {
                    match legal.iter().find(|l| state.name_of(l.0) == blocker && state.name_of(l.1) == attacker && !want.iter().any(|w| w.0 == l.0)) {
                        Some(pair) => want.push(*pair),
                        None => missed.push(format!("block by {blocker}")),
                    }
                }
                self.missed.extend(missed);
                Some(Policy::block_choice(d, &want))
            }
            _ => None,
        }
    }
}

/// For each name, in turn, one of `eligible` of that name not yet taken:
/// two names of one card take two of them, one name takes one.
fn pick_named(state: &GameState, eligible: &[ObjId], names: &[String]) -> Vec<ObjId> {
    let mut out: Vec<ObjId> = Vec::new();
    for n in names {
        if let Some(id) = eligible.iter().find(|id| state.name_of(**id) == n && !out.contains(id)) {
            out.push(*id);
        }
    }
    out
}

/// A seat that makes the wanted plays and refuses the unwanted ones,
/// with the rule policy for everything else.
struct Guide<'a> {
    expects: &'a [Expect],
    policy: Policy,
    targets: VecDeque<String>,
}

impl<'a> Guide<'a> {
    fn new(expects: &'a [Expect]) -> Guide<'a> {
        Guide { expects, policy: Policy::new(), targets: VecDeque::new() }
    }

    /// Patterns still to be done, in file order, and patterns to refuse.
    fn plan(&self, acts: &[Act]) -> (Vec<&'a Pattern>, Vec<&'a Pattern>) {
        let count = |p: &Pattern| acts.iter().filter(|a| p.matches(a)).count();
        let mut todo = Vec::new();
        let mut never = Vec::new();
        for e in self.expects {
            match (&e.check, e.want) {
                (Check::Does(p, times), true) if count(p) < *times as usize => todo.push(p),
                // `avoid ... times 2` allows the first.
                (Check::Does(p, times), false) if count(p) + 1 >= *times as usize => never.push(p),
                (Check::Before(a, b), true) => {
                    if count(a) == 0 {
                        todo.push(a);
                        never.push(b);
                    } else if count(b) == 0 {
                        todo.push(b);
                    }
                }
                _ => {}
            }
        }
        (todo, never)
    }

    /// With an `only` line: the wanted plays of a verb still to be made,
    /// each with how many times more.
    fn left(&self, acts: &[Act], verb: Verb) -> Vec<(&'a Pattern, usize)> {
        self.expects
            .iter()
            .filter(|e| e.want)
            .filter_map(|e| match &e.check {
                Check::Does(p, times) if p.verb == verb => Some((p, (*times as usize).saturating_sub(acts.iter().filter(|a| p.matches(a)).count()))),
                _ => None,
            })
            .collect()
    }

    fn choose(&mut self, state: &GameState, d: &Decision, acts: &[Act]) -> u32 {
        let index = |i: usize| u32::try_from(i).unwrap_or(0);
        let (todo, never) = self.plan(acts);
        let named = |p: &Pattern, n: &str| p.name.as_ref().is_none_or(|x| x == n);
        let only = self.expects.iter().any(|e| matches!(e.check, Check::Only));
        match d.kind {
            // With `only`, the declaration is the wanted one: as many
            // creatures of each name as the lines say, and no others.
            DecisionKind::DeclareAttackers if only => {
                let eligible = Policy::eligible_attackers(d);
                let mut want: Vec<ObjId> = Vec::new();
                for (p, left) in self.left(acts, Verb::Attack) {
                    for _ in 0..left {
                        if let Some(id) = eligible.iter().find(|id| named(p, state.name_of(**id)) && !want.contains(id)) {
                            want.push(*id);
                        }
                    }
                }
                return Policy::attack_choice(d, &want);
            }
            DecisionKind::DeclareBlockers if only => {
                let legal = Policy::legal_blocks(d);
                let mut want: Vec<(ObjId, ObjId)> = Vec::new();
                for (p, left) in self.left(acts, Verb::Block) {
                    for _ in 0..left {
                        let fits = |pair: &&(ObjId, ObjId)| named(p, state.name_of(pair.1)) && p.other.as_ref().is_none_or(|o| o == state.name_of(pair.0)) && !want.iter().any(|w| w.0 == pair.0);
                        if let Some(pair) = legal.iter().find(fits) {
                            want.push(*pair);
                        }
                    }
                }
                return Policy::block_choice(d, &want);
            }
            DecisionKind::ChooseTarget { .. } => {
                if let Some(t) = self.targets.pop_front() {
                    let want = engine_target(&t);
                    if let Some(i) = (0..d.options.len()).find(|i| d.describe_option(*i, state) == want) {
                        return index(i);
                    }
                }
            }
            DecisionKind::DeclareAttackers => {
                let wanted: Vec<&&Pattern> = todo.iter().filter(|p| p.verb == Verb::Attack).collect();
                // An attack refused only at one target is still an attack.
                let refused: Vec<&&Pattern> = never.iter().filter(|p| p.verb == Verb::Attack && p.other.is_none()).collect();
                if !wanted.is_empty() || !refused.is_empty() {
                    let eligible = Policy::eligible_attackers(d);
                    let base: Vec<ObjId> = if wanted.is_empty() { Policy::attack_set(state, d.player, &eligible) } else { eligible.clone() };
                    let want: Vec<ObjId> = base
                        .into_iter()
                        .filter(|id| {
                            let n = state.name_of(*id);
                            (wanted.is_empty() || wanted.iter().any(|p| named(p, n))) && !refused.iter().any(|p| named(p, n))
                        })
                        .collect();
                    return Policy::attack_choice(d, &want);
                }
            }
            DecisionKind::ChooseAttackTarget { attacker } => {
                // What the attacker attacks: the wanted planeswalker or
                // battle, never a refused one, else the player.
                let n = state.name_of(attacker);
                let aimed = |i: usize| match &d.options[i] {
                    Choice::AttackTarget(t) => Some(target_name(state, t)),
                    _ => None,
                };
                // With `only`, each line takes as many attackers of its name
                // as it says and no more: the next one goes to the next line.
                if only {
                    let chosen: &[(ObjId, Target)] = match &state.flow {
                        Flow::AttackTargets { chosen, .. } => chosen,
                        _ => &[],
                    };
                    for (p, left) in self.left(acts, Verb::Attack) {
                        let fits = |t: &Target| p.other.as_ref().map_or(matches!(t, Target::Player(_)), |o| target_name(state, t) == *o);
                        let taken = chosen.iter().filter(|(id, t)| named(p, state.name_of(*id)) && fits(t)).count();
                        if !named(p, n) || taken >= left {
                            continue;
                        }
                        if let Some(i) = (0..d.options.len()).find(|i| matches!(&d.options[*i], Choice::AttackTarget(t) if fits(t))) {
                            return index(i);
                        }
                    }
                }
                let wanted: Vec<&str> = todo.iter().filter(|p| p.verb == Verb::Attack && named(p, n)).filter_map(|p| p.other.as_deref()).collect();
                if let Some(i) = (0..d.options.len()).find(|i| aimed(*i).is_some_and(|t| wanted.contains(&t.as_str()))) {
                    return index(i);
                }
                let attacks: Vec<&&Pattern> = todo.iter().chain(never.iter()).filter(|p| p.verb == Verb::Attack && named(p, n)).collect();
                if !attacks.is_empty() {
                    let refused = |i: &usize| aimed(*i).is_some_and(|t| never.iter().any(|p| p.verb == Verb::Attack && named(p, n) && p.other.as_deref() == Some(t.as_str())));
                    // A wanted attack with no target named is at the player.
                    let player = |i: &usize| matches!(d.options[*i], Choice::AttackTarget(Target::Player(_)));
                    if let Some(i) = (0..d.options.len()).filter(|i| !refused(i)).find(player).or_else(|| (0..d.options.len()).find(|i| !refused(i))) {
                        return index(i);
                    }
                }
            }
            DecisionKind::Scry { .. } | DecisionKind::Surveil { .. } => {
                // The cards sent away are one option: the policy's set,
                // with the wanted cards added and the refused ones kept.
                let verb = if matches!(d.kind, DecisionKind::Scry { .. }) { Verb::Bottom } else { Verb::Mill };
                let set = |c: &Choice| match c {
                    Choice::ScryBottom(v) | Choice::SurveilGraveyard(v) => Some(v.clone()),
                    _ => None,
                };
                let all: Vec<ObjId> = d.options.iter().filter_map(set).max_by_key(Vec::len).unwrap_or_default();
                let base: Vec<ObjId> = d.options.get(self.policy.choose(state, d) as usize).and_then(set).unwrap_or_default();
                let names = |ps: &[&Pattern], id: ObjId| ps.iter().any(|p| p.verb == verb && named(p, state.name_of(id)));
                let mut away: Vec<ObjId> = all.into_iter().filter(|id| !names(&never, *id) && (names(&todo, *id) || base.contains(id))).collect();
                away.sort();
                let same = |c: &Choice| {
                    set(c).is_some_and(|mut v| {
                        v.sort();
                        v == away
                    })
                };
                if let Some(i) = d.options.iter().position(same) {
                    return index(i);
                }
            }
            DecisionKind::DeclareBlockers => {
                let wanted: Vec<&&Pattern> = todo.iter().filter(|p| p.verb == Verb::Block).collect();
                let refused: Vec<&&Pattern> = never.iter().filter(|p| p.verb == Verb::Block).collect();
                if !wanted.is_empty() || !refused.is_empty() {
                    let legal = Policy::legal_blocks(d);
                    let fits = |p: &Pattern, pair: &(ObjId, ObjId)| named(p, state.name_of(pair.1)) && p.other.as_ref().is_none_or(|o| o == state.name_of(pair.0));
                    let base: Vec<(ObjId, ObjId)> = if wanted.is_empty() { Policy::block_set(state, d.player, &legal) } else { legal.clone() };
                    let mut want: Vec<(ObjId, ObjId)> = Vec::new();
                    for pair in base {
                        let ok = (wanted.is_empty() || wanted.iter().any(|p| fits(p, &pair))) && !refused.iter().any(|p| fits(p, &pair));
                        // One block a blocker.
                        if ok && !want.iter().any(|w| w.0 == pair.0) {
                            want.push(pair);
                        }
                    }
                    return Policy::block_choice(d, &want);
                }
            }
            _ => {}
        }
        // Refused: an unwanted act (at its target when it names one,
        // `aim` being the target this option would be given), and a
        // wanted act whose turn, step or target has not come, which is
        // being saved for then.
        let unwanted = |i: usize, aim: Option<&str>| {
            never.iter().any(|n| {
                in_time(n, state)
                    && option_names(n, state, d, i)
                    && match (&n.other, aim) {
                        (None, _) => true,
                        (Some(t), Some(a)) => t == a,
                        (Some(t), None) => target_there(state, t),
                    }
            })
        };
        let saved = |i: usize| todo.iter().any(|p| option_names(p, state, d, i)) && !todo.iter().any(|p| option_is(p, state, d, i));
        for p in &todo {
            if let Some(i) = (0..d.options.len()).find(|i| option_is(p, state, d, *i) && !unwanted(*i, p.other.as_deref())) {
                if p.verb == Verb::Cast
                    && let Some(t) = &p.other
                {
                    self.targets = VecDeque::from([t.clone()]);
                }
                return index(i);
            }
        }
        let pick = self.policy.choose(state, d) as usize;
        // With `only`, a play no line asks for is refused too.
        let any = |verb: Verb| Pattern { verb, name: None, other: None, during: None, step: None, stack: None };
        let unasked = |i: usize| only && [Verb::Cast, Verb::Play, Verb::Activate].into_iter().any(|v| option_names(&any(v), state, d, i)) && !todo.iter().any(|p| option_names(p, state, d, i));
        let refused = |i: usize| unwanted(i, None) || saved(i) || unasked(i);
        if refused(pick) {
            // The quietest option that isn't refused.
            let quiet = |c: &Choice| matches!(c, Choice::Pass | Choice::Done | Choice::Decline);
            if let Some(i) = (0..d.options.len()).filter(|i| !refused(*i)).find(|i| quiet(&d.options[*i])).or_else(|| (0..d.options.len()).find(|i| !refused(*i))) {
                return index(i);
            }
        }
        index(pick)
    }
}

/// Who plays the seat under test.
pub enum Seat<'a> {
    Pilot(&'a str),
    Guide,
}

/// Play one position on one seed and say what the seat did.
pub fn play(pool: &Arc<CardPool>, p: &Position, seat: &Seat, foe_pilot: &str, seed: u64) -> Result<Outcome, String> {
    let mut engine = start(pool, p, seed)?;
    let err = |what: String| format!("position \"{}\": {what}", p.name);
    let mut pilot_agent: Option<Box<dyn Agent>> = match seat {
        Seat::Pilot(name) => Some(pilot::by_name(name, mix(seed ^ 0x51)).ok_or_else(|| err(format!("unknown pilot {name}")))?),
        Seat::Guide => None,
    };
    let mut guide = Guide::new(&p.expects);
    let mut watch = Watch::new(engine.state(), p.seat);
    let untapped = |state: &GameState| u32::try_from(state.permanents_of(p.seat).filter(|id| !state.objects[*id].tapped && state.characteristics(*id).is_some_and(|c| c.is_land())).count()).unwrap_or(0);
    let mut open = untapped(engine.state());
    let mut unfired = Vec::new();
    if p.mulligan {
        let d = Decision { player: p.seat, kind: DecisionKind::Mulligan, options: vec![Choice::Keep, Choice::Mulligan], labels: Vec::new() };
        let c = match pilot_agent.as_mut() {
            Some(a) => a.choose_in(&engine, &d),
            None => guide.choose(engine.state(), &d, &[]),
        };
        watch.decision(engine.state(), &d, c as usize);
    } else {
        let mut other = pilot::by_name(foe_pilot, mix(seed ^ 0xf0e)).ok_or_else(|| err(format!("unknown pilot {foe_pilot}")))?;
        let mut script = Script::new(&p.foe);
        let until = p.until.unwrap_or(engine.state().turn_number);
        let mut steps = 0u32;
        loop {
            watch.events(engine.state());
            let d = match engine.current() {
                StepResult::Over(_) => break,
                StepResult::Decision(d) => d.clone(),
            };
            if engine.state().turn_number > until {
                break;
            }
            // The lands open at the last decision of the window: the
            // next turn's untap step comes before its first decision.
            open = untapped(engine.state());
            steps += 1;
            if steps > MAX_STEPS {
                return Err(err(format!("the window did not close in {MAX_STEPS} decisions")));
            }
            let c = if d.player == p.seat {
                let c = match pilot_agent.as_mut() {
                    Some(a) => a.choose_in(&engine, &d),
                    None => guide.choose(engine.state(), &d, &watch.acts),
                };
                watch.decision(engine.state(), &d, c as usize);
                c
            } else {
                match script.choose(engine.state(), &d) {
                    Some(c) => c,
                    None => other.choose_in(&engine, &d),
                }
            };
            engine.step(c).map_err(|e| err(format!("illegal choice: {e}")))?;
            if engine.state().turn_number <= until {
                open = untapped(engine.state());
            }
        }
        watch.events(engine.state());
        unfired = script.unfired();
    }
    let state = engine.state();
    let won = match engine.current() {
        StepResult::Over(GameResult::Win { winner }) => Some(*winner == p.seat),
        _ => None,
    };
    let board = [PlayerId(0), PlayerId(1)].map(|q| state.permanents_of(q).map(|id| state.name_of(id).to_string()).collect::<Vec<String>>());
    Ok(Outcome { acts: watch.acts, won, life: [state.player(PlayerId(0)).life, state.player(PlayerId(1)).life], open, board, unfired })
}

/// Print the board each position starts from.
pub fn show(pool: &Arc<CardPool>, positions: &[Position], seed: u64) -> Result<(), String> {
    for p in positions {
        let engine = start(pool, p, mix(seed))?;
        let state = engine.state();
        println!("{} ({})", p.name, p.file);
        println!("    turn {}, player {} to act, {:?}; the seat is {}", state.turn_number, player_name(state.active_player), state.step, player_name(p.seat));
        crate::diag::board(state, ["A", "B"]);
        for e in &p.expects {
            println!("    {}", e.text);
        }
        println!();
    }
    Ok(())
}

/// The seat's acts as a line of text: what a reader sees it did. An
/// act on the other player's turn says in which step.
pub fn told(acts: &[Act], seat: PlayerId) -> String {
    if acts.is_empty() {
        return "nothing".into();
    }
    let when = |a: &Act| if a.active == seat { String::new() } else { format!(" (their {})", antikythera_scenario::ast::step_name(a.step)) };
    // Attackers of one declaration read as one act.
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < acts.len() {
        if acts[i].verb == Verb::Attack {
            let mut names = Vec::new();
            while i < acts.len() && acts[i].verb == Verb::Attack {
                // The player is the usual target and is left unsaid.
                names.push(match acts[i].others.first() {
                    Some(t) if !t.starts_with("player ") => format!("{} at {t}", acts[i].name),
                    _ => acts[i].name.clone(),
                });
                i += 1;
            }
            out.push(format!("attack with {}", names.join(", ")));
        } else {
            out.push(format!("{}{}", acts[i].text(), when(&acts[i])));
            i += 1;
        }
    }
    out.join("; ")
}

#[derive(Serialize, Clone)]
pub struct Row {
    pub name: String,
    pub file: String,
    pub principle: String,
    pub source: String,
    pub why: String,
    pub judgement: bool,
    pub wants: Vec<String>,
    /// Seeds on which every line held, of `runs`.
    pub passes: u32,
    pub runs: u32,
    /// The lines broken on the first seed that broke any, and what the
    /// pilot did there (on the first seed, when it passed them all).
    pub broken: Vec<String>,
    pub did: String,
    pub error: Option<String>,
    /// For a position with an `only` line: its plays against the wanted
    /// ones, summed over the seeds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreement: Option<Agreed>,
}

/// [`Agreement`] summed over runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Agreed {
    pub runs: u32,
    /// Runs in which the seat made the wanted plays and no others.
    pub exact: u32,
    /// Runs in which its first play was the first wanted one.
    pub first: u32,
    pub wanted: u32,
    pub made: u32,
    pub extra: u32,
}

impl Agreed {
    fn add(&mut self, a: Agreement) {
        self.runs += 1;
        self.exact += u32::from(a.made == a.wanted && a.extra == 0);
        self.first += u32::from(a.first);
        self.wanted += a.wanted;
        self.made += a.made;
        self.extra += a.extra;
    }

    fn sum(&mut self, o: &Agreed) {
        self.runs += o.runs;
        self.exact += o.exact;
        self.first += o.first;
        self.wanted += o.wanted;
        self.made += o.made;
        self.extra += o.extra;
    }

    /// "62% of turns the same, first play 71%, 80% of the wanted plays made, 0.4 other plays a turn".
    pub fn told(&self) -> String {
        let pct = |a: u32, b: u32| if b == 0 { 100.0 } else { 100.0 * f64::from(a) / f64::from(b) };
        format!("{:.0}% of runs the same plays, first play the same in {:.0}%, {:.0}% of the wanted plays made, {:.2} other plays a run", pct(self.exact, self.runs), pct(self.first, self.runs), pct(self.made, self.wanted), f64::from(self.extra) / f64::from(self.runs.max(1)))
    }
}

#[derive(Serialize)]
pub struct Report {
    pub pilot: String,
    pub foe: String,
    pub seeds: u32,
    pub seed: u64,
    pub positions: usize,
    /// Positions passed on every seed, on some, on none.
    pub always: usize,
    pub sometimes: usize,
    pub never: usize,
    /// Mean share of seeds passed, in percent.
    pub score: f64,
    pub by_principle: Vec<(String, usize, f64)>,
    /// The positions with an `only` line, by principle: how the seat's
    /// plays compare with the wanted ones.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub agreement: Vec<(String, usize, Agreed)>,
    pub rows: Vec<Row>,
}

/// Play every position on `seeds` seeds.
pub fn run(pool: &Arc<CardPool>, positions: &[Position], seat: &Seat, foe_pilot: &str, seeds: u32, seed: u64) -> Report {
    let rows: Vec<Row> = positions
        .par_iter()
        .map(|p| {
            let mut row = Row {
                name: p.name.clone(),
                file: p.file.clone(),
                principle: p.principle.clone(),
                source: p.source.clone(),
                why: p.why.clone(),
                judgement: p.judgement,
                wants: p.expects.iter().map(|e| e.text.clone()).collect(),
                passes: 0,
                runs: 0,
                broken: Vec::new(),
                did: String::new(),
                error: None,
                agreement: None,
            };
            let counted = p.expects.iter().any(|e| matches!(e.check, Check::Only));
            for k in 0..seeds {
                let s = mix(seed.wrapping_add(u64::from(k)));
                let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| play(pool, p, seat, foe_pilot, s))).unwrap_or_else(|_| Err(format!("position \"{}\": the engine or the pilot panicked", p.name)));
                row.runs += 1;
                match out {
                    // A scripted cast the guide's game never saw: the
                    // position's script does not work as written.
                    Ok(o) if matches!(seat, Seat::Guide) && !o.unfired.is_empty() && o.won.is_none() => {
                        row.error.get_or_insert(format!("position \"{}\": foe cast {} never happened", p.name, o.unfired.join(", ")));
                    }
                    Ok(o) => {
                        if counted {
                            row.agreement.get_or_insert_with(Agreed::default).add(agreement(p, &o));
                        }
                        let b = broken(p, &o);
                        if b.is_empty() {
                            row.passes += 1;
                            if row.did.is_empty() {
                                row.did = told(&o.acts, p.seat);
                            }
                        } else if row.broken.is_empty() {
                            row.broken = b;
                            row.did = told(&o.acts, p.seat);
                        }
                    }
                    Err(e) => {
                        row.error.get_or_insert(e);
                    }
                }
            }
            row
        })
        .collect();
    let share = |r: &Row| if r.runs == 0 { 0.0 } else { f64::from(r.passes) / f64::from(r.runs) };
    let mut principles: Vec<String> = Vec::new();
    for r in &rows {
        if !principles.contains(&r.principle) {
            principles.push(r.principle.clone());
        }
    }
    let agreement: Vec<(String, usize, Agreed)> = principles
        .iter()
        .filter_map(|name| {
            let of: Vec<&Agreed> = rows.iter().filter(|r| r.principle == *name).filter_map(|r| r.agreement.as_ref()).collect();
            let mut sum = Agreed::default();
            of.iter().for_each(|a| sum.sum(a));
            (!of.is_empty()).then(|| (name.clone(), of.len(), sum))
        })
        .collect();
    let by_principle = principles
        .into_iter()
        .map(|name| {
            let of: Vec<&Row> = rows.iter().filter(|r| r.principle == name).collect();
            let mean = of.iter().map(|r| share(r)).sum::<f64>() / of.len().max(1) as f64;
            (name, of.len(), 100.0 * mean)
        })
        .collect();
    Report {
        pilot: match seat {
            Seat::Pilot(n) => (*n).to_string(),
            Seat::Guide => "guide".into(),
        },
        foe: foe_pilot.to_string(),
        seeds,
        seed,
        positions: rows.len(),
        always: rows.iter().filter(|r| r.passes == r.runs && r.error.is_none()).count(),
        sometimes: rows.iter().filter(|r| r.passes > 0 && r.passes < r.runs).count(),
        never: rows.iter().filter(|r| r.passes == 0).count(),
        score: 100.0 * rows.iter().map(share).sum::<f64>() / rows.len().max(1) as f64,
        by_principle,
        agreement,
        rows,
    }
}

pub fn print(r: &Report, verbose: bool) {
    println!("{} positions, pilot {}, {} seeds each: {} passed on every seed, {} on some, {} on none; mean {:.0}%", r.positions, r.pilot, r.seeds, r.always, r.sometimes, r.never, r.score);
    println!();
    for (name, n, mean) in &r.by_principle {
        println!("  {name:<28} {n:>2} positions  {mean:>5.0}%");
    }
    if !r.agreement.is_empty() {
        println!();
        println!("against the plays that were made:");
        for (name, n, a) in &r.agreement {
            println!("  {name:<28} {n:>2} positions  {}", a.told());
        }
    }
    for (name, _, _) in &r.by_principle {
        println!();
        println!("{name}");
        for row in r.rows.iter().filter(|x| x.principle == *name) {
            let mark = if row.error.is_some() {
                "ERROR"
            } else if row.passes == row.runs {
                "pass"
            } else if row.passes == 0 {
                "FAIL"
            } else {
                "mixed"
            };
            println!("  {mark:<5} {}/{}  {}{}", row.passes, row.runs, row.name, if row.judgement { "  (judgement)" } else { "" });
            if let Some(e) = &row.error {
                println!("          {e}");
            }
            if row.passes < row.runs || verbose {
                if !row.broken.is_empty() {
                    println!("          broke: {}", row.broken.join("; "));
                }
                println!("          did:   {}", row.did);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_read() {
        let text = "position \"p\" {\n  principle tempo\n  source \"somewhere\"\n  battlefield A: 2 \"Mountain\"\n  hand A: \"Shock\"\n  until turn 3\n  want cast \"Shock\" at player B during A\n  avoid attack\n  want cast \"Shock\" before play \"Mountain\"\n  want block \"Hill Giant\" with \"Grizzly Bears\"\n  want life B <= 18\n  foe cast \"Shock\" at \"Grizzly Bears\"\n  foe attack \"Hill Giant\", \"Grizzly Bears\"\n}\n";
        let p = parse(text, Path::new("x.pos")).expect("parses");
        assert_eq!(p.len(), 1);
        let p = &p[0];
        assert_eq!((p.principle.as_str(), p.until, p.setup.len(), p.expects.len(), p.foe.len()), ("tempo", Some(3), 2, 5, 2));
        let Check::Does(pat, 1) = &p.expects[0].check else { panic!("a plain want") };
        assert_eq!((pat.verb, pat.name.as_deref(), pat.other.as_deref(), pat.during), (Verb::Cast, Some("Shock"), Some("player B"), Some(PlayerId(0))));
        assert!(matches!(&p.expects[1].check, Check::Does(Pattern { verb: Verb::Attack, name: None, .. }, 1)) && !p.expects[1].want);
        assert!(matches!(&p.expects[2].check, Check::Before(a, b) if a.verb == Verb::Cast && b.verb == Verb::Play));
        assert!(matches!(&p.expects[3].check, Check::Does(Pattern { verb: Verb::Block, other: Some(o), .. }, 1) if o == "Grizzly Bears"));
        assert!(matches!(&p.foe[1], Foe::Attack { names, at } if names.len() == 2 && at == &[None, None]));
        // A position needs a principle and something to check.
        assert!(parse("position \"p\" {\n  battlefield A: \"Mountain\"\n  want keep\n}\n", Path::new("x.pos")).is_err());
        assert!(parse("position \"p\" {\n  principle tempo\n}\n", Path::new("x.pos")).is_err());
    }

    /// A script that is the record of a turn: the other seat's land, spell
    /// and attack come as they were made, a creature named once is one
    /// creature and not every creature of that name, and `only` holds the
    /// seat to the plays its `want` lines name.
    #[test]
    fn a_recorded_turn_is_replayed_and_only_its_plays_pass() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let text = "position \"rec\" {\n  principle real\n  seat A\n  battlefield A: \"Mountain\", \"Hill Giant\"\n  battlefield B: \"Forest\", 2 \"Grizzly Bears\"\n  hand B: \"Forest\", \"Grizzly Bears\"\n  library B: 5 \"Forest\"\n  start turn 4 B upkeep\n  foe pass\n  foe as played\n  foe play \"Forest\" in precombat_main\n  foe cast \"Grizzly Bears\" in precombat_main\n  foe attack \"Grizzly Bears\"\n  want block \"Grizzly Bears\" with \"Hill Giant\"\n  only\n}\n";
        let p = parse(text, Path::new("x.pos")).expect("parses").remove(0);
        validate(&pool, std::slice::from_ref(&p)).expect("every name is a card");
        assert!(matches!(p.foe.as_slice(), [Foe::Pass, Foe::AsPlayed, Foe::Play { .. }, Foe::Cast { step: Some(Step::PrecombatMain), .. }, Foe::Attack { .. }]));
        let o = play(&pool, &p, &Seat::Guide, "skilled-fast", 1).expect("plays");
        assert!(broken(&p, &o).is_empty() && o.unfired.is_empty(), "{:?} {:?} {}", broken(&p, &o), o.unfired, told(&o.acts, p.seat));
        let count = |who: usize, name: &str| o.board[who].iter().filter(|n| *n == name).count();
        // The land was played and the third Bears cast; one Bears attacked
        // (two would have got 2 damage past the one blocker) and died to
        // the Giant.
        assert_eq!((count(1, "Forest"), count(1, "Grizzly Bears"), o.life[0]), (2, 2, 20));
        assert_eq!(agreement(&p, &o), Agreement { wanted: 1, made: 1, extra: 0, first: true });
        // The same turn judged against a record in which the seat did not
        // block: the block is a play nobody made.
        let other = parse(&text.replace("  want block \"Grizzly Bears\" with \"Hill Giant\"\n", ""), Path::new("x.pos")).expect("parses").remove(0);
        assert_eq!(broken(&other, &o), vec!["only".to_string()]);
        assert_eq!(agreement(&other, &o), Agreement { wanted: 0, made: 0, extra: 1, first: false });
        // And the guide, held to that record, lets the Bears through.
        let o = play(&pool, &other, &Seat::Guide, "skilled-fast", 1).expect("plays");
        assert!(broken(&other, &o).is_empty());
        assert_eq!(o.life[0], 18);
    }

    /// A recorded response waits for the spell it answered, and when that
    /// spell is never cast the rest of the script still happens.
    #[test]
    fn a_recorded_response_answers_its_spell_and_is_not_waited_for() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let text = "position \"resp\" {\n  principle real\n  battlefield A: 2 \"Forest\"\n  hand A: \"Grizzly Bears\"\n  battlefield B: 3 \"Island\", \"Mountain\"\n  hand B: \"Cancel\", \"Shock\"\n  start turn 3 A precombat_main\n  foe pass\n  foe as played\n  foe cast \"Cancel\" at \"Grizzly Bears\" in precombat_main after \"Grizzly Bears\"\n  foe cast \"Shock\" at player A in end\n  want cast \"Grizzly Bears\"\n  only\n}\n";
        let p = parse(text, Path::new("x.pos")).expect("parses").remove(0);
        let o = play(&pool, &p, &Seat::Guide, "skilled-fast", 1).expect("plays");
        assert!(broken(&p, &o).is_empty() && o.unfired.is_empty(), "{:?} {:?}", broken(&p, &o), o.unfired);
        // Countered, and the Shock came at the end of the turn.
        assert!(!o.board[0].iter().any(|n| n == "Grizzly Bears"));
        assert_eq!(o.life[0], 18);
        // The seat casts nothing: there is nothing to counter, and the
        // Shock still comes.
        let quiet = parse(&text.replace("  want cast \"Grizzly Bears\"\n", ""), Path::new("x.pos")).expect("parses").remove(0);
        let o = play(&pool, &quiet, &Seat::Guide, "skilled-fast", 1).expect("plays");
        assert!(o.acts.is_empty(), "{}", told(&o.acts, quiet.seat));
        assert_eq!((o.life[0], o.unfired.clone()), (18, vec!["Cancel".to_string()]));
    }

    /// A pilot is told by its acts: the guide burns the player out where
    /// the position wants it and the checks see that it did.
    #[test]
    fn the_guide_makes_the_wanted_play() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let text = "position \"burn\" {\n  principle racing\n  life B 2\n  battlefield A: \"Mountain\"\n  battlefield B: \"Grizzly Bears\"\n  hand A: \"Shock\"\n  start turn 3 A precombat_main\n  want cast \"Shock\" at player B\n  avoid cast \"Shock\" at \"Grizzly Bears\"\n  want win\n}\n";
        let p = parse(text, Path::new("x.pos")).expect("parses").remove(0);
        let o = play(&pool, &p, &Seat::Guide, "skilled-fast", 1).expect("plays");
        assert!(broken(&p, &o).is_empty(), "{:?} {}", broken(&p, &o), told(&o.acts, p.seat));
        assert_eq!(o.won, Some(true));
        // The same acts break a position that wants the creature shot.
        let other = parse(&text.replace("want cast \"Shock\" at player B", "want cast \"Shock\" at \"Grizzly Bears\"").replace("avoid cast \"Shock\" at \"Grizzly Bears\"", "avoid win"), Path::new("x.pos")).expect("parses").remove(0);
        assert_eq!(broken(&other, &o).len(), 2);
    }

    /// A misspelt card in a line that would hold for nothing is refused,
    /// an attack is told by its target, and the lands counted as open are
    /// the ones open before the next untap step.
    #[test]
    fn names_targets_and_open_lands() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let text = "position \"p\" {\n  principle tempo\n  battlefield A: \"Hill Giant\", 4 \"Island\"\n  hand A: \"Inspiration\"\n  battlefield B: 2 \"Mountain\"\n  start turn 9 A precombat_main\n  until turn 10\n  foe pass\n  want attack \"Hill Giant\" at player B\n  avoid attack \"Hill Giant\" at player A\n  want cast \"Inspiration\" during B in end\n  avoid open 1\n}\n";
        let p = parse(text, Path::new("x.pos")).expect("parses");
        validate(&pool, &p).expect("names are cards");
        let o = play(&pool, &p[0], &Seat::Guide, "skilled-fast", 1).expect("plays");
        assert!(broken(&p[0], &o).is_empty(), "{:?} {}", broken(&p[0], &o), told(&o.acts, p[0].seat));
        // Inspiration at their end step tapped all four Islands, and they
        // untap before the window's last look.
        assert_eq!(o.open, 0);
        for (bad, good) in [("avoid open 1", "avoid cast \"Inspirtion\""), ("avoid open 1", "want count B \"Mountan\" <= 2"), ("foe pass", "foe cast \"Shok\""), ("at player A", "at \"No Such Planeswalker\"")] {
            let q = parse(&text.replace(bad, good), Path::new("x.pos")).expect("parses");
            assert!(validate(&pool, &q).is_err(), "{good}");
        }
    }

    /// Tapping a permanent for mana is not what an `activate` line asks
    /// for. Great Hall of the Biblioplex taps for mana and, for {5},
    /// becomes a creature that can block: the guide does the second, and
    /// a seat that does the first has activated nothing.
    #[test]
    fn tapping_for_mana_is_not_an_activation() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let hall = "Great Hall of the Biblioplex";
        let text = format!(
            "position \"hall\" {{\n  principle combat\n  life A 6\n  battlefield A: 5 \"Island\", \"{hall}\"\n  library A: 10 \"Island\"\n  battlefield B: \"Sazh's Chocobo\" with 6 +1/+1\n  library B: 10 \"Forest\"\n  start turn 12 B precombat_main\n  foe pass\n  foe attack all\n  want activate \"{hall}\"\n  want block \"Sazh's Chocobo\" with \"{hall}\"\n  want alive\n}}\n"
        );
        let p = parse(&text, Path::new("x.pos")).expect("parses").remove(0);
        let o = play(&pool, &p, &Seat::Guide, "skilled-fast", 1).expect("plays");
        assert!(broken(&p, &o).is_empty(), "{:?} {}", broken(&p, &o), told(&o.acts, p.seat));

        let mut engine = start(&pool, &p, 1).expect("starts");
        let mut watch = Watch::new(engine.state(), p.seat);
        let Check::Does(wanted, _) = &p.expects[0].check else { panic!("a plain want") };
        // The seat's first chance to act, in the other player's main phase.
        let d = loop {
            let StepResult::Decision(d) = engine.current() else { panic!("the game goes on") };
            let d = d.clone();
            if d.player == p.seat {
                break d;
            }
            let pass = d.options.iter().position(|c| *c == Choice::Pass).expect("can pass");
            engine.step(u32::try_from(pass).unwrap()).expect("a legal choice");
        };
        let of_hall = |state: &GameState, c: &Choice| matches!(c, Choice::Activate { source, .. } if state.name_of(*source) == hall);
        let tap = d.options.iter().position(|c| of_hall(engine.state(), c) && mana_ability(engine.state(), c)).expect("the Hall taps for mana");
        let animate = d.options.iter().position(|c| of_hall(engine.state(), c) && !mana_ability(engine.state(), c)).expect("the Hall becomes a creature");
        assert!(!option_names(wanted, engine.state(), &d, tap));
        assert!(option_names(wanted, engine.state(), &d, animate));
        watch.decision(engine.state(), &d, tap);
        engine.step(u32::try_from(tap).unwrap()).expect("a legal choice");
        // The colour of the mana, and whatever else the ability asks.
        let mut asked = 0;
        loop {
            let StepResult::Decision(d) = engine.current() else { panic!("the game goes on") };
            if d.player != p.seat || d.kind == DecisionKind::PriorityAction {
                break;
            }
            let d = d.clone();
            watch.decision(engine.state(), &d, 0);
            engine.step(0).expect("a legal choice");
            asked += 1;
        }
        assert!(asked > 0, "the any-colour ability asks for a colour");
        watch.events(engine.state());
        let hall_tapped = engine.state().permanents_of(p.seat).any(|id| engine.state().name_of(id) == hall && engine.state().objects[id].tapped);
        assert!(hall_tapped);
        // The log did show the activation, and the watch took it for the
        // mana ability it was.
        let logged = engine.state().log.iter().filter(|e| matches!(e, Event::Activated { def, .. } if engine.state().pool.get(*def).name == hall)).count();
        assert_eq!(logged, 1);
        assert!(watch.mana.is_empty());
        assert!(!watch.acts.iter().any(|a| a.verb == Verb::Activate), "{}", told(&watch.acts, p.seat));
        // Making it a creature afterwards is still seen.
        let StepResult::Decision(d) = engine.current() else { panic!("the game goes on") };
        let d = d.clone();
        let animate = d.options.iter().position(|c| of_hall(engine.state(), c) && !mana_ability(engine.state(), c)).expect("the Hall becomes a creature");
        watch.decision(engine.state(), &d, animate);
        engine.step(u32::try_from(animate).unwrap()).expect("a legal choice");
        loop {
            let StepResult::Decision(d) = engine.current() else { panic!("the game goes on") };
            if d.player != p.seat || d.kind == DecisionKind::PriorityAction {
                break;
            }
            let d = d.clone();
            watch.decision(engine.state(), &d, 0);
            engine.step(0).expect("a legal choice");
        }
        watch.events(engine.state());
        assert_eq!(watch.acts.iter().filter(|a| a.verb == Verb::Activate && a.name == hall).count(), 1, "{}", told(&watch.acts, p.seat));
    }

    /// `accept` is the optional thing a card offers as it is played, here
    /// the 2 life of an untapped Sacred Foundry with a one-mana spell in
    /// hand. The rule policy pays. The reference player pays too unless a
    /// line refuses that card's offer, and a seat that pays is seen to.
    #[test]
    fn an_optional_payment_can_be_refused() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let foundry = "Sacred Foundry";
        let with = |lines: &str| {
            let text = format!(
                "position \"shock\" {{\n  principle life as a resource\n  hand A: \"{foundry}\", \"Burst Lightning\"\n  library A: 10 \"Mountain\"\n  library B: 10 \"Forest\"\n  start turn 1 A precombat_main\n  want play \"{foundry}\"\n{lines}}}\n"
            );
            parse(&text, Path::new("x.pos")).expect("parses").remove(0)
        };
        let paid = |o: &Outcome| o.acts.iter().filter(|a| a.verb == Verb::Accept && a.name == foundry).count();
        let refuse = format!("  avoid accept \"{foundry}\"\n  want life A >= 20\n");
        for seed in 1..=4 {
            // Refused by name, or whatever the card: the land enters
            // tapped and no life is paid.
            for lines in [refuse.as_str(), "  avoid accept\n  want life A >= 20\n"] {
                let p = with(lines);
                let o = play(&pool, &p, &Seat::Guide, "skilled-fast", seed).expect("plays");
                assert!(broken(&p, &o).is_empty(), "{:?} {}", broken(&p, &o), told(&o.acts, p.seat));
                assert_eq!((paid(&o), o.life[0]), (0, 20), "{}", told(&o.acts, p.seat));
            }
            // Another card's offer refused, or this one wanted: it pays.
            for lines in ["  avoid accept \"Steam Vents\"\n  want life A <= 18\n".to_string(), format!("  want accept \"{foundry}\"\n  want life A <= 18\n")] {
                let p = with(&lines);
                let o = play(&pool, &p, &Seat::Guide, "skilled-fast", seed).expect("plays");
                assert!(broken(&p, &o).is_empty(), "{:?} {}", broken(&p, &o), told(&o.acts, p.seat));
                assert_eq!((paid(&o), o.life[0]), (1, 18), "{}", told(&o.acts, p.seat));
            }
            // A pilot that pays breaks the line that refuses it.
            let p = with(&refuse);
            let o = play(&pool, &p, &Seat::Pilot("skilled-fast"), "skilled-fast", seed).expect("plays");
            assert_eq!((paid(&o), o.life[0]), (1, 18), "{}", told(&o.acts, p.seat));
            assert_eq!(broken(&p, &o), vec![format!("avoid accept \"{foundry}\""), "want life A >= 20".to_string()]);
        }
    }

    /// The default pilot makes a play before its land where the play
    /// gains from it: Tablet of Discovery, whose milled land is then the
    /// land drop; a warp or a crew that the land's trigger then sees.
    /// Without the order rule and the search for a win this turn (`-noOK`)
    /// it plays the land first in each.
    #[test]
    fn the_default_pilot_puts_these_plays_before_its_land() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let all = load(&[Path::new(env!("CARGO_MANIFEST_DIR")).join("positions")]).expect("positions load");
        for name in ["Tablet of Discovery before the land, for the land it mills", "Warp before the first Passage trigger", "Crew before the land that doubles Worldwagon"] {
            let p = all.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no position {name}"));
            for seed in 1..=3 {
                let o = play(&pool, p, &Seat::Pilot("skilled"), "skilled", seed).expect("plays");
                assert!(broken(p, &o).is_empty(), "{name}, seed {seed}: {:?} {}", broken(p, &o), told(&o.acts, p.seat));
                let o = play(&pool, p, &Seat::Pilot("skilled-noOK"), "skilled", seed).expect("plays");
                assert!(!broken(p, &o).is_empty(), "{name}, seed {seed}, land first: {}", told(&o.acts, p.seat));
            }
        }
    }

    /// A win this turn that takes three spells on one creature: the
    /// search for a kill (`search.rs`, `kill_step`) finds it, and the
    /// lookahead alone (`-noK`) casts one pump and stops.
    #[test]
    fn the_default_pilot_finds_a_kill_that_takes_several_spells() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let all = load(&[Path::new(env!("CARGO_MANIFEST_DIR")).join("positions")]).expect("positions load");
        let name = "Three pumps on the creature they can't block";
        let p = all.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no position {name}"));
        let (mut with, mut without) = (0, 0);
        for seed in 1..=6 {
            let o = play(&pool, p, &Seat::Pilot("skilled"), "skilled", seed).expect("plays");
            with += u32::from(broken(p, &o).is_empty());
            let o = play(&pool, p, &Seat::Pilot("skilled-noK"), "skilled", seed).expect("plays");
            without += u32::from(broken(p, &o).is_empty());
        }
        assert!(with >= 5, "the kill was found on {with} of 6 seeds");
        assert_eq!(without, 0, "without the search the kill was found on {without} of 6 seeds");
    }

    /// A line that wins only if they don't block is dropped when they do:
    /// the pilot does not go on to sacrifice its creature for damage that
    /// no longer wins.
    #[test]
    fn a_kill_the_other_player_blocked_is_given_up() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let all = load(&[Path::new(env!("CARGO_MANIFEST_DIR")).join("positions")]).expect("positions load");
        let name = "A win they blocked is not finished with the cards that were for it";
        let p = all.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no position {name}"));
        // The lookahead takes the 13 damage for its own sake on about one
        // seed in twenty; following the dead line did it on every seed.
        let kept = (1..=8).filter(|seed| broken(p, &play(&pool, p, &Seat::Pilot("skilled"), "skilled", *seed).expect("plays")).is_empty()).count();
        assert!(kept >= 6, "the creature was kept on {kept} of 8 seeds");
    }

    /// A control deck plays by its role's rules (`policy.rs`, `control`)
    /// and another deck does not. The rule policy alone makes each of
    /// these plays, and none of them without the role (`-noR`). The
    /// default pilot's lookahead made Great Hall a creature before; the
    /// Monastery it uses only with the rule.
    #[test]
    fn a_control_deck_plays_by_its_role() {
        use crate::role::{self, Role};
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let all = load(&[Path::new(env!("CARGO_MANIFEST_DIR")).join("positions")]).expect("positions load");
        let find = |name: &str| all.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no position {name}"));
        let passes = |p: &Position, pilot: &'static str, seed: u64| {
            let o = play(&pool, p, &Seat::Pilot(pilot), "skilled", seed).expect("plays");
            (broken(p, &o).is_empty(), told(&o.acts, p.seat))
        };
        let monastery = "Cori Mountain Monastery with mana that would go unused";
        for name in [
            "Great Hall becomes a creature at their end step",
            "An instant that draws waits for their end step",
            "Day of Judgment waits for more than one small creature",
            monastery,
        ] {
            let p = find(name);
            for seed in 1..=3 {
                let (ok, did) = passes(p, "skilled-fast", seed);
                assert!(ok, "{name}, seed {seed}: {did}");
                let (ok, did) = passes(p, "skilled-fast-noR", seed);
                assert!(!ok, "{name}, seed {seed}, without the role: {did}");
            }
        }
        for seed in 1..=3 {
            let (ok, did) = passes(find(monastery), "skilled", seed);
            assert!(ok, "seed {seed}: {did}");
            let (ok, did) = passes(find(monastery), "skilled-noR", seed);
            assert!(!ok, "seed {seed}, without the role: {did}");
        }

        // The wait for the end step has one exception: the draw that may
        // find this turn's land.
        for seed in 1..=3 {
            let (ok, did) = passes(find("A control deck still digs for the land it lacks"), "skilled-fast", seed);
            assert!(ok, "seed {seed}: {did}");
        }

        // The role is read from the registered lists the positions deal.
        let hall = find("Great Hall becomes a creature at their end step");
        let engine = start(&pool, hall, 1).expect("starts");
        assert_eq!(role::of(engine.state(), hall.seat), Role::Control);
        assert_eq!(role::of(engine.state(), engine.state().opponent(hall.seat)), Role::Midrange);

        // One board, two decks: with 26 spells and no creature behind it
        // Great Hall is a control deck's, with 26 creatures it is not, and
        // only the first uses the mana left at the end step.
        let deck = |spells: &str| {
            let text = format!(
                "position \"hall\" {{\n  principle mana and tempo\n  battlefield A: 5 \"Island\", \"Great Hall of the Biblioplex\"\n  hand A: \"Island\"\n  library A: 14 \"Island\", 26 \"{spells}\"\n  battlefield B: 4 \"Forest\" tapped\n  library B: 20 \"Forest\"\n  start turn 10 B end\n  foe pass\n  want activate \"Great Hall of the Biblioplex\" during B in end\n}}\n"
            );
            parse(&text, Path::new("x.pos")).expect("parses").remove(0)
        };
        let (control, creatures) = (deck("Divination"), deck("Hill Giant"));
        assert_eq!(role::of(start(&pool, &control, 1).expect("starts").state(), control.seat), Role::Control);
        assert_eq!(role::of(start(&pool, &creatures, 1).expect("starts").state(), creatures.seat), Role::Midrange);
        for seed in 1..=3 {
            let (ok, did) = passes(&control, "skilled-fast", seed);
            assert!(ok, "seed {seed}: {did}");
            let (ok, did) = passes(&creatures, "skilled-fast", seed);
            assert!(!ok, "seed {seed}, a creature deck: {did}");
        }
    }

    /// Where the control role's rules stop, each on a control deck's board
    /// at the opponent's end step with the rule policy alone: a land is
    /// made a creature once, and not into a sweeper in hand that would
    /// kill it; a land that is a creature only until end of turn is left
    /// alone; a card-finding ability that costs a permanent is not spare
    /// mana. And the sweeper's wait ends where the board would kill.
    #[test]
    fn the_control_rules_keep_to_their_limits() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let board = |battlefield: &str, hand: &str, lines: &str| {
            let text = format!(
                "position \"limits\" {{\n  principle mana and tempo\n  battlefield A: {battlefield}\n  hand A: \"{hand}\"\n  library A: 14 \"Island\", 26 \"Cancel\"\n  battlefield B: 4 \"Forest\" tapped\n  library B: 20 \"Forest\"\n  start turn 10 B end\n  foe pass\n{lines}}}\n"
            );
            parse(&text, Path::new("x.pos")).expect("parses").remove(0)
        };
        let check = |p: &Position, what: &str| {
            for seed in 1..=3 {
                let o = play(&pool, p, &Seat::Pilot("skilled-fast"), "skilled", seed).expect("plays");
                assert!(broken(p, &o).is_empty(), "{what}, seed {seed}: {:?} {}", broken(p, &o), told(&o.acts, p.seat));
            }
        };
        let hall = "Great Hall of the Biblioplex";
        let halls = format!("5 \"Island\", \"{hall}\"");
        let (does, not) = (format!("  want activate \"{hall}\"\n"), format!("  avoid activate \"{hall}\"\n"));
        check(&board(&halls, "Island", &does), "a 2/4 for good");
        check(&board(&halls, "Day of Judgment", &not), "Day of Judgment in hand would kill it");
        check(&board(&halls, "Fire Magic", &does), "Fire Magic's 3 damage would not");
        // Two of their end steps with the mana free: it is a creature
        // after the first.
        check(&board(&halls, "Island", &format!("  until turn 12\n{does}  avoid activate \"{hall}\" times 2\n")), "once");
        check(&board("2 \"Plains\", 2 \"Island\", \"Restless Anchorage\"", "Island", "  avoid activate \"Restless Anchorage\"\n"), "a creature until end of turn");
        check(&board("4 \"Island\", \"Fountainport\", \"Fish\"", "Island", "  avoid activate \"Fountainport\"\n"), "a token is not spare mana");

        // The sweeper: the shipped position has one creature, too little
        // to sweep for a deck in no hurry. At 5 life it is swept, at 20
        // it is not.
        let name = "Day of Judgment at once when the board would kill";
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("positions/control-role.pos");
        let text = std::fs::read_to_string(&file).expect("reads");
        assert!(text.contains("  life A 5\n"));
        for (text, swept) in [(text.clone(), true), (text.replace("  life A 5\n", "  life A 20\n"), false)] {
            let all = parse(&text, &file).expect("parses");
            let p = all.iter().find(|p| p.name == name).expect("the position");
            for seed in 1..=3 {
                let o = play(&pool, p, &Seat::Pilot("skilled-fast"), "skilled", seed).expect("plays");
                assert_eq!(broken(p, &o).is_empty(), swept, "seed {seed}: {}", told(&o.acts, p.seat));
            }
        }
    }

    /// Attackers go at a planeswalker together when that removes it, only
    /// as many as it takes, and at the player when that wins. The pilot
    /// that sends an attacker only where its own power is enough and does not
    /// search for a win this turn (`-noWK`)
    /// breaks each of these.
    #[test]
    fn attackers_share_out_between_a_planeswalker_and_the_player() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let all = load(&[Path::new(env!("CARGO_MANIFEST_DIR")).join("positions")]).expect("positions load");
        for name in [
            "two small attackers together at the planeswalker",
            "the large attacker stays on the player when two small ones remove the planeswalker",
            "the attack that wins goes at the player, not the planeswalker",
        ] {
            let p = all.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no position {name}"));
            for seed in 1..=3 {
                for pilot in ["skilled", "skilled-fast"] {
                    let o = play(&pool, p, &Seat::Pilot(pilot), "skilled", seed).expect("plays");
                    assert!(broken(p, &o).is_empty(), "{name}, {pilot}, seed {seed}: {:?} {}", broken(p, &o), told(&o.acts, p.seat));
                }
                let o = play(&pool, p, &Seat::Pilot("skilled-noWK"), "skilled", seed).expect("plays");
                assert!(!broken(p, &o).is_empty(), "{name}, seed {seed}, one attacker at a time: {}", told(&o.acts, p.seat));
            }
        }
        // What the one-at-a-time pilot got right stays right: the attacker
        // that removes a planeswalker alone goes at it, a small one is not
        // sent at a second planeswalker the rest won't finish, and an attack
        // that only wins if nothing blocks still takes the planeswalker.
        for name in [
            "the attacker goes at the planeswalker it can kill",
            "the small attacker is not sent at a planeswalker the rest will not finish",
            "an attack that a blocker stops from winning still removes the planeswalker",
            // Fliers past a ground creature: lethal is what cannot be blocked.
            "fliers past a ground blocker win at the player, not the planeswalker",
        ] {
            let p = all.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no position {name}"));
            for pilot in ["skilled", "skilled-fast", "skilled-noW"] {
                for seed in 1..=3 {
                    let o = play(&pool, p, &Seat::Pilot(pilot), "skilled", seed).expect("plays");
                    assert!(broken(p, &o).is_empty(), "{name}, {pilot}, seed {seed}: {:?} {}", broken(p, &o), told(&o.acts, p.seat));
                }
            }
        }
    }

    /// Every shipped position can be passed: the guide makes the wanted
    /// plays in each of them, on two seeds.
    #[test]
    fn shipped_positions_can_be_passed() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let all = load(&[Path::new(env!("CARGO_MANIFEST_DIR")).join("positions")]).expect("positions load");
        assert!(all.len() >= 50, "{} positions", all.len());
        validate(&pool, &all).expect("names are cards");
        let report = run(&pool, &all, &Seat::Guide, "skilled-fast", 40, 1);
        let failed: Vec<String> = report.rows.iter().filter(|r| r.passes != r.runs || r.error.is_some()).map(|r| format!("{}: {} {:?} {:?}", r.name, r.did, r.broken, r.error)).collect();
        assert!(failed.is_empty(), "{failed:#?}");
    }

    /// The skilled pilot chooses cards by the board: two positions where
    /// the cost of a card says the wrong thing. They hold the shipped
    /// strategic weights to what they are for.
    #[test]
    fn the_skilled_pilot_chooses_cards_by_the_board() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let all = load(&[Path::new(env!("CARGO_MANIFEST_DIR")).join("positions")]).expect("positions load");
        let names = ["Stock Up takes the sweeper when the board is lost without it", "Duress takes the sweeper when the board is winning"];
        let two: Vec<Position> = all.into_iter().filter(|p| names.contains(&p.name.as_str())).collect();
        assert_eq!(two.len(), names.len());
        let report = run(&pool, &two, &Seat::Pilot("skilled"), "skilled", 10, 1);
        let failed: Vec<String> = report.rows.iter().filter(|r| r.passes != r.runs || r.error.is_some()).map(|r| format!("{}: {} {:?} {:?}", r.name, r.did, r.broken, r.error)).collect();
        assert!(failed.is_empty(), "{failed:#?}");
    }
}
