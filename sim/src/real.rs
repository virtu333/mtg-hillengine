//! Recorded games as test positions.
//!
//! `hillsim import-positions FILE.jsonl --out DIR` reads the positions the
//! game table's exporter writes from a decision log (`phase-decisions
//! --positions`: a board at a point where the stack is empty, with every play
//! both players made from there to the end of the turn) and writes them as
//! `.pos` files `hillsim positions` plays (`positions/README.md`).
//!
//! The seat under test gets the board and the hidden cards as they really
//! were, the library in its true order. The plays that seat made become its
//! `want` lines, closed by `only`; the other seat does what it did (`foe as
//! played`). So a pilot is measured on whether it makes the plays the player
//! made, for the rest of that turn.
//!
//! * The first point of a turn gives two positions: the turn's own player
//!   ("real game: own turn") and the other player ("real game: their turn").
//! * A later point in a turn where a player began a play gives one for that
//!   player ("real game: rest of the turn"): the board with the earlier plays
//!   of the turn already made.
//! * A first hand kept or sent back gives a mulligan position.
//!
//! A position is written only when this engine can replay it: every card is
//! known here, the board it builds has the powers and toughnesses the table
//! showed, and a guide that makes exactly the recorded plays gets through the
//! turn with the other seat's script played out. The others go to
//! `unreplayed/` with the reason. The seats named with `--held` go to `held/`
//! and the rest to `dev/`, so positions from a held-out deck's seat can be
//! scored without being read (`README.md`, "Calibration").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use antikythera_core::card::{AbilityDef, CardPool, CounterKind};
use antikythera_core::decision::{DecisionKind, StepResult};
use antikythera_core::ids::PlayerId;
use serde::{Deserialize, Serialize};

use crate::positions::{self, Pattern, Position, Seat, Verb};

/// The exporter's `POSITION_SCHEMA` this reads.
const SCHEMA: u32 = 1;

/// Seeds the guide replays a position on before it is written.
const REPLAY_SEEDS: u64 = 3;

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Play {
    seat: String,
    verb: String,
    #[serde(default)]
    card: String,
    #[serde(default)]
    targets: Vec<String>,
    step: String,
    #[serde(default)]
    on_stack: Vec<String>,
    /// Which ability of its source, as the table numbers them.
    #[serde(default)]
    #[allow(dead_code)]
    ability: Option<usize>,
    #[serde(default)]
    x: Option<u32>,
    /// How a spell was cast where not in the usual way.
    #[serde(default)]
    variant: Option<String>,
}

/// Why a play can't be written as a line here, if it can't: a `want` or
/// `foe` line names a card and its target and nothing else about the play.
fn unwritable(pool: &CardPool, p: &Play) -> Option<String> {
    if p.verb == "other" {
        return Some(format!("a play no line here says ({})", p.card));
    }
    if p.x.is_some() {
        return Some("a spell or ability with X".into());
    }
    if let Some(v) = &p.variant {
        return Some(format!("a spell cast another way ({v})"));
    }
    if p.verb == "activate" {
        let front = p.card.split(" // ").next().unwrap_or(&p.card);
        let abilities = pool.lookup(front).map_or(0, |r| pool.get(r).abilities.iter().filter(|a| matches!(a, AbilityDef::Activated(a) if !a.is_mana_ability())).count());
        if abilities > 1 {
            return Some("an ability of a card with several".into());
        }
    }
    None
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct AttachedTo {
    index: Option<usize>,
    #[serde(default)]
    card: String,
}

/// What a permanent's controller chose as it entered.
#[derive(Deserialize, Clone, Debug)]
struct ChosenIn {
    kind: String,
    #[serde(default)]
    value: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Permanent {
    card: String,
    #[serde(default)]
    tapped: bool,
    #[serde(default)]
    counters: BTreeMap<String, u32>,
    attached_to: Option<AttachedTo>,
    #[serde(default)]
    sick: bool,
    #[serde(default)]
    damage: u32,
    #[serde(default)]
    token: bool,
    #[serde(default)]
    chosen: Vec<ChosenIn>,
    #[serde(default)]
    face_down: bool,
    #[serde(default)]
    transformed: bool,
    owner: Option<String>,
    #[serde(default)]
    types: Vec<String>,
    power: Option<i32>,
    toughness: Option<i32>,
    loyalty: Option<u32>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Side {
    life: i32,
    #[serde(default)]
    poison: u32,
    #[serde(default)]
    energy: u32,
    #[serde(default)]
    lands_played: u32,
    #[serde(default)]
    mulligans: u32,
    #[serde(default)]
    battlefield: Vec<Permanent>,
    #[serde(default)]
    hand: Vec<String>,
    #[serde(default)]
    graveyard: Vec<String>,
    #[serde(default)]
    exile: Vec<String>,
    #[serde(default)]
    library: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
struct Sides {
    #[serde(rename = "A")]
    a: Side,
    #[serde(rename = "B")]
    b: Side,
}

#[derive(Deserialize, Clone, Debug)]
struct DecisionPoint {
    seat: String,
    kind: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Source {
    record_id: Option<String>,
    ordinal: usize,
}

/// One exported position.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Game {
    schema: u32,
    source: Source,
    game: u8,
    turn: u32,
    active: String,
    step: String,
    decision: DecisionPoint,
    #[serde(default)]
    turn_start: bool,
    players: Sides,
    #[serde(default)]
    legal: Vec<String>,
    #[serde(default)]
    earlier: Vec<Play>,
    #[serde(default)]
    window: Vec<Play>,
    window_complete: bool,
}

/// The four kinds of position a recorded game gives.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    OwnTurn,
    TheirTurn,
    RestOfTurn,
    Mulligan,
}

impl Kind {
    fn principle(self) -> &'static str {
        match self {
            Kind::OwnTurn => "real game: own turn",
            Kind::TheirTurn => "real game: their turn",
            Kind::RestOfTurn => "real game: rest of the turn",
            Kind::Mulligan => "real game: mulligan",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Kind::OwnTurn => "own turn",
            Kind::TheirTurn => "their turn",
            Kind::RestOfTurn => "rest of the turn",
            Kind::Mulligan => "first hand",
        }
    }
}

fn seat_index(s: &str) -> Result<usize, String> {
    match s {
        "A" => Ok(0),
        "B" => Ok(1),
        other => Err(format!("a seat is A or B, not {other}")),
    }
}

const SEATS: [&str; 2] = ["A", "B"];

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\\\""))
}

/// The name this engine knows a card by: its own, or its front face's where
/// the table names both faces.
fn known(pool: &CardPool, name: &str) -> Result<String, String> {
    if pool.lookup(name).is_some() {
        return Ok(name.to_string());
    }
    match name.split_once(" // ") {
        Some((front, _)) if pool.lookup(front).is_some() => Ok(front.to_string()),
        _ => Err(format!("no card named {name}")),
    }
}

/// A target as position lines name it.
fn target(pool: &CardPool, t: &str) -> Result<String, String> {
    match t {
        "player A" | "player B" => Ok(t.to_string()),
        name => known(pool, name).map(|n| quote(&n)),
    }
}

