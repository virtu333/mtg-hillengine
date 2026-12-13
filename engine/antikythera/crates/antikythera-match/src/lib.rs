//! Matches: best-of-N games between two decks with sideboards (design
//! §9.6, item 1).
//!
//! A match follows the Magic Tournament Rules where they decide a game's
//! setup:
//!
//! - Game 1: a coin flip (from the match seed) picks a player, who chooses
//!   to play or draw (CR 103.1). The caller can instead fix who is on the
//!   play in game 1 (`MatchConfig::game1_on_play`), so a study can balance
//!   play and draw exactly.
//! - Later games: the loser of the previous game chooses. After a drawn
//!   game, the player who chose for that game chooses again (MTR 2.2).
//! - Between games each player may sideboard (MTR 2.4, 3.13). A new
//!   configuration must use exactly the registered 75 and keep the main
//!   deck at its minimum size. The choice of play or draw is made after
//!   sideboarding, as the MTR allows.
//! - The match ends when a player has won a majority of `best_of` games,
//!   or after `max_games` games. A drawn game does not count toward
//!   `best_of`. At the game cap the player with more game wins wins the
//!   match, and equal wins is a drawn match (MTR 2.5 at end of time).
//!
//! In-game decisions, mulligans included, go through
//! `antikythera_agents::seat::Controller`, so any agent is a seat. The
//! match adds two decisions of its own on the [`Pilot`] trait: play or
//! draw, and sideboarding.
//!
//! Every game gets its own seed derived from the match seed, so a match is
//! reproducible from its seed, its decks, and its pilots. Each game's
//! record carries the card-database hash and state-digest checkpoints at
//! the start of each turn and at the end (`GameRecord::verify`).

pub mod ingest;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use antikythera_agents::seat::{self, Controller, End, PlayError, Rules};
use antikythera_agents::{Agent, by_name};
use antikythera_core::card::{CardPool, CardRef};
use antikythera_core::engine::{Engine, GameConfig};
use antikythera_core::ids::PlayerId;
use antikythera_core::record::{Checkpoint, DecisionNote, GameRecord};
use antikythera_core::state::GameResult;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Version of the match record's JSON shape.
pub const MATCH_SCHEMA: u32 = 1;

/// A deck as registered for a match: a name, a main deck, and a sideboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchDeck {
    pub name: String,
    pub main: Vec<CardRef>,
    pub sideboard: Vec<CardRef>,
}

impl MatchDeck {
    /// Parse a deck list in the usual text form and resolve it against
    /// `pool`. Errors name every card the pool lacks.
    pub fn parse(name: &str, text: &str, pool: &CardPool) -> Result<MatchDeck, String> {
        let deck = antikythera_formats::deck::Deck::parse(text).map_err(|e| e.to_string())?;
        let resolved = antikythera_formats::check::resolve(&deck, pool, None).map_err(|ps| {
            ps.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        })?;
        Ok(MatchDeck {
            name: name.to_string(),
            main: resolved.main,
            sideboard: resolved.sideboard,
        })
    }

    /// The 75 as a count per card.
    fn all_cards(&self) -> BTreeMap<u32, usize> {
        let mut m = BTreeMap::new();
        for c in self.main.iter().chain(&self.sideboard) {
            *m.entry(c.0).or_default() += 1;
        }
        m
    }

    /// Card names with counts, sorted by name.
    pub fn counts(cards: &[CardRef], pool: &CardPool) -> Vec<(String, u32)> {
        let mut m: BTreeMap<String, u32> = BTreeMap::new();
        for c in cards {
            *m.entry(pool.get(*c).name.clone()).or_default() += 1;
        }
        m.into_iter().collect()
    }

