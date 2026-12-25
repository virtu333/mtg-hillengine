//! A pilot that is another program: `ext:COMMAND`.
//!
//! hillsim starts COMMAND (through `sh -c`) once a game and talks to it in
//! JSON lines, one decision at a time. The program sees what its seat may
//! see and nothing else: the seat's view of the game as text, the options
//! as text, the visible events since its last decision, and the rules text
//! of every card it has seen. It answers with the index of an option. So a
//! language model, a trained policy in Python or a person at a terminal is
//! scored by `hillsim positions` and `hillsim eval` like any other pilot.
//! The protocol is in `eval/README.md`.
//!
//! A decision with one option is not asked. An answer that is late, not
//! JSON or out of range is a fault: it is counted, and the first option is
//! taken. A scorecard says how many faults its player made.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use antikythera_agents::Agent;
use antikythera_core::card::{CardDef, CardType, Supertype};
use antikythera_core::decision::{ChoiceId, Decision, DecisionKind};
use antikythera_core::ids::ObjId;
use antikythera_core::state::GameState;
use serde_json::{Value, json};

/// The protocol's version, in the first message of a game.
pub const PROTOCOL: u32 = 1;

static GAMES: AtomicU64 = AtomicU64::new(0);
static ASKED: AtomicU64 = AtomicU64::new(0);
static FAULTS: AtomicU64 = AtomicU64::new(0);

/// Decisions external players were asked in this process, and the faults
/// among them.
pub fn counts() -> (u64, u64) {
    (ASKED.load(Ordering::Relaxed), FAULTS.load(Ordering::Relaxed))
}

/// Seconds an external player has for one answer (`HILLSIM_EXT_TIMEOUT`,
/// default 120).
fn timeout() -> Duration {
    let secs = std::env::var("HILLSIM_EXT_TIMEOUT").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(120);
    Duration::from_secs(secs.max(1))
}

/// A card's cost, type line, size and rules text.
pub fn card_text(def: &CardDef) -> String {
    let mut s = def.name.clone();
    let cost = def.mana_cost.to_string();
    if !cost.is_empty() {
        let _ = write!(s, " {cost}");
    }
    let mut types: Vec<String> = Vec::new();
    for st in [Supertype::Basic, Supertype::Legendary, Supertype::Snow, Supertype::World] {
        if def.supertypes.contains(st) {
            types.push(format!("{st:?}"));
        }
    }
    for t in [CardType::Artifact, CardType::Battle, CardType::Creature, CardType::Enchantment, CardType::Instant, CardType::Kindred, CardType::Land, CardType::Planeswalker, CardType::Sorcery] {
        if def.types.contains(t) {
            types.push(format!("{t:?}"));
        }
    }
    let _ = write!(s, " | {}", types.join(" "));
    if !def.subtypes.is_empty() {
        let _ = write!(s, " - {}", def.subtypes.join(" "));
    }
    if let (Some(p), Some(t)) = (def.power, def.toughness) {
        let _ = write!(s, " | {p}/{t}");
    }
    if def.loyalty > 0 {
        let _ = write!(s, " | loyalty {}", def.loyalty);
    }
    if !def.oracle_text.is_empty() {
        let _ = write!(s, " | {}", def.oracle_text.replace('\n', " / "));
    }
    s
}

/// The decision's kind as one word (`PriorityAction`, `ChooseTarget`).
fn kind_word(d: &Decision) -> String {
    let text = format!("{:?}", d.kind);
    text.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("").to_string()
}

/// What the decision is about, where its kind names a card: the options
/// alone don't say which attacker a target is for, or whose "you may".
fn about(state: &GameState, d: &Decision) -> String {
    match d.kind {
        DecisionKind::ChooseTarget { spell, index } => format!("target {} of {}", index + 1, state.name_of(spell)),
        DecisionKind::ChooseAttackTarget { attacker } => format!("what {} attacks", state.name_of(attacker)),
        DecisionKind::AssignCombatDamage { attacker } => format!("how {} divides its combat damage", state.name_of(attacker)),
        DecisionKind::YouMay { def } => format!("an optional effect of {}", state.pool.get(def).name),
        DecisionKind::ChooseMode { spell } => format!("the mode of {}", state.name_of(spell)),
        DecisionKind::ChooseX { spell } => format!("X of {}", state.name_of(spell)),
        DecisionKind::ChooseSacrifice { spell } => format!("what to sacrifice to cast {}", state.name_of(spell)),
        DecisionKind::ChooseDiscardCost { spell } => format!("what to discard to cast {}", state.name_of(spell)),
        _ => String::new(),
    }
}

struct Link {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
}

pub struct Ext {
    command: String,
    game: String,
    /// Questions this game's program has been sent.
    asked: u64,
    link: Option<Link>,
    /// Set once the program failed to start or stopped answering: every
    /// later decision of the game is a fault.
    dead: bool,
    started: bool,
    log_from: usize,
    /// Names of the cards whose text the program has been sent.
    told: BTreeSet<String>,
}