fn zone(pool: &CardPool, key: &str, seat: &str, cards: &[String]) -> Result<Option<String>, String> {
    if cards.is_empty() {
        return Ok(None);
    }
    let names: Vec<String> = cards.iter().map(|c| known(pool, c).map(|n| quote(&n))).collect::<Result<_, _>>()?;
    Ok(Some(format!("{key} {seat}: {}", names.join(", "))))
}

/// The key of the token definition a token on the table is: where several
/// definitions share its name, the one of its size.
fn token(pool: &CardPool, p: &Permanent) -> Result<String, String> {
    let keys = pool.token_keys(&p.card);
    let count = |kind: &str| i32::try_from(p.counters.get(kind).copied().unwrap_or(0)).unwrap_or(0);
    let grown = count("+1/+1") - count("-1/-1");
    let fits = |key: &&str| {
        let def = pool.lookup(key).map(|r| pool.get(r));
        match (def, p.power, p.toughness) {
            (Some(d), Some(power), Some(toughness)) => d.power == Some(power - grown) && d.toughness == Some(toughness - grown),
            (Some(d), _, _) => d.power.is_none(),
            (None, _, _) => false,
        }
    };
    let fitting: Vec<&str> = keys.iter().copied().filter(fits).collect();
    // The plain name where it fits; a definition's own key otherwise.
    match fitting.iter().find(|k| **k == p.card).or(fitting.first()) {
        Some(key) => Ok((*key).to_string()),
        // A token that is a copy of a card (a copied permanent spell) is
        // set up as that card: the two differ once it leaves the battlefield.
        None if keys.is_empty() => known(pool, &p.card).map_err(|_| format!("no token named {}", p.card)),
        None => Err(format!("no {} token of that size", p.card)),
    }
}

/// One permanent as a `battlefield` entry.
fn permanent(pool: &CardPool, p: &Permanent) -> Result<String, String> {
    if p.face_down {
        return Err("a face-down permanent".into());
    }
    if p.transformed {
        return Err(format!("{} is transformed", p.card));
    }
    if p.owner.is_some() {
        return Err(format!("{} is controlled by another player than its owner", p.card));
    }
    let mut s = quote(&if p.token { token(pool, p)? } else { known(pool, &p.card)? });
    if p.tapped {
        s.push_str(" tapped");
    }
    if p.sick {
        s.push_str(" sick");
    }
    if p.damage > 0 {
        s.push_str(&format!(" damaged {}", p.damage));
    }
    match p.chosen.as_slice() {
        [] => {}
        [c] if matches!(c.kind.as_str(), "color" | "creatureType" | "landType") && !c.value.is_empty() => {
            let word = if c.value.contains(' ') { quote(&c.value) } else { c.value.clone() };
            s.push_str(&format!(" chosen {word}"));
        }
        _ => return Err(format!("{} carries a choice a board can't say", p.card)),
    }
    if let Some(host) = &p.attached_to {
        if host.index.is_none() {
            return Err(format!("{} is attached to a player", p.card));
        }
        s.push_str(&format!(" on {}", quote(&known(pool, &host.card)?)));
    }
    let mut counters = p.counters.clone();
    if let Some(n) = p.loyalty.filter(|n| *n > 0) {
        counters.entry("loyalty".into()).or_insert(n);
    }
    let mut kinds: Vec<String> = Vec::new();
    for (kind, n) in counters.iter().filter(|(_, n)| **n > 0) {
        if CounterKind::by_name(kind).is_none() {
            return Err(format!("no counter kind {kind}"));
        }
        kinds.push(format!("{n} {}", kind.replace(' ', "_")));
    }
    if !kinds.is_empty() {
        s.push_str(&format!(" with {}", kinds.join(" and ")));
    }
    Ok(s)
}

/// The setup lines of the board.
fn board(pool: &CardPool, g: &Game) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (seat, side) in SEATS.into_iter().zip([&g.players.a, &g.players.b]) {
        out.push(format!("life {seat} {}", side.life));
        if side.poison > 0 {
            out.push(format!("poison {seat}: {}", side.poison));
        }
        if side.energy > 0 {
            out.push(format!("energy {seat}: {}", side.energy));
        }
        if side.lands_played > 0 {
            out.push(format!("lands_played {seat}: {}", side.lands_played));
        }
        if !side.battlefield.is_empty() {
            let list: Vec<String> = side.battlefield.iter().map(|p| permanent(pool, p)).collect::<Result<_, _>>()?;
            out.push(format!("battlefield {seat}: {}", list.join(", ")));
        }
        out.extend(zone(pool, "hand", seat, &side.hand)?);
        out.extend(zone(pool, "graveyard", seat, &side.graveyard)?);
        out.extend(zone(pool, "exile", seat, &side.exile)?);
        // An empty library is said too: left out, it would be 40 Plains.
        out.push(zone(pool, "library", seat, &side.library)?.unwrap_or_else(|| format!("library {seat}:")));
    }
    Ok(out)
}

/// Lines with a count: the same line said twice becomes `times 2`.
#[derive(Default)]
struct Counted(Vec<(String, u32)>);

impl Counted {
    fn add(&mut self, line: String) {
        match self.0.iter_mut().find(|(l, _)| *l == line) {
            Some((_, n)) => *n += 1,
            None => self.0.push((line, 1)),
        }
    }

    fn lines(self, prefix: &str) -> Vec<String> {
        self.0.into_iter().map(|(l, n)| if n > 1 { format!("{prefix} {l} times {n}") } else { format!("{prefix} {l}") }).collect()
    }
}

/// The seat's own plays as `want` lines.
fn wants(pool: &CardPool, plays: &[&Play], their_turn: bool) -> Result<Vec<String>, String> {
    let mut out = Counted::default();
    for p in plays {
        if let Some(why) = unwritable(pool, p) {
            return Err(why);
        }
        let card = quote(&known(pool, &p.card)?);
        // On the other player's turn the step is the play: a spell held
        // for their end step is another play than one cast in their upkeep.
        let step = if their_turn { format!(" in {}", p.step) } else { String::new() };
        // What the stack held, so that the guide makes the play where it
        // was made: a removal spell after the creature has resolved, a
        // counterspell while the spell is there.
        let when = match p.on_stack.first() {
            Some(top) => format!("{step} after {}", quote(&known(pool, top)?)),
            None => format!("{step} after nothing"),
        };
        match p.verb.as_str() {
            "cast" => match p.targets.as_slice() {
                [one] => out.add(format!("cast {card} at {}{when}", target(pool, one)?)),
                _ => out.add(format!("cast {card}{when}")),
            },
            "play" => out.add(format!("play {card}")),
            "activate" => out.add(format!("activate {card}{when}")),
            // What it attacked is part of the play: the player is said too.
            "attack" => match p.targets.first() {
                Some(t) => out.add(format!("attack {card} at {}", target(pool, t)?)),
                None => out.add(format!("attack {card}")),
            },
            "block" => {
                let blocker = p.targets.first().ok_or("a block without a blocker")?;
                out.add(format!("block {card} with {}", quote(&known(pool, blocker)?)));
            }
            other => return Err(format!("a play of kind {other}")),
        }
    }
    Ok(out.lines("want"))
}

