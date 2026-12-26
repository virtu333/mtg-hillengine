//! `hillsim duel`: one game played from both seats by hand, each seat by a
//! player of its own that sees only what its seat may see.
//!
//! A game is a directory: `game.json` names the decks by seat and the
//! deal, and `record.jsonl` lists every choice made so far, one a line.
//! Each seat runs its own process. Both follow the record; the seat whose
//! decision is pending is the only one that adds to it, so the two need no
//! lock. A call answers the decision last shown to its seat, waits for the
//! other seat, and returns with the seat's next decision or the result.
//!
//! `review` prints one seat's decisions as that seat saw them, for a
//! critic, and `check` plays a decision's options out many times.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use antikythera_agents::Agent;
use antikythera_core::card::CardPool;
use antikythera_core::decision::{Choice, Decision, DecisionKind, StepResult};
use antikythera_core::engine::{Engine, GameConfig};
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::{GameResult, GameState, ObjKind, Target};
use antikythera_core::turn::Step;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::pilot;
use crate::play::{automatic, kind_text, seen_as};
use crate::study::{DeckIn, MAX_DECISIONS, load_deck};

/// `game.json`.
#[derive(Deserialize)]
struct Setup {
    /// The deck of each seat.
    decks: [PathBuf; 2],
    seed: u64,
    /// The seat that starts (`None`: the seed says).
    #[serde(default)]
    on_play: Option<usize>,
}

/// How a choice came about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum How {
    /// The player looked at this decision and answered it.
    Asked,
    /// Answered ahead of time, in the same call as an earlier decision.
    Chained,
    /// Passed for the player by a standing pass.
    Standing,
    /// Nothing to decide.
    Auto,
}

/// A line of the record.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Line {
    p: u8,
    c: u32,
    /// The option's text, to tell when an engine that offers other options
    /// reads the record. Absent in records made before it was kept.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    is: String,
    how: How,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    note: String,
}

/// Until when a standing pass keeps passing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Until {
    /// This step of the turn it was given in, or that turn's end.
    This(Option<Step>),
    /// This step of the opponent's next turn (or of the current one, given
    /// in it), and never past the seat's own main phase.
    Theirs(Step),
    /// The seat's next own main phase.
    Mine,
}

/// What a seat keeps between calls (`seat0.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Kept {
    /// The length of the record when the seat was last shown a decision.
    shown: Option<usize>,
    /// The standing pass: until when, the turn it was given in, and
    /// whether it stops for the opponent's abilities as well as spells.
    standing: Option<(Until, u32, bool)>,
    /// The board the seat was last shown.
    #[serde(default)]
    board: Vec<String>,
    /// Ask at the next priority even with the seat's own object on top.
    hold: bool,
}

struct Game {
    engine: Engine,
    decks: [DeckIn; 2],
    seed: u64,
    record: Vec<Line>,
    /// Where the log stood at each seat's last answer to a shown decision.
    seen: [usize; 2],
    /// The choices each seat's player has made, passes apart.
    plays: [usize; 2],
    /// Lines of the file read so far, in bytes.
    read: usize,
    path: PathBuf,
    /// The name of everything that has been on the battlefield or the
    /// stack: the engine's text has a `?` for what is gone.
    /// A number is used again after its object is gone, so it may have had
    /// several names, and then the text keeps its `?`.
    names: HashMap<String, Vec<String>>,
}

impl Game {
    fn open(pool: &Arc<CardPool>, dir: &Path) -> Result<Game, String> {
        let text = std::fs::read_to_string(dir.join("game.json")).map_err(|e| format!("{}: {e}", dir.display()))?;
        let setup: Setup = serde_json::from_str(&text).map_err(|e| format!("game.json: {e}"))?;
        let decks = [load_deck(pool, &setup.decks[0])?, load_deck(pool, &setup.decks[1])?];
        let config = GameConfig {
            decks: decks.iter().map(|d| d.md.main.clone()).collect(),
            starting_life: 20,
            seed: setup.seed,
            logging: true,
            starting_player: setup.on_play.map(|s| PlayerId(u8::from(s == 1))),
            sideboards: decks.iter().map(|d| d.md.sideboard.clone()).collect(),
        };
        let engine = Engine::new(pool.clone(), &config);
        Ok(Game { engine, decks, seed: setup.seed, record: Vec::new(), seen: [0, 0], plays: [0, 0], read: 0, path: dir.join("record.jsonl"), names: HashMap::new() })
    }