    /// SHA-256 over the sorted main deck and sideboard by name, in hex.
    /// Two lists with the same cards hash the same whatever their order.
    pub fn hash(&self, pool: &CardPool) -> String {
        let mut h = Sha256::new();
        for (part, cards) in [("main", &self.main), ("side", &self.sideboard)] {
            h.update(part.as_bytes());
            for (name, n) in Self::counts(cards, pool) {
                h.update(format!("\n{n} {name}").as_bytes());
            }
            h.update(b"\n\n");
        }
        hex::encode(h.finalize())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayDraw {
    Play,
    Draw,
}

/// What a pilot sees when it makes a match decision.
#[derive(Clone, Copy, Debug)]
pub struct MatchView<'a> {
    /// This pilot's seat (0 or 1).
    pub seat: usize,
    /// The game about to be played, from 1.
    pub game: u32,
    pub best_of: u32,
    /// Games already played, in order.
    pub games: &'a [GameEntry],
    /// Game wins so far, by seat.
    pub wins: [u32; 2],
    /// The deck names, by seat. The opponent's list is hidden.
    pub decks: [&'a str; 2],
}

/// A player in a match: in-game decisions through a seat controller, and
/// the match's own decisions.
pub trait Pilot {
    /// A label for records, such as "greedy" or "aggro-script-v2".
    fn name(&self) -> String;

    /// Called before each game, with the seed for this pilot in this game.
    /// A pilot with its own randomness should reseed from it, so a match
    /// replays from its seed.
    fn start_game(&mut self, view: &MatchView<'_>, seed: u64) {
        let _ = (view, seed);
    }

    /// The controller for this game's decisions (mulligans included).
    fn seat(&mut self) -> &mut dyn Controller;

    /// Play or draw, when this pilot has the choice.
    fn play_or_draw(&mut self, view: &MatchView<'_>) -> PlayDraw {
        let _ = view;
        PlayDraw::Play
    }

    /// The configuration for the next game. `current` is what this pilot
    /// played last game, and `registered` the deck list for the match.
    /// Default: no change.
    fn sideboard(
        &mut self,
        view: &MatchView<'_>,
        registered: &MatchDeck,
        current: &MatchDeck,
    ) -> MatchDeck {
        let _ = (view, registered);
        current.clone()
    }
}

/// A pilot from one of the baseline agents (`antikythera_agents::by_name`):
/// always plays, never sideboards.
pub struct AgentPilot {
    name: String,
    agent: Box<dyn Agent + Send>,
}

impl AgentPilot {
    /// `None` if the agent name is unknown.
    pub fn new(name: &str) -> Option<AgentPilot> {
        Some(AgentPilot {
            name: name.to_string(),
            agent: by_name(name, 0)?,
        })
    }
}

impl Pilot for AgentPilot {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn start_game(&mut self, _view: &MatchView<'_>, seed: u64) {
        self.agent = by_name(&self.name, seed).expect("name checked in new");
    }

    fn seat(&mut self) -> &mut dyn Controller {
        &mut self.agent
    }
}

#[derive(Clone, Debug)]
pub struct MatchConfig {
    pub seed: u64,
    /// Games to win a majority of: 3 for best-of-three, 1 for a single game.
    pub best_of: u32,
    /// Hard cap on games, drawn games included.
    pub max_games: u32,
    pub starting_life: i32,
    /// Seat on the play in game 1, instead of the coin flip and choice.
    pub game1_on_play: Option<usize>,
    /// Decisions after which a game is stopped and counted as a draw. A
    /// harness limit, not a rule; the end is recorded as `DecisionLimit`.
    pub max_decisions: u32,
    /// Smallest legal main deck (60 constructed, 40 limited).
    pub min_main: usize,
    /// Keep event logs in the engine (slower).
    pub logging: bool,
    /// Take a state-digest checkpoint at the start of each turn, as well
    /// as at the end of the game.
    pub checkpoints: bool,
}

impl Default for MatchConfig {
    fn default() -> Self {
        MatchConfig {
            seed: 1,
            best_of: 3,
            max_games: 5,
            starting_life: 20,
            game1_on_play: None,
            max_decisions: 50_000,
            min_main: 60,
            logging: false,
            checkpoints: true,
        }
    }
}

/// How a game ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GameEnd {
    Win {
        winner: usize,
    },
    Draw,
    /// Stopped at `max_decisions`. Counts as a drawn game.
    DecisionLimit,
    /// The engine panicked. The match stops here.
    Panic {
        message: String,
    },
    /// A seat could not answer or answered illegally. The match stops here.
    SeatError {
        seat: usize,
        message: String,
    },
}

impl GameEnd {
    pub fn winner(&self) -> Option<usize> {
        match self {
            GameEnd::Win { winner } => Some(*winner),
            _ => None,
        }
    }