/// The other seat's plays as its script.
fn script(pool: &CardPool, theirs: &[&Play], ours: &[&Play], foe_is_active: bool) -> Result<Vec<String>, String> {
    let mut out = vec!["foe pass".to_string(), "foe as played".to_string()];
    let mut attackers: Vec<String> = Vec::new();
    let mut blocks: Vec<String> = Vec::new();
    for p in theirs {
        if let Some(why) = unwritable(pool, p) {
            return Err(why);
        }
        let card = quote(&known(pool, &p.card)?);
        let after = match p.on_stack.first() {
            Some(top) => format!(" after {}", quote(&known(pool, top)?)),
            None => String::new(),
        };
        let aimed = || -> Result<String, String> {
            if p.targets.is_empty() {
                return Ok(String::new());
            }
            // A script line names one player or cards, never both.
            if p.targets.iter().any(|t| t.starts_with("player ")) {
                return match p.targets.as_slice() {
                    [one] => Ok(format!(" at {one}")),
                    _ => Err("a play aimed at a player and something else".into()),
                };
            }
            let names: Vec<String> = p.targets.iter().map(|t| target(pool, t)).collect::<Result<_, _>>()?;
            Ok(format!(" at {}", names.join(", ")))
        };
        match p.verb.as_str() {
            "cast" => out.push(format!("foe cast {card}{} in {}{after}", aimed()?, p.step)),
            "activate" => out.push(format!("foe activate {card}{} in {}{after}", aimed()?, p.step)),
            "play" => out.push(format!("foe play {card} in {}", p.step)),
            "attack" => attackers.push(match p.targets.first() {
                Some(t) => format!("{card} at {}", target(pool, t)?),
                None => card,
            }),
            "block" => {
                let blocker = p.targets.first().ok_or("a block without a blocker")?;
                blocks.push(format!("foe block {card} with {}", quote(&known(pool, blocker)?)));
            }
            other => return Err(format!("a play of kind {other}")),
        }
    }
    // The attack and the blocks of the game stand as they were made, none
    // included. Where the seat under test did not attack in the game, how
    // the other seat would have blocked is not known and is left to it.
    if foe_is_active {
        out.push(if attackers.is_empty() { "foe attack none".to_string() } else { format!("foe attack {}", attackers.join(", ")) });
    } else if ours.iter().any(|p| p.verb == "attack") {
        if blocks.is_empty() {
            out.push("foe block none".to_string());
        }
        out.append(&mut blocks);
    }
    Ok(out)
}

/// The text of one position, or why there is none.
fn text(pool: &CardPool, g: &Game, tag: &str, kind: Kind, seat: usize) -> Result<(String, String), String> {
    let name = format!("{tag} game {} turn {} {} {} #{}", g.game, g.turn, SEATS[seat], kind.word(), g.source.ordinal);
    let mut lines = vec![format!("principle {}", kind.principle()), format!("source recorded game {tag}, game {}, turn {}, decision {}", g.game, g.turn, g.source.ordinal), format!("seat {}", SEATS[seat])];
    let active = seat_index(&g.active)?;
    if kind == Kind::Mulligan {
        let side = if seat == 0 { &g.players.a } else { &g.players.b };
        if side.mulligans > 0 {
            return Err("not the first hand".into());
        }
        let verb = g.window.first().map(|p| p.verb.as_str()).filter(|v| matches!(*v, "keep" | "mulligan")).ok_or("no keep or mulligan")?;
        lines.push("mulligan".into());
        lines.extend(board(pool, g)?);
        lines.push(format!("start turn 1 {} untap", g.active));
        lines.push(format!("want {verb}"));
    } else {
        if !g.window_complete {
            return Err("the rest of the turn was not replayed whole".into());
        }
        if antikythera_scenario::ast::step_by_name(&g.step).is_none() {
            return Err(format!("no step named {}", g.step));
        }
        let ours: Vec<&Play> = g.window.iter().filter(|p| p.seat == SEATS[seat]).collect();
        let theirs: Vec<&Play> = g.window.iter().filter(|p| p.seat != SEATS[seat]).collect();
        lines.extend(board(pool, g)?);
        // A point where the attack is about to be declared is reached from
        // the step before: this engine asks for the attack on the way in.
        let step = if g.decision.kind == "attack" { "begin_combat" } else { g.step.as_str() };
        lines.push(format!("start turn {} {} {step}", g.turn, g.active));
        lines.extend(script(pool, &theirs, &ours, active != seat)?);
        lines.extend(wants(pool, &ours, active != seat)?);
        lines.push("only".into());
    }
    let mut out = format!("position {} {{\n", quote(&name));
    for l in lines {
        out.push_str("  ");
        out.push_str(&l);
        out.push('\n');
    }
    out.push_str("}\n");
    Ok((name, out))
}

/// What an import found.
#[derive(Serialize, Default, Debug)]
pub struct Imported {
    pub tag: String,
    /// Exported positions read.
    pub read: usize,
    /// Positions written, by principle, for the seats not held out.
    pub dev: BTreeMap<String, usize>,
    /// The same for the held-out seats.
    pub held: BTreeMap<String, usize>,
    /// Positions that could not be written as a board here, by reason.
    pub skipped: BTreeMap<String, usize>,
    /// Positions this engine set up but could not play as recorded, by
    /// reason: written to `unreplayed/`.
    pub unreplayed: BTreeMap<String, usize>,
    /// Boards whose creatures' power and toughness were compared with the
    /// table's, and the cards that differed.
    pub boards_compared: usize,
    pub stats_differ: BTreeMap<String, usize>,
    /// Decisions whose offered plays were compared with the table's, how
    /// many agreed, and the plays only one engine offered.
    pub offers_compared: usize,
    pub offers_same: usize,
    pub offers_differ: BTreeMap<String, usize>,
    /// For each such play, the first position it was seen in.
    pub offers_seen_in: BTreeMap<String, String>,
}

/// Why the board this engine built is not the table's, if it is not.
fn stats_differ(g: &Game, engine: &antikythera_core::engine::Engine) -> Vec<String> {
    let state = engine.state();
    let mut out = Vec::new();
    for (who, side) in [PlayerId(0), PlayerId(1)].into_iter().zip([&g.players.a, &g.players.b]) {
        let mut table: Vec<(String, i32, i32)> = side
            .battlefield
            .iter()
            .filter(|p| p.types.iter().any(|t| t == "creature"))
            .filter_map(|p| Some((p.card.split(" // ").next().unwrap_or(&p.card).to_string(), p.power?, p.toughness?)))
            .collect();
        let mut here: Vec<(String, i32, i32)> = state
            .permanents_of(who)
            .filter_map(|id| state.characteristics(id).filter(|c| c.is_creature()).map(|c| (state.name_of(id).to_string(), c.power(), c.toughness())))
            .collect();
        table.sort();
        here.sort();
        if table != here {
            let told = |v: &[(String, i32, i32)]| v.iter().map(|(n, p, t)| format!("{n} {p}/{t}")).collect::<Vec<_>>().join(", ");
            // Name the cards, not the whole board.
            let only_table: Vec<(String, i32, i32)> = table.iter().filter(|x| !here.contains(x)).cloned().collect();
            let only_here: Vec<(String, i32, i32)> = here.iter().filter(|x| !table.contains(x)).cloned().collect();
            out.push(format!("the table has [{}], this engine [{}]", told(&only_table), told(&only_here)));
        }
    }
    out
}