    fn apply(&mut self, line: Line) -> Result<(), String> {
        let seat = usize::from(line.p);
        let (owner, passes) = match self.engine.current() {
            StepResult::Over(_) => return Err("the record goes on after the game's end".into()),
            StepResult::Decision(d) => (d.player.index(), d.options.get(line.c as usize) == Some(&Choice::Pass)),
        };
        if owner != seat {
            return Err(format!("record line {}: not seat {seat}'s decision", self.record.len() + 1));
        }
        if !line.is.is_empty()
            && let StepResult::Decision(d) = self.engine.current()
        {
            let offered = d.describe_options(self.engine.state());
            let offered = offered.get(line.c as usize).map_or("nothing", String::as_str);
            if offered != line.is {
                return Err(format!("record line {}: option {} was {:?} and is {offered:?} on this engine", self.record.len() + 1, line.c + 1, line.is));
            }
        }
        if matches!(line.how, How::Asked | How::Chained) {
            self.seen[seat] = self.engine.state().log.len();
            self.plays[seat] += usize::from(!passes);
        }
        self.engine.step(line.c).map_err(|e| format!("record line {}: {e}", self.record.len() + 1))?;
        self.record.push(line);
        let state = self.engine.state();
        for id in state.battlefield.iter().chain(&state.stack) {
            let name = state.name_of(*id);
            let had = self.names.entry(GameState::label(*id)).or_default();
            if !had.iter().any(|n| n == name) {
                had.push(name.to_string());
            }
        }
        Ok(())
    }

    /// Read what the record has gained, at most to its `stop`th line.
    fn follow(&mut self, stop: usize) -> Result<(), String> {
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        while self.record.len() < stop
            && let Some(rest) = text.get(self.read..)
            && let Some(end) = rest.find('\n')
        {
            let line: Line = serde_json::from_str(&rest[..end]).map_err(|e| format!("record: {e}"))?;
            self.read += end + 1;
            self.apply(line)?;
        }
        Ok(())
    }

    /// Take the choice and record it; `false`, and nothing done, where
    /// another call has added to the record since it was last read.
    fn add(&mut self, line: Line) -> Result<bool, String> {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).map_err(|e| e.to_string())?;
        // Held until the file closes.
        f.lock().map_err(|e| e.to_string())?;
        if f.metadata().map_err(|e| e.to_string())?.len() != self.read as u64 {
            return Ok(false);
        }
        let mut text = serde_json::to_string(&line).map_err(|e| e.to_string())?;
        text.push('\n');
        // The step comes first: a choice the engine refuses is not recorded.
        self.apply(line)?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        self.read += text.len();
        Ok(true)
    }

    /// What the seat saw since its last answer.
    fn news(&self, seat: PlayerId) -> Vec<String> {
        let state = self.engine.state();
        let log = &state.log[self.seen[seat.index()].min(state.log.len())..];
        let lines = log.iter().filter_map(|e| seen_as(state, e, seat)).filter(|t| !t.ends_with("goes on the stack.") && !(t.starts_with("? (") && t.ends_with("resolves.")) && !t.contains("shuffles their library") && !t.contains("commits a crime"));
        short(lines.map(|t| self.known(&t)).collect())
    }

    /// `text` with the names of objects the engine no longer knows.
    fn known(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(i) = rest.find("? (") {
            let id: String = rest[i + 3..].chars().take_while(|c| *c == '#' || c.is_ascii_digit()).collect();
            out.push_str(&rest[..i]);
            out.push_str(match self.names.get(&id).map(Vec::as_slice) {
                Some([name]) => name.as_str(),
                _ => "?",
            });
            rest = &rest[i + 1..];
        }
        out + rest
    }

    /// What is new, the board where it changed since `last`, the options.
    fn show(&self, d: &Decision, seat: PlayerId, number: usize, last: &mut Vec<String>) -> String {
        let state = self.engine.state();
        let mut out = String::new();
        let news = self.news(seat);
        if !news.is_empty() {
            let _ = writeln!(out, "Since your last answer:");
            for t in news {
                let _ = writeln!(out, "  {t}");
            }
        }
        let board: Vec<String> = brief(&state.describe(seat));
        let mut whose = "";
        for (i, l) in board.iter().enumerate() {
            if l.starts_with("You") || l.starts_with("Opponent") {
                whose = if l.starts_with("You") { "your" } else { "their" };
            }
            // Always the turn, the life totals, the hand and the stack.
            let part = l.trim_start();
            if i > 0 && (part.starts_with("battlefield") || part.starts_with("graveyard") || part.starts_with("exile")) && last.contains(&format!("{whose} {part}")) {
                continue;
            }
            let _ = writeln!(out, "{l}");
        }
        let before = std::mem::take(last);
        for l in &board {
            if l.starts_with("You") || l.starts_with("Opponent") {
                whose = if l.starts_with("You") { "your" } else { "their" };
            }
            last.push(format!("{whose} {}", l.trim_start()));
        }
        // The engine leaves out a zone with nothing in it.
        for zone in ["your battlefield", "your graveyard", "your exile", "their battlefield", "their graveyard", "their exile"] {
            let has = |b: &[String]| b.iter().any(|l| l.starts_with(zone));
            if has(&before) && !has(last) {
                let _ = writeln!(out, "  {zone}: now empty");
            }
        }
        let _ = writeln!(out, "Decision {number} ({}). Options:", kind_text(d, &self.engine));
        for (i, text) in option_texts(state, seat, d).iter().enumerate() {
            if let Some(text) = text {
                let _ = writeln!(out, "  {}. {text}", i + 1);
            }
        }
        out
    }
}