    /// Whether the match can go on after this game.
    pub fn is_fault(&self) -> bool {
        matches!(self, GameEnd::Panic { .. } | GameEnd::SeatError { .. })
    }
}

/// One game of a match.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameEntry {
    /// From 1.
    pub number: u32,
    pub seed: u64,
    /// Seat on the play.
    pub on_play: usize,
    /// Seat that chose play or draw; `None` when the caller fixed it.
    pub chooser: Option<usize>,
    pub choice: Option<PlayDraw>,
    pub end: GameEnd,
    pub turns: u32,
    pub decisions: u32,
    /// Mulligans taken, by seat.
    pub mulligans: [u8; 2],
    /// Whether each seat played something other than its registered main
    /// deck (sideboarded).
    pub sideboarded: [bool; 2],
    /// The full record: decks as played, actions, checkpoints.
    pub record: GameRecord,
}

/// How a match ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MatchEnd {
    Win {
        winner: usize,
    },
    Draw,
    /// A game ended in a fault (`GameEnd::is_fault`) or a sideboard was
    /// illegal; no result.
    Aborted {
        reason: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeckInfo {
    pub name: String,
    pub hash: String,
    pub main: Vec<(String, u32)>,
    pub sideboard: Vec<(String, u32)>,
}

/// A finished match: everything needed to replay it, and the results.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchRecord {
    pub schema: u32,
    pub engine_version: String,
    pub card_db: String,
    pub seed: u64,
    pub best_of: u32,
    pub max_games: u32,
    pub game1_on_play: Option<usize>,
    pub decks: [DeckInfo; 2],
    pub pilots: [String; 2],
    pub games: Vec<GameEntry>,
    pub wins: [u32; 2],
    pub end: MatchEnd,
}

impl MatchRecord {
    pub fn winner(&self) -> Option<usize> {
        match self.end {
            MatchEnd::Win { winner } => Some(winner),
            _ => None,
        }
    }
}

/// `SplitMix64`: per-game and per-pilot seeds from the match seed.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn derive(seed: u64, a: u64, b: u64) -> u64 {
    mix(mix(seed ^ mix(a)) ^ b)
}

/// Seeds stay below 2^53 so JSON readers that use doubles keep them whole.
const SEED_MASK: u64 = (1 << 53) - 1;

/// The seed of game `number` (from 1) of a match with seed `seed`.
pub fn game_seed(seed: u64, number: u32) -> u64 {
    derive(seed, 1, u64::from(number)) & SEED_MASK
}

fn pilot_seed(seed: u64, number: u32, seat: usize) -> u64 {
    derive(seed, 2 + seat as u64, u64::from(number))
}

/// Whether `current` plays other cards than the registered main deck
/// (order ignored).
fn changed(registered: &MatchDeck, current: &MatchDeck) -> bool {
    let sorted = |v: &[CardRef]| {
        let mut v: Vec<u32> = v.iter().map(|c| c.0).collect();
        v.sort_unstable();
        v
    };
    sorted(&registered.main) != sorted(&current.main)
}

/// Check a sideboard configuration against the registered deck.
pub fn check_sideboard(
    registered: &MatchDeck,
    next: &MatchDeck,
    min_main: usize,
) -> Result<(), String> {
    if next.main.len() < min_main {
        return Err(format!(
            "{}: main deck of {} cards, fewer than {min_main}",
            registered.name,
            next.main.len()
        ));
    }
    if next.all_cards() != registered.all_cards() {
        return Err(format!(
            "{}: sideboarded deck is not the registered 75",
            registered.name
        ));
    }
    Ok(())
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_string()))
        .unwrap_or_else(|| "non-string panic".to_string())
}