/// The plays one engine offers at the decision and the other does not.
/// None: this engine's first decision is not the recorded one.
fn offers_differ(g: &Game, p: &Position, engine: &antikythera_core::engine::Engine) -> Option<Vec<String>> {
    let seat = PlayerId(u8::try_from(seat_index(&g.decision.seat).ok()?).ok()?);
    let StepResult::Decision(d) = engine.current() else { return None };
    // (The table's list always has a pass in it: an empty one was not exported.)
    if g.decision.kind != "priority" || d.player != seat || d.kind != DecisionKind::PriorityAction || p.seat != seat || g.legal.is_empty() {
        return None;
    }
    let state = engine.state();
    let side = if seat.0 == 0 { &g.players.a } else { &g.players.b };
    let front = |n: &str| n.split(" // ").next().unwrap_or(n).to_string();
    let mut names: Vec<String> = side.hand.iter().chain(&side.graveyard).chain(&side.exile).map(|n| front(n)).chain(side.battlefield.iter().map(|p| front(&p.card))).collect();
    names.sort();
    names.dedup();
    let mut out = Vec::new();
    for (verb, key, word) in [(Verb::Cast, "cast:", "cast"), (Verb::Play, "land:", "play"), (Verb::Activate, "activate:", "activate")] {
        for name in &names {
            let want = Pattern { verb, name: Some(name.clone()), other: None, during: None, step: None, stack: None };
            let here = (0..d.options.len()).any(|i| positions::option_names(&want, state, d, i));
            let table = g.legal.iter().filter_map(|k| k.strip_prefix(key)).any(|rest| {
                let rest = if verb == Verb::Activate { rest.rsplit_once(':').map_or(rest, |(n, _)| n) } else { rest };
                front(rest) == *name
            });
            match (table, here) {
                (true, false) => out.push(format!("only the table offers {word} {name}")),
                (false, true) => out.push(format!("only this engine offers {word} {name}")),
                _ => {}
            }
        }
    }
    Some(out)
}

/// Why this engine does not stand where the table stood once it has set the
/// position up, if it does not. This engine runs the start step from its
/// top, so a trigger of that step the table had already resolved happens
/// again, and a start in the draw step draws again.
fn starts_elsewhere(g: &Game, engine: &antikythera_core::engine::Engine) -> Option<String> {
    let state = engine.state();
    let StepResult::Decision(d) = engine.current() else { return Some("the game does not wait for a play at the start".into()) };
    if d.kind != DecisionKind::PriorityAction || !state.stack.is_empty() {
        return Some("a trigger of the start step happens again".into());
    }
    for (who, side) in [PlayerId(0), PlayerId(1)].into_iter().zip([&g.players.a, &g.players.b]) {
        let here = state.player(who);
        if (here.hand.len(), here.library.len(), here.graveyard.len(), here.life) != (side.hand.len(), side.library.len(), side.graveyard.len(), side.life) {
            return Some("cards or life moved as the start step began".into());
        }
    }
    None
}

/// Whether the guide gets through the position making the recorded plays,
/// each of them once and no other, while the other seat's script plays out.
fn replays(pool: &Arc<CardPool>, p: &Position) -> Result<(), String> {
    for k in 0..REPLAY_SEEDS {
        let o = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| positions::play(pool, p, &Seat::Guide, "pilot", 0x7ea1 + k))).unwrap_or_else(|_| Err("the engine panicked".into()))?;
        if let Some(first) = o.unfired.first() {
            return Err(format!("the other seat's {first} never happened"));
        }
        let broken = positions::broken(p, &o);
        if let Some(first) = broken.first() {
            return Err(format!("the recorded plays could not all be made: {}", first.split('"').next().unwrap_or(first).trim()));
        }
        let a = positions::agreement(p, &o);
        if a.made != a.wanted || a.extra != 0 {
            return Err("the recorded plays were not made one for one".into());
        }
    }
    Ok(())
}

pub struct Options<'a> {
    pub out: &'a Path,
    /// Seats (`A`, `B`) whose positions are kept apart in `held/`.
    pub held: &'a [String],
    /// What the positions are named after instead of the record's id.
    pub tag: Option<&'a str>,
}