/// The options as they are shown: `None` for one as good as an option
/// before it, and with their objects' numbers where two read the same.
fn option_texts(state: &GameState, seat: PlayerId, d: &Decision) -> Vec<Option<String>> {
    let texts = d.describe_options(state);
    let mut said: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for (i, text) in texts.iter().enumerate() {
        let twice = texts.iter().filter(|t| *t == text).count() > 1;
        let mut ids = String::new();
        if twice && same_play(state, seat, &d.options[i], text) {
            if said.contains(&text.as_str()) {
                out.push(None);
                continue;
            }
            said.push(text);
        } else if twice {
            ids = which(state, seat, &d.options[i]);
        }
        // A mana ability in a few words.
        let text = match (text.split_once(": {T}"), text.find("Add ")) {
            (Some((name, _)), Some(add)) => {
                let cost = if text.contains("Pay 1 life") { ", 1 life" } else { "" };
                let only = if text.contains("Spend this mana only") { " (instants and sorceries only)" } else { "" };
                format!("{}: {}{cost}{only}", name.replace("activate ", "tap "), text[add..].split('.').next().unwrap_or(""))
            }
            _ => text.clone(),
        };
        out.push(Some(text + &ids));
    }
    out
}

/// Whether an option is as good as another with the same text: the same
/// card from the hand, or a permanent tapped for mana.
fn same_play(state: &GameState, seat: PlayerId, c: &Choice, text: &str) -> bool {
    match c {
        Choice::Cast(id) | Choice::PlayLand(id) | Choice::Bottom(id) | Choice::Discard { card: id, .. } => state.player(seat).hand.contains(id),
        Choice::Activate { source, .. } => text.contains("Add {") && state.def_of(*source).is_some_and(antikythera_core::card::CardDef::is_land),
        _ => false,
    }
}

/// The objects an option names, to tell equal texts apart.
fn which(state: &GameState, seat: PlayerId, c: &Choice) -> String {
    let ids: Vec<ObjId> = match c {
        Choice::Cast(id) | Choice::PlayLand(id) => return if state.player(seat).hand.contains(id) { String::new() } else { format!(" ({}, not from hand)", GameState::label(*id)) },
        Choice::Target(Target::Object(id)) | Choice::AddAttacker(id) | Choice::Bottom(id) | Choice::Discard { card: id, .. } | Choice::KeepLegend { obj: id, .. } | Choice::CopyOf { obj: id, .. } => vec![*id],
        Choice::AddBlock { blocker, attacker } => vec![*blocker, *attacker],
        Choice::Attackers(ids) => ids.clone(),
        Choice::Blocks(pairs) => pairs.iter().flat_map(|(b, a)| [*b, *a]).collect(),
        Choice::Activate { source, sacrifice, .. } => std::iter::once(*source).chain(*sacrifice).collect(),
        _ => Vec::new(),
    };
    if ids.is_empty() { String::new() } else { format!(" ({})", ids.iter().map(|id| GameState::label(*id)).collect::<Vec<_>>().join(" ")) }
}

/// The engine's board in fewer words: like permanents together, and no
/// counts a player can see for themselves.
fn brief(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.trim_end().lines() {
        let Some((head, list)) = line.split_once(": ").filter(|(h, _)| h.trim() == "battlefield" || h.trim() == "graveyard") else {
            let line = line.split(", ").filter(|p| !p.ends_with(" in graveyard") && *p != "0 in exile").collect::<Vec<_>>().join(", ");
            out.push(line);
            continue;
        };
        let sep = if head.trim() == "battlefield" { "; " } else { ", #" };
        let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
        for item in list.split(sep) {
            let (id, rest) = item.split_once(' ').unwrap_or(("", item));
            match groups.iter_mut().find(|(r, _)| r == rest) {
                Some((_, ids)) => ids.push(id),
                None => groups.push((rest.to_string(), vec![id])),
            }
        }
        let field = head.trim() == "battlefield";
        let items: Vec<String> = groups
            .iter()
            .map(|(rest, ids)| {
                let rest = rest.replace("PlusOnePlusOne", "+1/+1").replace("(summoning sick)", "(sick)");
                let n = if ids.len() > 1 { format!("{}x ", ids.len()) } else { String::new() };
                if field { format!("{n}{rest} {}", ids.join(" ")) } else { format!("{n}{rest}") }
            })
            .collect();
        out.push(format!("{head}: {}", items.join("; ")));
    }
    out
}

/// The log without the steps in which nothing happened, and with repeats
/// of a line counted.
fn short(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<(String, u32)> = Vec::new();
    for t in lines {
        let step = t.starts_with('[');
        match out.last_mut() {
            Some((last, _)) if step && last.starts_with('[') => *last = t,
            Some((last, n)) if *last == t => *n += 1,
            _ => out.push((t, 1)),
        }
    }
    out.into_iter().map(|(t, n)| if n > 1 { format!("{t} (x{n})") } else { t }).collect()
}