impl Ext {
    /// The game's name to the program is a count of this run's games: it
    /// says nothing about the position, the decks or the seed, and no two
    /// games of a run share it.
    pub fn new(command: &str, _seed: u64) -> Ext {
        let n = GAMES.fetch_add(1, Ordering::Relaxed);
        Ext { command: command.to_string(), game: format!("g{n}"), asked: 0, link: None, dead: false, started: false, log_from: 0, told: BTreeSet::new() }
    }

    fn start(&mut self) {
        self.started = true;
        let spawned = Command::new("sh").arg("-c").arg(&self.command).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).process_group(0).spawn();
        let Ok(mut child) = spawned else {
            eprintln!("hillsim: could not start the external player `{}`", self.command);
            self.dead = true;
            return;
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            self.dead = true;
            return;
        };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        self.link = Some(Link { child, stdin, lines: rx });
    }

    /// The visible cards of the game `viewer` has not been told about yet.
    fn new_cards(&mut self, state: &GameState, d: &Decision) -> Vec<String> {
        let viewer = d.player;
        let mut ids: Vec<ObjId> = state.battlefield.clone();
        ids.extend(state.stack.iter().copied());
        for p in &state.players {
            ids.extend(p.hand.iter().copied());
            ids.extend(p.graveyard.iter().copied());
            ids.extend(p.exile.iter().copied());
        }
        let mut out = Vec::new();
        for id in ids {
            if !state.visible_to(viewer, id) {
                continue;
            }
            let Some(def) = state.def_of(id) else { continue };
            if self.told.insert(def.name.clone()) {
                out.push(card_text(def));
            }
        }
        out
    }

    /// The cards `viewer` owns in this game, by name with counts: its own
    /// list, which a player knows.
    fn own_cards(state: &GameState, d: &Decision) -> Vec<String> {
        let viewer = d.player;
        let me = state.player(viewer);
        let mut counts: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
        let owned = state.battlefield.iter().chain(&state.stack).chain(state.players.iter().flat_map(|p| p.graveyard.iter().chain(&p.exile))).filter(|id| state.objects.get(**id).is_some_and(|o| o.owner == viewer));
        for id in me.library.iter().chain(&me.hand).chain(owned) {
            if let Some(def) = state.def_of(*id) {
                *counts.entry(def.name.clone()).or_insert(0) += 1;
            }
        }
        counts.into_iter().map(|(name, n)| format!("{n} {name}")).collect()
    }

    fn message(&mut self, state: &GameState, d: &Decision) -> Value {
        let viewer = d.player;
        let deck = if self.told.is_empty() { Self::own_cards(state, d) } else { Vec::new() };
        let from = self.log_from.min(state.log.len());
        let log: Vec<String> = state.log[from..].iter().filter_map(|e| antikythera_core::event_text::describe(state, e, viewer)).collect();
        self.log_from = state.log.len();
        json!({
            "type": "decision",
            "protocol": PROTOCOL,
            "game": self.game,
            "n": self.asked,
            "you": format!("P{}", viewer.0 + 1),
            "turn": state.turn_number,
            "step": format!("{:?}", state.step),
            "kind": kind_word(d),
            "about": about(state, d),
            "view": state.describe(viewer),
            "options": d.describe_options(state),
            "log": log,
            "cards": self.new_cards(state, d),
            "deck": deck,
        })
    }

    /// The program's answer, or `None` for a fault.
    fn ask(&mut self, message: &Value, options: usize) -> Option<ChoiceId> {
        let link = self.link.as_mut()?;
        // A line that came before its question answers nothing. Left in
        // place it would be read as this question's answer, and every
        // later answer would be one question late.
        let mut early = false;
        while link.lines.try_recv().is_ok() {
            early = true;
        }
        if early {
            FAULTS.fetch_add(1, Ordering::Relaxed);
        }
        if writeln!(link.stdin, "{message}").and_then(|()| link.stdin.flush()).is_err() {
            self.dead = true;
            return None;
        }
        let Ok(line) = link.lines.recv_timeout(timeout()) else {
            // No answer in time, or the program ended: nothing it says
            // later could be matched to a question.
            self.dead = true;
            return None;
        };
        let v: Value = serde_json::from_str(&line).ok()?;
        // An answer may say which question it is for; one for another
        // question is not used.
        if v.get("n").is_some_and(|n| n.as_u64() != message["n"].as_u64()) {
            return None;
        }
        let i = usize::try_from(v.get("choice")?.as_u64()?).ok()?;
        (i < options).then(|| u32::try_from(i).unwrap_or(0))
    }
}

impl Agent for Ext {
    fn choose(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        if d.options.len() <= 1 {
            return 0;
        }
        if !self.started {
            self.start();
        }
        ASKED.fetch_add(1, Ordering::Relaxed);
        let answer = if self.dead {
            None
        } else {
            self.asked += 1;
            let message = self.message(state, d);
            self.ask(&message, d.options.len())
        };
        answer.unwrap_or_else(|| {
            FAULTS.fetch_add(1, Ordering::Relaxed);
            0
        })
    }
}