/// Read exported positions and write the `.pos` files.
pub fn import(pool: &Arc<CardPool>, input: &Path, opts: &Options) -> Result<Imported, String> {
    let body = std::fs::read_to_string(input).map_err(|e| format!("{}: {e}", input.display()))?;
    let held: Vec<usize> = opts.held.iter().map(|s| seat_index(s)).collect::<Result<_, _>>()?;
    let mut report = Imported::default();
    let mut games: Vec<Game> = Vec::new();
    for (n, line) in body.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        let v: serde_json::Value = serde_json::from_str(line).map_err(|e| format!("{} line {}: {e}", input.display(), n + 1))?;
        if v["t"] != "position" {
            continue;
        }
        let g: Game = serde_json::from_value(v).map_err(|e| format!("{} line {}: {e}", input.display(), n + 1))?;
        if g.schema != SCHEMA {
            return Err(format!("{} line {}: position schema {} (this reads {SCHEMA})", input.display(), n + 1, g.schema));
        }
        games.push(g);
    }
    report.read = games.len();
    let tag = match opts.tag {
        Some(t) => t.to_string(),
        // The record's id up to its first dash names the table.
        None => games.first().and_then(|g| g.source.record_id.as_deref()).and_then(|id| id.split('-').next()).unwrap_or("game").to_string(),
    };
    report.tag = tag.clone();
    let file = PathBuf::from(format!("{tag}.pos"));
    let mut files: BTreeMap<&'static str, String> = BTreeMap::new();
    for g in &games {
        let decider = seat_index(&g.decision.seat)?;
        let active = seat_index(&g.active)?;
        let made: Vec<(Kind, usize)> = match (g.decision.kind.as_str(), g.turn_start) {
            ("mulligan", _) => vec![(Kind::Mulligan, decider)],
            (_, true) => vec![(Kind::OwnTurn, active), (Kind::TheirTurn, 1 - active)],
            // Before any play of the turn: the turn's first position asks
            // the same of both players.
            (_, false) if g.earlier.is_empty() => {
                *report.skipped.entry("the same decision as the turn's first position".into()).or_default() += 1;
                continue;
            }
            (_, false) => vec![(Kind::RestOfTurn, decider)],
        };
        for (kind, seat) in made {
            let (name, body) = match text(pool, g, &tag, kind, seat) {
                Ok(x) => x,
                Err(reason) => {
                    *report.skipped.entry(reason).or_default() += 1;
                    continue;
                }
            };
            // Read back the way `hillsim positions` will read it.
            let set_up = positions::parse(&body, &file).and_then(|mut v| {
                positions::validate(pool, &v)?;
                let p = v.pop().ok_or("no position")?;
                let engine = positions::start(pool, &p, 1)?;
                Ok((p, engine))
            });
            let (p, engine) = match set_up {
                Ok(x) => x,
                Err(reason) => {
                    // The position's own name says nothing about why.
                    let reason = reason.replace(&format!("position \"{name}\": "), "");
                    *report.skipped.entry(reason).or_default() += 1;
                    continue;
                }
            };
            let mut why: Option<String> = None;
            if kind != Kind::Mulligan {
                report.boards_compared += 1;
                let stats = stats_differ(g, &engine);
                for s in &stats {
                    *report.stats_differ.entry(s.clone()).or_default() += 1;
                }
                if !stats.is_empty() {
                    why = Some("a creature's power or toughness differs".into());
                }
                if why.is_none() {
                    why = starts_elsewhere(g, &engine);
                }
                // Offers are compared only where this engine stands where
                // the table stood: a board with an effect this engine does
                // not have, or a trigger on the stack, offers other plays
                // for that reason alone.
                if let Some(diff) = offers_differ(g, &p, &engine).filter(|_| why.is_none()) {
                    report.offers_compared += 1;
                    report.offers_same += usize::from(diff.is_empty());
                    // A play only this engine offers is one the table had
                    // ruled out: a loyalty ability already used this turn.
                    if diff.iter().any(|d| d.starts_with("only this engine")) {
                        why = Some("this engine offers a play the table did not".into());
                    }
                    for d in diff {
                        report.offers_seen_in.entry(d.clone()).or_insert_with(|| name.clone());
                        *report.offers_differ.entry(d).or_default() += 1;
                    }
                }
                if why.is_none() {
                    why = replays(pool, &p).err();
                }
            }
            let to = match (&why, held.contains(&seat)) {
                (Some(reason), is_held) => {
                    *report.unreplayed.entry(reason.clone()).or_default() += 1;
                    if is_held { "held-unreplayed" } else { "unreplayed" }
                }
                (None, true) => {
                    *report.held.entry(kind.principle().to_string()).or_default() += 1;
                    "held"
                }
                (None, false) => {
                    *report.dev.entry(kind.principle().to_string()).or_default() += 1;
                    "dev"
                }
            };
            let entry = files.entry(to).or_default();
            if let Some(reason) = &why {
                entry.push_str(&format!("# not replayed: {reason}\n"));
            }
            entry.push_str(&body);
            entry.push('\n');
        }
    }
    for (dir, body) in &files {
        let dir = opts.out.join(dir);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(&file);
        let head = format!("# Positions from recorded game {tag}, written by `hillsim import-positions`.\n\n");
        std::fs::write(&path, head + body).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    // An import replaces every partition of its tag, once the new ones are written: a seat held
    // out this time must leave nothing of an earlier import in dev, nor the other way.
    for dir in ["dev", "held", "unreplayed", "held-unreplayed"].into_iter().filter(|d| !files.contains_key(d)) {
        let path = opts.out.join(dir).join(&file);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", path.display())),
            _ => {}
        }
    }
    let path = opts.out.join(format!("{tag}.import.json"));
    std::fs::create_dir_all(opts.out).map_err(|e| format!("{}: {e}", opts.out.display()))?;
    std::fs::write(&path, serde_json::to_string_pretty(&report).map_err(|e| e.to_string())? + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(report)
}