/// Play one game with fixed decks and starting player. The two pilots sit
/// in seats 0 and 1.
fn play_game(
    pool: &Arc<CardPool>,
    config: &GameConfig,
    pilots: &mut [&mut dyn Pilot; 2],
    max_decisions: u32,
    checkpoints: bool,
) -> (GameEnd, Engine, Vec<Checkpoint>, Vec<DecisionNote>) {
    let mut engine = Engine::new(pool.clone(), config);
    let marks: RefCell<Vec<Checkpoint>> = RefCell::new(Vec::new());
    let last_turn = std::cell::Cell::new(u32::MAX);
    let stop = |e: &Engine| {
        let turn = e.state().turn_number;
        if turn != last_turn.get() {
            last_turn.set(turn);
            marks.borrow_mut().push(Checkpoint::of(e));
        }
        false
    };
    let rules = Rules {
        max_decisions,
        automatic: None,
        stop: checkpoints.then_some(&stop as &dyn Fn(&Engine) -> bool),
    };
    let mut notes = Vec::new();
    let [a, b] = pilots;
    let played = catch_unwind(AssertUnwindSafe(|| {
        let mut seats: [&mut dyn Controller; 2] = [a.seat(), b.seat()];
        seat::play(&mut engine, &mut seats, &rules, &mut notes)
    }));
    let end = match played {
        Ok(Ok(p)) => match p.end {
            End::Over(GameResult::Win { winner }) => GameEnd::Win {
                winner: winner.index(),
            },
            End::Over(GameResult::Draw) => GameEnd::Draw,
            End::DecisionLimit | End::Stopped => GameEnd::DecisionLimit,
        },
        Ok(Err(PlayError::Seat { player, source })) => GameEnd::SeatError {
            seat: player.index(),
            message: source.to_string(),
        },
        Ok(Err(PlayError::Illegal { player, source })) => GameEnd::SeatError {
            seat: player.index(),
            message: format!("illegal answer: {source}"),
        },
        Err(payload) => GameEnd::Panic {
            message: panic_message(payload.as_ref()),
        },
    };
    let mut marks = marks.into_inner();
    if checkpoints && !matches!(end, GameEnd::Panic { .. }) {
        let last = Checkpoint::of(&engine);
        if marks.last() != Some(&last) {
            marks.push(last);
        }
    }
    (end, engine, marks, notes)
}