/// The word of a standing pass.
fn standing(word: &str) -> Option<(Until, bool)> {
    let (word, all) = word.strip_suffix('+').map_or((word, false), |w| (w, true));
    let until = match word {
        "pt" => Until::This(None),
        "pc" => Until::This(Some(Step::BeginningOfCombat)),
        "pa" => Until::This(Some(Step::DeclareAttackers)),
        "pb" => Until::This(Some(Step::DeclareBlockers)),
        "pm" => Until::This(Some(Step::PostcombatMain)),
        "pe" => Until::This(Some(Step::End)),
        "om" => Until::Theirs(Step::PrecombatMain),
        "oc" => Until::Theirs(Step::BeginningOfCombat),
        "oa" => Until::Theirs(Step::DeclareAttackers),
        "oe" => Until::Theirs(Step::End),
        "pn" => Until::Mine,
        _ => return None,
    };
    Some((until, all))
}

fn ended(until: Until, given: u32, state: &GameState, seat: PlayerId) -> bool {
    let (turn, step, mine) = (state.turn_number, state.step, state.active_player == seat);
    let my_main = mine && step >= Step::PrecombatMain && (turn > given || step == Step::PrecombatMain);
    match until {
        Until::This(to) => turn != given || to.is_some_and(|to| step >= to),
        Until::Theirs(to) => (!mine && step >= to) || (turn > given && my_main),
        Until::Mine => turn > given && my_main,
    }
}

/// Whether the player should order these triggers: one doubles something
/// and another differs from it.
fn order_matters(state: &GameState, d: &Decision) -> bool {
    let texts = d.describe_options(state);
    matches!(d.kind, DecisionKind::OrderTriggers) && texts.iter().any(|t| *t != texts[0]) && state.pending_triggers.iter().any(|t| state.def_of(t.ability.source).is_some_and(|c| c.oracle_text.contains("double the")))
}

/// Whether the top of the stack is something a standing pass stops for.
fn stops(state: &GameState, seat: PlayerId, all: bool) -> bool {
    let Some(top) = state.stack.last().and_then(|id| state.obj(*id)) else { return false };
    top.controller != seat && (all || !matches!(top.kind, ObjKind::Ability))
}

/// The option an answer word names: its number (from 1), its text, or a
/// part of the text of one option only.
fn named(word: &str, options: &[Option<String>]) -> Option<usize> {
    if let Ok(n) = word.parse::<usize>() {
        return (1..=options.len()).contains(&n).then(|| n - 1);
    }
    let word = word.to_lowercase();
    let fits = |test: &dyn Fn(&str) -> bool| -> Vec<usize> { (0..options.len()).filter(|i| options[*i].as_ref().is_some_and(|o| test(&o.to_lowercase()))).collect() };
    for hits in [fits(&|o| o == word), fits(&|o| o.contains(&word))] {
        if let [one] = hits[..] {
            return Some(one);
        }
    }
    None
}