pub fn print(r: &Imported) {
    let total = |m: &BTreeMap<String, usize>| m.values().sum::<usize>();
    println!("{}: {} exported positions read", r.tag, r.read);
    for (title, m) in [("written", &r.dev), ("written, held-out seat", &r.held)] {
        if !m.is_empty() {
            println!("  {title}: {}", total(m));
            for (k, n) in m {
                println!("    {n:>4}  {k}");
            }
        }
    }
    for (title, m) in [("set up but not replayed as recorded", &r.unreplayed), ("not set up", &r.skipped)] {
        if !m.is_empty() {
            println!("  {title}: {}", total(m));
            let mut rows: Vec<(&String, &usize)> = m.iter().collect();
            rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            for (k, n) in rows {
                println!("    {n:>4}  {k}");
            }
        }
    }
    println!("  boards whose creatures were compared with the table's: {}, {} with a difference", r.boards_compared, total(&r.stats_differ));
    println!("  decisions whose offered plays were compared: {}, {} the same", r.offers_compared, r.offers_same);
    let mut rows: Vec<(&String, &usize)> = r.offers_differ.iter().collect();
    rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    for (k, n) in rows.into_iter().take(20) {
        println!("    {n:>4}  {k} (first: {})", r.offers_seen_in.get(k).map_or("", String::as_str));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn pool() -> Arc<CardPool> {
        Arc::new(antikythera_dsl::builtin_pool())
    }

    fn out_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hillsim-real-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// A player's side of an exported position: 20 life, a library, and
    /// whatever `more` says.
    fn side(library: &str, more: Value) -> Value {
        let mut v = json!({ "life": 20, "battlefield": [], "hand": [], "graveyard": [], "exile": [], "library": vec![library; 8] });
        for (k, x) in more.as_object().expect("an object") {
            v[k] = x.clone();
        }
        v
    }

    /// An exported position at a point inside player A's third turn.
    fn exported(ordinal: usize, a: Value, b: Value, more: Value) -> Value {
        let mut v = json!({
            "t": "position", "schema": SCHEMA, "projection": "full",
            "source": { "kind": "phase-log", "recordId": "TEST-1-abc", "ordinal": ordinal, "line": ordinal + 2, "build": "test" },
            "game": 1, "turn": 3, "active": "A", "step": "precombat_main",
            "decision": { "seat": "A", "kind": "priority" },
            "players": { "A": a, "B": b },
            "earlier": [{ "seat": "A", "verb": "play", "card": "Island", "step": "precombat_main", "ordinal": 1 }],
            "window": [], "windowComplete": true,
        });
        for (k, x) in more.as_object().expect("an object") {
            v[k] = x.clone();
        }
        v
    }

    fn play(seat: &str, verb: &str, card: &str, step: &str, more: Value) -> Value {
        let mut v = json!({ "seat": seat, "verb": verb, "card": card, "step": step, "ordinal": 5 });
        for (k, x) in more.as_object().expect("an object") {
            v[k] = x.clone();
        }
        v
    }

    fn import_lines(name: &str, lines: &[Value], held: &[String]) -> (Imported, PathBuf) {
        let out = out_dir(name);
        std::fs::create_dir_all(&out).expect("a temp dir");
        let input = out.join("in.jsonl");
        let body: String = std::iter::once(json!({ "t": "header", "schema": SCHEMA })).chain(lines.iter().cloned()).map(|l| format!("{l}\n")).collect();
        std::fs::write(&input, body).expect("the input is written");
        let report = import(&pool(), &input, &Options { out: &out, held, tag: None }).expect("the import runs");
        (report, out)
    }

    fn read(out: &Path, dir: &str) -> String {
        std::fs::read_to_string(out.join(dir).join("TEST.pos")).unwrap_or_default()
    }

    /// The seam with the game table: the positions its exporter wrote from
    /// a recorded game (`fixtures/seam/positions/`, written by server-core's
    /// `a_recorded_game_exports_positions_for_the_simulator`) come out as
    /// positions this engine replays play for play, and a pilot is scored
    /// on them.
    #[test]
    fn the_tables_export_becomes_positions_the_guide_replays() {
        let pool = pool();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/seam/positions/recorded-game.jsonl");
        let out = out_dir("seam");
        let report = import(&pool, &fixture, &Options { out: &out, held: &["B".to_string()], tag: Some("seam") }).expect("the fixture reads");
        assert!(report.read >= 10, "{report:?}");
        // Every card of the fixture's lists is a card here.
        assert!(report.skipped.keys().all(|k| !k.starts_with("no card named")), "{:?}", report.skipped);
        for kind in ["real game: own turn", "real game: their turn"] {
            assert!(report.dev.get(kind).copied().unwrap_or(0) + report.held.get(kind).copied().unwrap_or(0) >= 2, "{kind}: {report:?}");
        }
        // On lists this plain the two engines offer the same plays.
        assert!(report.offers_compared > 0 && report.offers_same * 10 >= report.offers_compared * 9, "{report:?}");
        for (dir, seat) in [("dev", PlayerId(0)), ("held", PlayerId(1))] {
            let all = positions::load(&[out.join(dir)]).expect("the written file reads");
            positions::validate(&pool, &all).expect("every name is a card");
            assert!(all.iter().all(|p| p.seat == seat), "{dir} holds one seat's positions");
            // Other seeds than the import replayed on.
            let r = positions::run(&pool, &all, &Seat::Guide, "pilot", 2, 99);
            let failed: Vec<&str> = r.rows.iter().filter(|row| row.passes != row.runs || row.error.is_some()).map(|row| row.name.as_str()).collect();
            assert!(failed.is_empty(), "the guide can't replay {failed:?}");
        }
        let all = positions::load(&[out.join("dev")]).expect("the written file reads");
        let r = positions::run(&pool, &all, &Seat::Pilot("skilled-fast"), "pilot", 2, 1);
        assert!(r.rows.iter().all(|row| row.error.is_none()));
        assert!(!r.agreement.is_empty(), "a pilot's plays are counted against the recorded ones");
        let _ = std::fs::remove_dir_all(&out);
    }

    /// What has happened earlier in the turn and what was chosen as a
    /// permanent entered are part of the board: the land already played, a
    /// land's chosen type (the spell is paid with its blue mana), a token
    /// told from the others of its name by its size, a creature that came
    /// this turn.
    #[test]
    fn a_point_inside_a_turn_is_set_up_as_it_stood() {
        let a = side(
            "Island",
            json!({
                "landsPlayed": 1,
                "hand": ["Opt", "Island"],
                "battlefield": [
                    { "card": "Multiversal Passage", "types": ["land"], "chosen": [{ "kind": "landType", "value": "Island" }] },
                    { "card": "Illusion", "types": ["creature"], "token": true, "sick": true, "power": 1, "toughness": 1 },
                ],
            }),
        );
        let line = exported(4, a, side("Forest", json!({})), json!({ "window": [play("A", "cast", "Opt", "precombat_main", json!({}))] }));
        let (report, out) = import_lines("inside", &[line], &[]);
        assert_eq!(report.dev.get("real game: rest of the turn"), Some(&1), "{report:?}");
        let text = read(&out, "dev");
        for said in ["lands_played A: 1", "\"Multiversal Passage\" chosen Island", "\"1/1 blue Illusion creature\" sick", "start turn 3 A precombat_main", "foe as played", "want cast \"Opt\" after nothing", "only"] {
            assert!(text.contains(said), "no `{said}` in\n{text}");
        }
        // The same board with the land's choice left out can't pay for the
        // spell, and is set aside for it.
        let a = side("Island", json!({ "landsPlayed": 1, "hand": ["Opt"], "battlefield": [{ "card": "Multiversal Passage", "types": ["land"] }] }));
        let line = exported(4, a, side("Forest", json!({})), json!({ "window": [play("A", "cast", "Opt", "precombat_main", json!({}))] }));
        let (report, out) = import_lines("unpaid", &[line], &[]);
        assert!(report.dev.is_empty(), "{report:?}");
        assert!(report.unreplayed.keys().any(|k| k.starts_with("the recorded plays could not all be made")), "{report:?}");
        assert!(read(&out, "unreplayed").contains("# not replayed: the recorded plays could not all be made"));
        let _ = std::fs::remove_dir_all(&out);
    }

    /// An attack is set up from the step before it, the other seat blocks
    /// as it blocked in the game, and a seat named as held out has its
    /// positions kept apart.
    #[test]
    fn an_attack_and_the_blocks_it_met_are_replayed() {
        let bears = json!({ "card": "Grizzly Bears", "types": ["creature"], "power": 2, "toughness": 2 });
        let giant = json!({ "card": "Hill Giant", "types": ["creature"], "power": 3, "toughness": 3 });
        let window = json!([
            play("A", "attack", "Grizzly Bears", "declare_attackers", json!({ "targets": ["player B"] })),
            play("B", "block", "Grizzly Bears", "declare_blockers", json!({ "targets": ["Hill Giant"] })),
        ]);
        let line = exported(
            7,
            side("Forest", json!({ "battlefield": [bears, bears] })),
            side("Mountain", json!({ "battlefield": [giant] })),
            json!({ "step": "declare_attackers", "decision": { "seat": "A", "kind": "attack" }, "window": window }),
        );
        let (report, out) = import_lines("attack", std::slice::from_ref(&line), &[]);
        assert_eq!(report.dev.get("real game: rest of the turn"), Some(&1), "{report:?}");
        let text = read(&out, "dev");
        assert!(text.contains("start turn 3 A begin_combat") && text.contains("foe block \"Grizzly Bears\" with \"Hill Giant\""), "{text}");
        // One Bears attacked and was blocked by the Giant: it is gone, the
        // other one stayed home, and no damage reached the player.
        let p = positions::parse(&text, Path::new("TEST.pos")).expect("the position reads").remove(0);
        let o = positions::play(&pool(), &p, &Seat::Guide, "pilot", 3).expect("the position plays");
        assert_eq!(o.board[0].iter().filter(|n| *n == "Grizzly Bears").count(), 1);
        assert_eq!(o.life[1], 20);
        // The same position with seat A held out goes to `held/` and
        // nowhere else.
        let (report, out) = import_lines("held", &[line], &["A".to_string()]);
        assert!(report.dev.is_empty() && report.held.values().sum::<usize>() == 1, "{report:?}");
        assert!(read(&out, "dev").is_empty() && read(&out, "held").contains("seat A"));
        let _ = std::fs::remove_dir_all(&out);
    }

    /// The first point of a turn asks both players: the turn's own player
    /// for the turn, the other for what they did in it, each with the
    /// other's plays as a script.
    #[test]
    fn a_turns_first_point_gives_each_seat_its_position() {
        let window = json!([
            play("A", "play", "Mountain", "precombat_main", json!({})),
            play("A", "cast", "Grizzly Bears", "precombat_main", json!({})),
            play("B", "cast", "Shock", "precombat_main", json!({ "targets": ["Grizzly Bears"], "onStack": [] })),
        ]);
        let forest = json!({ "card": "Forest", "types": ["land"] });
        let mountain = json!({ "card": "Mountain", "types": ["land"] });
        let line = exported(
            9,
            side("Forest", json!({ "hand": ["Mountain", "Grizzly Bears"], "battlefield": [forest] })),
            side("Mountain", json!({ "hand": ["Shock"], "battlefield": [mountain] })),
            json!({ "step": "upkeep", "turnStart": true, "earlier": [], "window": window }),
        );
        let (report, out) = import_lines("first", &[line], &[]);
        assert_eq!(report.dev.get("real game: own turn"), Some(&1), "{report:?}");
        assert_eq!(report.dev.get("real game: their turn"), Some(&1), "{report:?}");
        let text = read(&out, "dev");
        for said in [
            "seat A",
            "foe cast \"Shock\" at \"Grizzly Bears\" in precombat_main",
            "want play \"Mountain\"",
            "seat B",
            "foe play \"Mountain\" in precombat_main",
            "foe cast \"Grizzly Bears\" in precombat_main",
            "foe attack none",
            "want cast \"Shock\" at \"Grizzly Bears\" in precombat_main after nothing",
        ] {
            assert!(text.contains(said), "no `{said}` in\n{text}");
        }
        let _ = std::fs::remove_dir_all(&out);
    }

    /// What a board can't say is not written as if it could: each such
    /// position is counted under its reason.
    #[test]
    fn what_a_board_cant_say_is_set_aside_with_the_reason() {
        let plain = || side("Forest", json!({}));
        let with = |permanent: Value| side("Forest", json!({ "battlefield": [permanent] }));
        let lines = [
            exported(1, with(json!({ "card": "Grizzly Bears", "faceDown": true, "types": ["creature"] })), plain(), json!({})),
            exported(2, with(json!({ "card": "Grizzly Bears", "owner": "B", "types": ["creature"] })), plain(), json!({})),
            exported(3, with(json!({ "card": "Forest", "types": ["land"], "chosen": [{ "kind": "other" }] })), plain(), json!({})),
            exported(4, with(json!({ "card": "Not A Card Anywhere", "types": ["creature"] })), plain(), json!({})),
            exported(5, plain(), plain(), json!({ "windowComplete": false })),
            // The turn's player before any play of the turn, at a later point.
            exported(6, plain(), plain(), json!({ "earlier": [] })),
            // A second hand.
            exported(7, side("Forest", json!({ "mulligans": 1, "hand": ["Forest"] })), plain(), json!({ "decision": { "seat": "A", "kind": "mulligan" }, "window": [{ "seat": "A", "verb": "keep", "step": "untap", "ordinal": 7 }] })),
            // Grizzly Bears is a 2/2 here: the table's 5/5 came from an
            // effect a board does not carry.
            exported(8, with(json!({ "card": "Grizzly Bears", "types": ["creature"], "power": 5, "toughness": 5 })), plain(), json!({})),
        ];
        let (report, out) = import_lines("lossy", &lines, &[]);
        assert!(report.dev.is_empty() && report.held.is_empty(), "{report:?}");
        for reason in [
            "a face-down permanent",
            "Grizzly Bears is controlled by another player than its owner",
            "Forest carries a choice a board can't say",
            "no card named Not A Card Anywhere",
            "the rest of the turn was not replayed whole",
            "the same decision as the turn's first position",
            "not the first hand",
        ] {
            assert_eq!(report.skipped.get(reason), Some(&1), "{reason}: {:?}", report.skipped);
        }
        assert_eq!(report.unreplayed.get("a creature's power or toughness differs"), Some(&1), "{report:?}");
        assert_eq!(report.read, lines.len());
        let _ = std::fs::remove_dir_all(&out);
    }

    /// A play a line can't say in full is not written as the part it can
    /// say: X, a spell cast another way, a play of a kind with no line.
    #[test]
    fn a_play_no_line_says_in_full_is_set_aside() {
        let a = || side("Forest", json!({ "hand": ["Grizzly Bears"], "battlefield": [{ "card": "Forest", "types": ["land"] }, { "card": "Forest", "types": ["land"] }] }));
        let b = || side("Forest", json!({}));
        let cast = |more: Value| json!({ "window": [play("A", "cast", "Grizzly Bears", "precombat_main", more)] });
        let lines = [
            exported(1, a(), b(), cast(json!({ "x": 2 }))),
            exported(2, a(), b(), cast(json!({ "variant": "Warp" }))),
            exported(3, a(), b(), json!({ "window": [play("A", "other", "CrewVehicle", "precombat_main", json!({}))] })),
            // The other seat's play too.
            exported(4, a(), b(), json!({ "window": [play("A", "cast", "Grizzly Bears", "precombat_main", json!({})), play("B", "other", "TurnFaceUp", "end", json!({}))] })),
        ];
        let (report, out) = import_lines("unsaid", &lines, &[]);
        assert!(report.dev.is_empty() && report.unreplayed.is_empty(), "{report:?}");
        for reason in ["a spell or ability with X", "a spell cast another way (Warp)", "a play no line here says (CrewVehicle)", "a play no line here says (TurnFaceUp)"] {
            assert_eq!(report.skipped.get(reason), Some(&1), "{reason}: {:?}", report.skipped);
        }
        let _ = std::fs::remove_dir_all(&out);
    }

    /// A position is kept only where this engine stands where the table
    /// stood and the guide makes the recorded plays one for one. Each of
    /// these passed for a replay before it was looked at this closely.
    #[test]
    fn a_position_that_does_not_replay_as_recorded_is_not_kept() {
        let island = || json!({ "card": "Island", "types": ["land"] });
        // The same spell twice, the second in response to the first: the
        // guide's one cast answers to both lines.
        let twice = exported(
            5,
            side("Island", json!({ "landsPlayed": 1, "hand": ["Opt", "Opt"], "battlefield": [island(), island()] })),
            side("Forest", json!({})),
            json!({ "window": [play("A", "cast", "Opt", "precombat_main", json!({})), play("A", "cast", "Opt", "precombat_main", json!({ "onStack": ["Opt"] }))] }),
        );
        let (report, out) = import_lines("twice", &[twice], &[]);
        assert!(report.dev.is_empty(), "{report:?}");
        assert_eq!(report.unreplayed.get("the recorded plays were not made one for one"), Some(&1), "{report:?}");
        let _ = std::fs::remove_dir_all(&out);

        // The table had ruled a play out (its list of plays has no Opt, as
        // after a planeswalker's one activation a turn) and this engine
        // offers it.
        let ruled_out = exported(
            6,
            side("Island", json!({ "landsPlayed": 1, "hand": ["Opt"], "battlefield": [island()] })),
            side("Forest", json!({})),
            json!({ "legal": ["pass"] }),
        );
        let (report, out) = import_lines("ruled-out", &[ruled_out], &[]);
        assert!(report.dev.is_empty(), "{report:?}");
        assert_eq!(report.unreplayed.get("this engine offers a play the table did not"), Some(&1), "{report:?}");
        let _ = std::fs::remove_dir_all(&out);

        // A turn's first point in the upkeep, after Phyrexian Arena's
        // trigger had resolved at the table: here it would resolve again.
        // The held-out seat's copy is set aside apart from the other's.
        let arena = json!({ "card": "Phyrexian Arena", "types": ["enchantment"] });
        let upkeep = exported(
            7,
            side("Swamp", json!({ "battlefield": [arena] })),
            side("Forest", json!({})),
            json!({ "step": "upkeep", "turnStart": true, "earlier": [] }),
        );
        let (report, out) = import_lines("again", &[upkeep], &["A".to_string()]);
        assert!(report.dev.is_empty() && report.held.is_empty(), "{report:?}");
        assert_eq!(report.unreplayed.get("a trigger of the start step happens again"), Some(&2), "{report:?}");
        assert!(read(&out, "held-unreplayed").contains("seat A") && !read(&out, "held-unreplayed").contains("seat B"));
        assert!(read(&out, "unreplayed").contains("seat B") && !read(&out, "unreplayed").contains("seat A"));
        let _ = std::fs::remove_dir_all(&out);
    }

    /// Importing a game again with another seat held out moves its
    /// positions: nothing of the earlier import stays where the held-out
    /// seat's positions could be trained on.
    #[test]
    fn importing_again_with_another_held_seat_leaves_no_old_partition() {
        let arena = json!({ "card": "Phyrexian Arena", "types": ["enchantment"] });
        let upkeep = exported(
            7,
            side("Swamp", json!({ "battlefield": [arena] })),
            side("Forest", json!({})),
            json!({ "step": "upkeep", "turnStart": true, "earlier": [] }),
        );
        let (_, out) = import_lines("again-held", &[upkeep], &[]);
        assert!(read(&out, "unreplayed").contains("seat A"));
        let both = ["A".to_string(), "B".to_string()];
        import(&pool(), &out.join("in.jsonl"), &Options { out: &out, held: &both, tag: None }).expect("the import runs again");
        assert!(read(&out, "held-unreplayed").contains("seat A") && read(&out, "held-unreplayed").contains("seat B"));
        assert!(!out.join("unreplayed").join("TEST.pos").exists(), "the earlier import is still in unreplayed: {}", read(&out, "unreplayed"));
        let _ = std::fs::remove_dir_all(&out);
    }

    /// Offered plays are compared only where the board is the table's: a
    /// board with an effect this engine does not carry offers other plays
    /// for that reason, so it is filed under the board's reason and adds
    /// nothing to the list of plays the engines disagree on.
    #[test]
    fn offered_plays_are_compared_only_on_a_board_that_matches() {
        let line = |ordinal: usize, size: i32| {
            exported(
                ordinal,
                side(
                    "Island",
                    json!({ "landsPlayed": 1, "hand": ["Opt"], "battlefield": [
                        { "card": "Island", "types": ["land"] },
                        { "card": "Grizzly Bears", "types": ["creature"], "power": size, "toughness": size },
                    ] }),
                ),
                side("Forest", json!({})),
                json!({ "legal": ["pass"] }),
            )
        };
        // The table's Bears are a 5/5 by an effect a board does not carry.
        let (report, out) = import_lines("offers-off", &[line(5, 5)], &[]);
        assert_eq!(report.unreplayed.get("a creature's power or toughness differs"), Some(&1), "{report:?}");
        assert_eq!(report.offers_compared, 0, "{report:?}");
        assert!(report.offers_differ.is_empty(), "{report:?}");
        let _ = std::fs::remove_dir_all(&out);

        // The same board at the card's own size: compared, and the play
        // only this engine offers names the position it was seen in.
        let (report, out) = import_lines("offers-on", &[line(6, 2)], &[]);
        assert_eq!(report.offers_compared, 1, "{report:?}");
        assert_eq!(report.offers_differ.get("only this engine offers cast Opt"), Some(&1), "{report:?}");
        assert!(report.offers_seen_in.get("only this engine offers cast Opt").is_some_and(|n| n.ends_with("#6")), "{report:?}");
        let _ = std::fs::remove_dir_all(&out);
    }

    /// Two creatures of one name that attacked different things are two
    /// plays: one at the planeswalker, one at the player, and the replay
    /// sends them so.
    #[test]
    fn same_named_attackers_keep_what_each_attacked() {
        let bears = || json!({ "card": "Grizzly Bears", "types": ["creature"], "power": 2, "toughness": 2 });
        let teferi = json!({ "card": "Teferi, Hero of Dominaria", "types": ["planeswalker"], "loyalty": 2, "counters": { "loyalty": 2 } });
        let window = json!([
            play("A", "attack", "Grizzly Bears", "declare_attackers", json!({ "targets": ["Teferi, Hero of Dominaria"] })),
            play("A", "attack", "Grizzly Bears", "declare_attackers", json!({ "targets": ["player B"] })),
        ]);
        let line = exported(
            10,
            side("Forest", json!({ "battlefield": [bears(), bears()] })),
            side("Plains", json!({ "battlefield": [teferi] })),
            json!({ "step": "declare_attackers", "decision": { "seat": "A", "kind": "attack" }, "window": window }),
        );
        let (report, out) = import_lines("split", &[line.clone()], &[]);
        assert_eq!(report.dev.get("real game: rest of the turn"), Some(&1), "{report:?}");
        let text = read(&out, "dev");
        for said in ["want attack \"Grizzly Bears\" at \"Teferi, Hero of Dominaria\"", "want attack \"Grizzly Bears\" at player B"] {
            assert!(text.contains(said), "no `{said}` in\n{text}");
        }
        let p = positions::parse(&text, Path::new("TEST.pos")).expect("the position reads").remove(0);
        let o = positions::play(&pool(), &p, &Seat::Guide, "pilot", 3).expect("the position plays");
        assert_eq!((o.life[1], o.board[1].iter().filter(|n| *n == "Teferi, Hero of Dominaria").count()), (18, 0));
        let _ = std::fs::remove_dir_all(&out);

        // Seen from the other seat the same attack is the script: both
        // Bears attack as they did, whatever that seat's pilot would do.
        let mut theirs = line;
        theirs["step"] = "upkeep".into();
        theirs["turnStart"] = true.into();
        theirs["earlier"] = json!([]);
        theirs["decision"] = json!({ "seat": "A", "kind": "priority" });
        let (report, out) = import_lines("split-theirs", &[theirs], &[]);
        assert_eq!(report.dev.get("real game: their turn"), Some(&1), "{report:?}");
        let text = read(&out, "dev");
        let said = "foe attack \"Grizzly Bears\" at \"Teferi, Hero of Dominaria\", \"Grizzly Bears\" at player B";
        assert!(text.contains(said), "no `{said}` in\n{text}");
        let p = positions::parse(&text, Path::new("TEST.pos")).expect("the positions read").into_iter().find(|p| p.name.contains(" B their turn")).expect("seat B's position");
        let o = positions::play(&pool(), &p, &Seat::Guide, "pilot", 3).expect("the position plays");
        assert_eq!((o.life[1], o.board[1].iter().filter(|n| *n == "Teferi, Hero of Dominaria").count()), (18, 0));
        let _ = std::fs::remove_dir_all(&out);
    }
}