/// Play a match between `decks[0]` piloted by `pilots[0]` and `decks[1]`
/// piloted by `pilots[1]`.
///
/// A panic inside a pilot's controller is caught with the engine's and
/// recorded as `GameEnd::Panic` too; the message tells them apart.
///
/// # Panics
/// If `config.best_of` or `config.max_games` is 0.
#[allow(clippy::too_many_lines)] // one pass over the match, in order
pub fn play_match(
    pool: &Arc<CardPool>,
    decks: [&MatchDeck; 2],
    pilots: [&mut dyn Pilot; 2],
    config: &MatchConfig,
) -> MatchRecord {
    assert!(config.best_of > 0, "best_of must be at least 1");
    assert!(config.max_games > 0, "max_games must be at least 1");
    let mut pilots = pilots;
    let need = config.best_of / 2 + 1;
    let card_db = antikythera_dsl::card_db_hash().to_string();
    let mut current: [MatchDeck; 2] = [decks[0].clone(), decks[1].clone()];
    let mut games: Vec<GameEntry> = Vec::new();
    let mut wins = [0u32; 2];
    let mut last_chooser: Option<usize> = None;
    let mut aborted: Option<String> = None;
    let names = [decks[0].name.as_str(), decks[1].name.as_str()];

    for number in 1..=config.max_games {
        if wins.iter().any(|w| *w >= need) {
            break;
        }
        // Sideboarding, before the play/draw choice (MTR 2.2 allows the
        // choice after sideboarding).
        if number > 1 {
            for s in 0..2 {
                let v = MatchView {
                    seat: s,
                    game: number,
                    best_of: config.best_of,
                    games: &games,
                    wins,
                    decks: names,
                };
                let next = pilots[s].sideboard(&v, decks[s], &current[s]);
                if let Err(e) = check_sideboard(decks[s], &next, config.min_main) {
                    aborted = Some(e);
                    break;
                }
                current[s] = next;
            }
            if aborted.is_some() {
                break;
            }
        }
        // Who chooses play or draw.
        let (on_play, chooser, choice) = if number == 1 && config.game1_on_play.is_some() {
            (config.game1_on_play.unwrap_or(0).min(1), None, None)
        } else {
            let chooser = if number == 1 {
                usize::from(mix(config.seed) & 1 == 1)
            } else {
                match games.last().and_then(|g| g.end.winner()) {
                    Some(w) => 1 - w,
                    // MTR 2.2: after a drawn game the same player chooses.
                    None => last_chooser.unwrap_or_else(|| {
                        // Game 1 was fixed by the caller and drawn: its
                        // draw-side player chooses.
                        1 - games.last().map_or(0, |g| g.on_play)
                    }),
                }
            };
            let v = MatchView {
                seat: chooser,
                game: number,
                best_of: config.best_of,
                games: &games,
                wins,
                decks: names,
            };
            let choice = pilots[chooser].play_or_draw(&v);
            let on_play = match choice {
                PlayDraw::Play => chooser,
                PlayDraw::Draw => 1 - chooser,
            };
            (on_play, Some(chooser), Some(choice))
        };
        if chooser.is_some() {
            last_chooser = chooser;
        }
        let seed = game_seed(config.seed, number);
        for (s, pilot) in pilots.iter_mut().enumerate() {
            let v = MatchView {
                seat: s,
                game: number,
                best_of: config.best_of,
                games: &games,
                wins,
                decks: names,
            };
            pilot.start_game(&v, pilot_seed(config.seed, number, s));
        }
        let game_config = GameConfig {
            decks: vec![current[0].main.clone(), current[1].main.clone()],
            starting_life: config.starting_life,
            seed,
            logging: config.logging,
            starting_player: Some(PlayerId(u8::from(on_play == 1))),
            sideboards: vec![current[0].sideboard.clone(), current[1].sideboard.clone()],
        };
        let [p0, p1] = &mut pilots;
        let mut seats: [&mut dyn Pilot; 2] = [&mut **p0, &mut **p1];
        let (end, engine, marks, notes) = play_game(
            pool,
            &game_config,
            &mut seats,
            config.max_decisions,
            config.checkpoints,
        );
        let mut record = GameRecord::from_engine(&engine, pool, &game_config);
        record.card_db = Some(card_db.clone());
        record.checkpoints = marks;
        record.notes = notes;
        record.meta.extend([
            ("match_seed".to_string(), config.seed.to_string()),
            ("game".to_string(), number.to_string()),
            ("deck_a".to_string(), names[0].to_string()),
            ("deck_b".to_string(), names[1].to_string()),
            ("pilot_a".to_string(), pilots[0].name()),
            ("pilot_b".to_string(), pilots[1].name()),
        ]);
        let state = engine.state();
        if let Some(w) = end.winner() {
            wins[w] += 1;
        }
        let fault = end.is_fault();
        games.push(GameEntry {
            number,
            seed,
            on_play,
            chooser,
            choice,
            end,
            turns: state.turn_number,
            decisions: u32::try_from(engine.history().len()).unwrap_or(u32::MAX),
            mulligans: [
                state.players[0].mulligans_taken,
                state.players[1].mulligans_taken,
            ],
            sideboarded: [
                changed(decks[0], &current[0]),
                changed(decks[1], &current[1]),
            ],
            record,
        });
        if fault {
            aborted = Some(format!("game {number} ended in a fault"));
            break;
        }
    }

    let end = if let Some(reason) = aborted {
        MatchEnd::Aborted { reason }
    } else if wins[0] > wins[1] {
        MatchEnd::Win { winner: 0 }
    } else if wins[1] > wins[0] {
        MatchEnd::Win { winner: 1 }
    } else {
        MatchEnd::Draw
    };
    let info = |d: &MatchDeck| DeckInfo {
        name: d.name.clone(),
        hash: d.hash(pool),
        main: MatchDeck::counts(&d.main, pool),
        sideboard: MatchDeck::counts(&d.sideboard, pool),
    };
    MatchRecord {
        schema: MATCH_SCHEMA,
        engine_version: antikythera_core::ENGINE_VERSION.to_string(),
        card_db,
        seed: config.seed,
        best_of: config.best_of,
        max_games: config.max_games,
        game1_on_play: config.game1_on_play,
        decks: [info(decks[0]), info(decks[1])],
        pilots: [pilots[0].name(), pilots[1].name()],
        games,
        wins,
        end,
    }
}

/// Play `matches` matches between two decks with baseline agents, in
/// parallel, match seeds `base_seed..base_seed + matches`. With
/// `alternate`, even-numbered matches put seat 0 on the play in game 1
/// and odd-numbered ones seat 1, so play and draw are balanced exactly.
///
/// # Panics
/// If an agent name is unknown.
pub fn batch(
    pool: &Arc<CardPool>,
    decks: [&MatchDeck; 2],
    agents: [&str; 2],
    matches: usize,
    base: &MatchConfig,
    alternate: bool,
) -> Vec<MatchRecord> {
    use rayon::prelude::*;
    for a in agents {
        assert!(AgentPilot::new(a).is_some(), "unknown agent {a}");
    }
    (0..matches)
        .into_par_iter()
        .map(|i| {
            let mut config = base.clone();
            config.seed = base.seed + i as u64;
            if alternate {
                config.game1_on_play = Some(i % 2);
            }
            let mut a = AgentPilot::new(agents[0]).expect("checked");
            let mut b = AgentPilot::new(agents[1]).expect("checked");
            play_match(pool, decks, [&mut a, &mut b], &config)
        })
        .collect()
}