/// A seat's call: answer with `words`, then wait for its next decision.
pub fn seat(pool: &Arc<CardPool>, dir: &Path, me: usize, words: &[String], note: &str, wait: u64, quick: u64, dropped: &dyn Fn() -> bool) -> Result<String, String> {
    let mut out = String::new();
    let began = Instant::now();
    let seat = PlayerId(u8::try_from(me).unwrap_or(0));
    let kept_path = dir.join(format!("seat{me}.json"));
    let mut kept: Kept = std::fs::read_to_string(&kept_path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut game = Game::open(pool, dir)?;
    let mut pilot = pilot::by_name("skilled-fast", game.seed ^ (me as u64 + 1)).ok_or("unknown pilot")?;
    game.follow(usize::MAX)?;
    let mut queue: VecDeque<&String> = words.iter().collect();
    // An answer sent with the call that showed the decision, or right
    // behind it, was not given to this decision.
    let age = std::fs::metadata(&kept_path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    if !queue.is_empty() && age.is_some_and(|a| a < Duration::from_millis(quick)) {
        let _ = writeln!(out, "(Your answer was not used: it came before you can have read the decision it would answer. One call at a time.)");
        queue.clear();
    }
    if !queue.is_empty() && kept.shown != Some(game.record.len()) {
        let _ = writeln!(out, "(Your answer was not used: you had no open decision.)");
        queue.clear();
    }
    let mut note = note.to_string();
    let mut first = true;
    // The turn and the opponent's last real choice when the call's last
    // answer was given: a chained answer is for the same turn, undisturbed.
    let mut answered = (0u32, 0usize);
    loop {
        // Another call of this seat has taken over.
        if dropped() {
            return Ok(out);
        }
        game.follow(usize::MAX)?;
        let save = |k: &Kept| std::fs::write(&kept_path, serde_json::to_string(k).unwrap_or_default()).map_err(|e| e.to_string());
        let d = match game.engine.current() {
            StepResult::Over(r) => {
                let state = game.engine.state();
                for t in game.news(seat) {
                    let _ = writeln!(out, "  {t}");
                }
                let _ = writeln!(out, "GAME OVER on turn {}: {}.", state.turn_number, match r {
                    GameResult::Win { winner } if *winner == seat => "you WIN",
                    GameResult::Win { .. } => "you LOSE",
                    GameResult::Draw => "a draw",
                });
                return Ok(out);
            }
            StepResult::Decision(d) => d.clone(),
        };
        if game.record.len() >= MAX_DECISIONS as usize {
            let _ = writeln!(out, "GAME OVER: no result (decision cap).");
            return Ok(out);
        }
        if d.player != seat {
            save(&kept)?;
            if began.elapsed() > Duration::from_secs(wait) {
                let _ = writeln!(out, "STILL WAITING for the opponent. Run the same command again with no answer.");
                return Ok(out);
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        let state = game.engine.state();
        let priority = matches!(d.kind, DecisionKind::PriorityAction);
        let pass = d.options.iter().position(|c| *c == Choice::Pass);
        let theirs = game.plays[1 - me];
        let options = option_texts(state, seat, &d);
        let shown = kept.shown == Some(game.record.len());
        if let Some((until, given, _)) = kept.standing
            && ended(until, given, state, seat)
        {
            kept.standing = None;
        }
        let own_on_top = state.stack.last().and_then(|id| state.obj(*id)).is_some_and(|o| o.controller == seat);
        let said = d.describe_options(state);
        let mut line = |c: usize, how: How| Line { p: seat.0, c: u32::try_from(c).unwrap_or(0), is: said.get(c).cloned().unwrap_or_default(), how, note: if how == How::Asked { std::mem::take(&mut note) } else { String::new() } };
        // What needs no player.
        let mut next = None;
        if !shown {
            if automatic(&d, &game.engine) && !order_matters(state, &d) {
                let c = if d.options.len() == 1 { 0 } else { pilot.choose_in(&game.engine, &d) as usize };
                next = Some(line(c, How::Auto));
            } else if let (true, Some(pass)) = (priority, pass) {
                // Nothing is lost by waiting for the main phase.
                let early = state.active_player == seat && state.stack.is_empty() && matches!(state.step, Step::Upkeep | Step::Draw);
                if early || own_on_top && !kept.hold {
                    next = Some(line(pass, How::Auto));
                } else if let Some((_, _, all)) = kept.standing
                    && !stops(state, seat, all)
                {
                    next = Some(line(pass, How::Standing));
                }
            }
        }
        if let Some(l) = next {
            game.add(l)?;
            continue;
        }
        // The call's answers.
        if !queue.is_empty() && !first && answered != (state.turn_number, theirs) {
            let _ = writeln!(out, "(Not used, the game had moved on: {})", queue.iter().map(|w| w.as_str()).collect::<Vec<_>>().join(" / "));
            queue.clear();
        }
        if let Some(word) = queue.front().copied() {
            let how = if first { How::Asked } else { How::Chained };
            let mut choice = None;
            if word == "hold" {
                kept.hold = true;
                queue.pop_front();
                continue;
            }
            let sure = word.ends_with('!');
            if let Some((until, all)) = standing(word.trim_end_matches('!')) {
                let main = state.active_player == seat && matches!(state.step, Step::PrecombatMain | Step::PostcombatMain);
                // Up to the second main phase the land can still be played.
                let main = main && !(state.step == Step::PrecombatMain && matches!(until, Until::This(Some(to)) if to <= Step::PostcombatMain));
                if main && !sure && d.options.iter().any(|c| matches!(c, Choice::PlayLand(_))) {
                    let _ = writeln!(out, "({word} not used: it is your main phase and you can still play a land. To pass all the same, give {word}!)");
                    queue.clear();
                } else if let (true, Some(pass)) = (priority, pass) {
                    // Given before the seat's own main phase, it ends there:
                    // it counts as given the turn before.
                    let early = state.active_player == seat && state.step < Step::PrecombatMain && !matches!(until, Until::This(_));
                    kept.standing = Some((until, state.turn_number - u32::from(early), all));
                    choice = Some(pass);
                }
            } else {
                choice = named(word, &options);
                if choice.is_some() {
                    if priority {
                        kept.hold = queue.get(1).is_some_and(|w| w.as_str() == "hold");
                    }
                    // An answer at a priority decision takes a standing
                    // pass's place, a single pass too.
                    if priority {
                        kept.standing = None;
                    }
                }
            }
            if let Some(c) = choice {
                queue.pop_front();
                answered = (state.turn_number, theirs);
                first = false;
                let l = line(c, how);
                if !game.add(l)? {
                    let _ = writeln!(out, "(Not used: another call of yours has answered. One call at a time.)");
                    queue.clear();
                }
                save(&kept)?;
                continue;
            }
            if !queue.is_empty() {
                let _ = writeln!(out, "(Not used: {:?} names no single option here.)", queue.iter().map(|w| w.as_str()).collect::<Vec<_>>().join(" / "));
            }
            queue.clear();
        }
        let number = game.record.iter().filter(|l| usize::from(l.p) == me && matches!(l.how, How::Asked | How::Chained)).count() + 1;
        // A call that has answered nothing may come from a player who never
        // saw the last board: the whole of it.
        if first {
            kept.board.clear();
        }
        let mut board = std::mem::take(&mut kept.board);
        let text = game.show(&d, seat, number, &mut board);
        kept.board = board;
        kept.shown = Some(game.record.len());
        save(&kept)?;
        out += &text;
        return Ok(out);
    }
}

/// A seat's call as a file, `seatK.ask`; the answer goes to `seatK.said`.
#[derive(Deserialize)]
struct Call {
    id: String,
    words: Vec<String>,
    #[serde(default)]
    note: String,
}

/// Serve the calls of every game directory under `games` from one process:
/// the card pool takes a gigabyte to build, too much for each waiting
/// seat. A seat's new call takes the place of one still waiting.
pub fn serve(pool: &Arc<CardPool>, games: &Path, wait: u64) -> Result<(), String> {
    let latest: Arc<Mutex<HashMap<PathBuf, String>>> = Arc::default();
    loop {
        for entry in std::fs::read_dir(games).map_err(|e| e.to_string())?.flatten() {
            for me in 0..2 {
                let ask = entry.path().join(format!("seat{me}.ask"));
                let Ok(text) = std::fs::read_to_string(&ask) else { continue };
                let _ = std::fs::remove_file(&ask);
                let Ok(call) = serde_json::from_str::<Call>(&text) else { continue };
                let (pool, dir, latest, games) = (pool.clone(), entry.path(), latest.clone(), latest.clone());
                let key = dir.join(me.to_string());
                if let Ok(mut l) = games.lock() {
                    l.insert(key.clone(), call.id.clone());
                }
                std::thread::spawn(move || {
                    let id = call.id.clone();
                    let dropped = || latest.lock().is_ok_and(|l| l.get(&key) != Some(&id));
                    // The call before may be in the middle of a choice.
                    std::thread::sleep(Duration::from_millis(250));
                    let text = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| seat(&pool, &dir, me, &call.words, &call.note, wait, 1500, &dropped))) {
                        Ok(Ok(text)) => text,
                        Ok(Err(e)) => format!("ERROR: {e}"),
                        Err(_) => "ERROR: the engine stopped".to_string(),
                    };
                    if !dropped() {
                        let part = dir.join(format!("seat{me}.part"));
                        let _ = std::fs::write(&part, format!("{}\n{text}", call.id));
                        let _ = std::fs::rename(&part, dir.join(format!("seat{me}.said")));
                    }
                });
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Every decision a player answered from seat `me`, as the seat saw it,
/// numbered as `check` takes them. With `result`, how the game ended.
pub fn review(pool: &Arc<CardPool>, dir: &Path, me: usize, result: bool) -> Result<(), String> {
    let seat = PlayerId(u8::try_from(me).unwrap_or(0));
    let mut game = Game::open(pool, dir)?;
    let lines = std::fs::read_to_string(&game.path).unwrap_or_default().lines().count();
    let mut number = 0usize;
    let mut board = Vec::new();
    for at in 0..lines {
        let text = std::fs::read_to_string(&game.path).unwrap_or_default();
        let line: Line = serde_json::from_str(text.lines().nth(at).unwrap_or("")).map_err(|e| e.to_string())?;
        if usize::from(line.p) == me && matches!(line.how, How::Asked | How::Chained) {
            let StepResult::Decision(d) = game.engine.current() else { break };
            number += 1;
            let options = d.describe_options(game.engine.state());
            println!("@@ {number} turn {}", game.engine.state().turn_number);
            print!("{}", game.show(d, seat, number, &mut board));
            println!("CHOSEN: {}. {}", line.c + 1, options.get(line.c as usize).map_or("?", String::as_str));
        }
        game.follow(at + 1)?;
    }
    if result && let StepResult::Over(r) = game.engine.current() {
        println!("@@ result {r:?} turn {}", game.engine.state().turn_number);
    }
    Ok(())
}

/// Play each of `options` (from 1; empty: all) of a seat's decision
/// `number` out `n` times with `pilot` in both seats, the hidden cards
/// dealt afresh as the seat could not see them, and print how often the
/// seat won. The deals are the same for every option. Decision 0 is the
/// game from its start on its own cards: how often the pilot wins the deal.
pub fn check(pool: &Arc<CardPool>, dir: &Path, me: usize, number: usize, options: &[usize], n: u64, pilot_name: &str) -> Result<(), String> {
    let seat = PlayerId(u8::try_from(me).unwrap_or(0));
    let mut game = Game::open(pool, dir)?;
    let text = std::fs::read_to_string(&game.path).unwrap_or_default();
    let mut left = number;
    let mut chosen = (number == 0).then_some(0);
    for (at, l) in text.lines().enumerate().take(if number == 0 { 0 } else { usize::MAX }) {
        let line: Line = serde_json::from_str(l).map_err(|e| e.to_string())?;
        if usize::from(line.p) == me && matches!(line.how, How::Asked | How::Chained) {
            left -= 1;
            if left == 0 {
                chosen = Some(line.c as usize);
                game.follow(at)?;
                break;
            }
        }
    }
    let chosen = chosen.ok_or("no such decision")?;
    let StepResult::Decision(d) = game.engine.current() else { return Err("the game is over".into()) };
    let texts = d.describe_options(game.engine.state());
    let mut picks: Vec<usize> = if number == 0 { Vec::new() } else if options.is_empty() { (0..texts.len()).collect() } else { options.iter().filter_map(|o| o.checked_sub(1)).filter(|o| *o < texts.len()).collect() };
    // Option 0 is the pilot's own choice here.
    if options.contains(&0) && number > 0 {
        let mut agent = pilot::by_name(pilot_name, game.seed).ok_or("unknown pilot")?;
        let own = agent.choose_in(&game.engine, d) as usize;
        if !picks.contains(&own) {
            picks.push(own);
        }
    }
    if !picks.contains(&chosen) {
        picks.insert(0, chosen);
    }
    // A decision met inside an event keeps the true cards: it can't be
    // dealt afresh.
    let fresh = number > 0 && !game.engine.mid_decision() && game.engine.state().mid.pending.is_none();
    pilot::by_name(pilot_name, 1).ok_or("unknown pilot")?;
    let deals: Vec<(u64, Engine)> = (0..n).map(|k| ((k + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ game.seed, game.engine.clone())).collect();
    let rows: Vec<Vec<f64>> = deals
        .into_par_iter()
        .map(|(deal, mut base)| {
            if fresh {
                base.determinize(seat, deal);
            }
            picks
                .iter()
                .map(|c| {
                    let mut sim = base.clone();
                    if number > 0 && sim.step(u32::try_from(*c).unwrap_or(0)).is_err() {
                        return f64::NAN;
                    }
                    let mut agents: Vec<Box<dyn Agent>> = [1, 2].iter().filter_map(|s| pilot::by_name(pilot_name, deal.wrapping_mul(31).wrapping_add(*s))).collect();
                    for _ in 0..MAX_DECISIONS {
                        let pick = match sim.current() {
                            StepResult::Over(GameResult::Win { winner }) => return f64::from(u8::from(*winner == seat)),
                            StepResult::Over(GameResult::Draw) => return 0.5,
                            StepResult::Decision(d) => agents[d.player.index()].choose_in(&sim, d),
                        };
                        if sim.step(pick).is_err() {
                            return f64::NAN;
                        }
                    }
                    f64::NAN
                })
                .collect()
        })
        .collect();
    let at = picks.iter().position(|c| *c == chosen).unwrap_or(0);
    for (i, c) in picks.iter().enumerate() {
        let good: Vec<(f64, f64)> = rows.iter().map(|r| (r[i], r[at])).filter(|(a, b)| a.is_finite() && b.is_finite()).collect();
        let m = good.len().max(1) as f64;
        let mean = good.iter().map(|g| g.0).sum::<f64>() / m;
        let diff = good.iter().map(|g| g.0 - g.1).sum::<f64>() / m;
        let var = good.iter().map(|g| (g.0 - g.1 - diff).powi(2)).sum::<f64>() / m;
        println!(
            "{}",
            serde_json::json!({"option": c + 1, "text": texts[*c], "chosen": *c == chosen, "wins": mean, "diff": diff, "se": (var / m).sqrt(), "n": good.len(), "fresh_deal": fresh, "of": texts.len(), "kind": kind_text(d, &game.engine), "turn": game.engine.state().turn_number, "deck": game.decks[me].name})
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(name: &str) -> (Arc<CardPool>, PathBuf) {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let dir = std::env::temp_dir().join(format!("hillsim-duel-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let decks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/decks/meta-2026-12-14");
        let text = serde_json::json!({"decks": [decks.join("4c-control.txt"), decks.join("mono-green-landfall.txt")], "seed": 11, "on_play": 1});
        std::fs::write(dir.join("game.json"), text.to_string()).expect("writes");
        (pool, dir)
    }

    /// Two seats that only pass and take first options finish a game, the
    /// record replays to the same end, and no answer given with nothing
    /// open is ever played.
    #[test]
    fn two_seats_finish_a_game_and_the_record_replays_it() {
        let (pool, dir) = game("full");
        std::thread::scope(|s| {
            for me in 0..2 {
                let (pool, dir) = (pool.clone(), dir.clone());
                s.spawn(move || {
                    let mut words: Vec<String> = Vec::new();
                    for _ in 0..3000 {
                        seat(&pool, &dir, me, &words, "", 60, 0, &|| false).expect("plays");
                        let mut g = Game::open(&pool, &dir).expect("opens");
                        g.follow(usize::MAX).expect("replays");
                        if g.engine.is_over() {
                            return;
                        }
                        words = vec!["1".into()];
                    }
                    panic!("the game did not end");
                });
            }
        });
        let mut g = Game::open(&pool, &dir).expect("opens");
        g.follow(usize::MAX).expect("replays");
        assert!(g.engine.is_over());
        let before = g.record.len();
        seat(&pool, &dir, 0, &["1".into()], "", 1, 0, &|| false).expect("says the game is over");
        let mut g = Game::open(&pool, &dir).expect("opens");
        g.follow(usize::MAX).expect("replays");
        assert_eq!(g.record.len(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A call that is behind the record adds nothing to it.
    #[test]
    fn two_calls_of_a_seat_make_one_choice() {
        let (pool, dir) = game("race");
        let mut calls = [Game::open(&pool, &dir).expect("opens"), Game::open(&pool, &dir).expect("opens")];
        let StepResult::Decision(d) = calls[0].engine.current() else { panic!("a decision") };
        let line = Line { p: d.player.0, c: 0, is: d.describe_options(calls[0].engine.state())[0].clone(), how: How::Asked, note: String::new() };
        assert_eq!(calls[0].add(line.clone()), Ok(true));
        assert_eq!(calls[1].add(line), Ok(false));
        calls[1].follow(usize::MAX).expect("the record is whole");
        assert_eq!(calls[1].record.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same number for another option, as after an engine change, is an
    /// error and not another game.
    #[test]
    fn a_record_of_other_options_is_refused() {
        let (pool, dir) = game("other");
        let mut g = Game::open(&pool, &dir).expect("opens");
        let StepResult::Decision(d) = g.engine.current() else { panic!("a decision") };
        let line = serde_json::json!({"p": d.player.0, "c": 0, "is": "activate Tablet of Discovery", "how": "asked"});
        std::fs::write(dir.join("record.jsonl"), format!("{line}\n")).expect("writes");
        assert!(g.follow(usize::MAX).is_err_and(|e| e.contains("Tablet of Discovery")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_answer_names_its_option() {
        let o: Vec<Option<String>> = ["target Forest (#3)", "target Forest (#4)", "cast Llanowar Elves", "cast Elvish Mystic", "pass"].iter().map(|s| Some((*s).to_string())).collect();
        assert_eq!(named("2", &o), Some(1));
        assert_eq!(named("forest", &o), None);
        assert_eq!(named("#4", &o), Some(1));
        assert_eq!(named("cast", &o), None);
        assert_eq!(named("llanowar", &o), Some(2));
        assert_eq!(named("pass", &[Some("crack Fabled Passage".to_string()), Some("pass".to_string())]), Some(1));
        assert_eq!(named("9", &o), None);
        assert_eq!(named("0", &o), None);
    }

    #[test]
    fn the_board_puts_like_permanents_together() {
        let got = brief("Turn 3, End, P1's turn. You are P1.\nYou (P1): 20 life, 7 in hand, 40 in library, 2 in graveyard, 0 in exile\n  battlefield: #1 Forest; #2 Forest [tapped]; #3 Forest\n  graveyard: #4 Sear, #5 Sear");
        assert_eq!(got[1], "You (P1): 20 life, 7 in hand, 40 in library");
        assert_eq!(got[2], "  battlefield: 2x Forest #1 #3; Forest [tapped] #2");
        assert_eq!(got[3], "  graveyard: 2x Sear");
    }

    #[test]
    fn the_log_drops_empty_steps_and_counts_repeats() {
        let l = |a: &[&str]| a.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert_eq!(short(l(&["--- Turn 2 ---", "[Untap]", "[Upkeep]", "x", "x", "[End]"])), l(&["--- Turn 2 ---", "[Upkeep]", "x (x2)", "[End]"]));
    }

    /// A standing pass never runs through the seat's own next main phase.
    #[test]
    fn a_standing_pass_ends_where_it_says() {
        let (pool, dir) = game("standing");
        let mut g = Game::open(&pool, &dir).expect("opens");
        let me = PlayerId(0);
        for _ in 0..4000 {
            let s = g.engine.state();
            let mine = s.active_player == me;
            if mine && s.step == Step::PrecombatMain && s.turn_number > 1 {
                for until in [Until::Mine, Until::This(None), Until::Theirs(Step::End)] {
                    assert!(ended(until, s.turn_number - 1, s, me), "{until:?}");
                }
                assert!(!ended(Until::Mine, s.turn_number, s, me));
            }
            if !mine && s.step == Step::End {
                assert!(ended(Until::Theirs(Step::End), s.turn_number, s, me));
                assert!(!ended(Until::Mine, s.turn_number, s, me));
            }
            let c = match g.engine.current() {
                StepResult::Over(_) => break,
                StepResult::Decision(d) => d.options.iter().position(|c| *c == Choice::Pass).unwrap_or(0),
            };
            g.engine.step(u32::try_from(c).unwrap_or(0)).expect("legal");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