impl Drop for Ext {
    fn drop(&mut self) {
        if let Some(mut link) = self.link.take() {
            let _ = writeln!(link.stdin, "{}", json!({"type": "over", "game": self.game}));
            let _ = link.stdin.flush();
            drop(link.stdin);
            // A program that reads to the end of its input ends here; one
            // that doesn't is stopped.
            for _ in 0..20 {
                if matches!(link.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            // The command runs under a shell in a process group of its own:
            // stop the whole group, or the shell's child would live on.
            let _ = Command::new("kill").args(["-9", "--", &format!("-{}", link.child.id())]).stderr(Stdio::null()).status();
            let _ = link.child.kill();
            let _ = link.child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use antikythera_agents::RandomAgent;
    use antikythera_core::decision::StepResult;
    use antikythera_core::engine::{Engine, GameConfig};
    use antikythera_core::ids::PlayerId;
    use std::collections::BTreeSet;
    use std::sync::Arc;

    fn deck(pool: &antikythera_core::card::CardPool, name: &str) -> crate::study::DeckIn {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/decks/meta-2026-12-14").join(format!("{name}.txt"));
        crate::study::load_deck(pool, &path).unwrap()
    }

    /// Whether `text` names the card: the name with no letter on either
    /// side of it.
    fn names(text: &str, card: &str) -> bool {
        text.match_indices(card).any(|(at, _)| {
            let before = text[..at].chars().next_back().is_some_and(char::is_alphanumeric);
            let after = text[at + card.len()..].chars().next().is_some_and(char::is_alphanumeric);
            !before && !after
        })
    }

    /// Over whole games with mulligans, nothing a seat's program is sent
    /// names a card of the other deck that the seat has not been able to
    /// see: not the view, the options, the events or the card texts.
    #[test]
    fn a_seat_is_never_told_a_card_it_has_not_seen() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let decks = [deck(&pool, "mono-green-landfall"), deck(&pool, "izzet-prowess")];
        let mut asked = 0;
        for seed in 1..=12u64 {
            let config = GameConfig { decks: vec![decks[0].main.clone(), decks[1].main.clone()], starting_life: 20, seed, logging: true, ..GameConfig::default() };
            let mut engine = Engine::new(pool.clone(), &config);
            let mut agents = [RandomAgent::new(seed), RandomAgent::new(seed + 100)];
            for a in &mut agents {
                // Mulligans put hidden cards back: the case that leaked.
                a.keep_hands = false;
            }
            let mut seats = [Ext::new("unused", 0), Ext::new("unused", 1)];
            let mut seen: [BTreeSet<String>; 2] = [BTreeSet::new(), BTreeSet::new()];
            for _ in 0..3000 {
                let d = match engine.current() {
                    StepResult::Over(_) => break,
                    StepResult::Decision(d) => d.clone(),
                };
                let me = d.player.index();
                let state = engine.state();
                for id in state.objects.keys() {
                    if state.visible_to(d.player, id) {
                        seen[me].insert(state.name_of(id).to_string());
                    }
                }
                let message = seats[me].message(state, &d);
                asked += 1;
                let text = ["view", "options", "log"].map(|k| message[k].to_string()).join("\n");
                // A card text is that card's, whatever other cards its
                // rules name: go by the name it begins with.
                let told: Vec<&str> = message["cards"].as_array().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
                let theirs = &decks[1 - me];
                for card in theirs.names.iter().filter(|n| !decks[me].names.contains(n)) {
                    let texted = told.iter().any(|t| t.strip_prefix(card.as_str()).is_some_and(|rest| rest.starts_with(' ')));
                    assert!(!(names(&text, card) || texted) || seen[me].contains(card), "seed {seed}: P{} was told of {card} before seeing it:\n{text}", PlayerId(me as u8).0 + 1);
                }
                let c = agents[me].choose(state, &d);
                engine.step(c).unwrap();
            }
        }
        assert!(asked > 500, "{asked}");
    }

    #[test]
    fn the_first_message_of_a_game_lists_the_seats_own_cards() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let decks = [deck(&pool, "mono-green-landfall"), deck(&pool, "izzet-prowess")];
        let config = GameConfig { decks: vec![decks[0].main.clone(), decks[1].main.clone()], starting_life: 20, seed: 3, logging: true, ..GameConfig::default() };
        let engine = Engine::new(pool.clone(), &config);
        let StepResult::Decision(d) = engine.current() else { panic!("no decision") };
        let mut seat = Ext::new("unused", 0);
        let first = seat.message(engine.state(), d);
        let listed: u64 = first["deck"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().split(' ').next().unwrap().parse::<u64>().unwrap()).sum();
        assert_eq!(listed, 60);
        assert_eq!(first["kind"], "Mulligan");
        assert!(seat.message(engine.state(), d)["deck"].as_array().unwrap().is_empty());
    }
}
