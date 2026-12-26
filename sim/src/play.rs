//! `hillsim play`: one seat of a game 1 played by hand, a decision at a
//! time, against a pilot, seeing only what that seat may see.
//!
//! The command keeps no state between calls. The answers so far are in a
//! file; each call replays the game from its seed with those answers and
//! stops at the first decision without one, printing what the seat saw
//! since its last answer, the board as the seat sees it, and the numbered
//! options. The game is the one `trace` plays on the same seed (same deal,
//! same seats, same seed for the opponent's pilot), so a game played by
//! hand can be set beside the pilot's game on the same cards.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use antikythera_agents::Agent;
use antikythera_core::card::CardPool;
use antikythera_core::decision::{Choice, Decision, DecisionKind, StepResult};
use antikythera_core::engine::{Engine, GameConfig};
use antikythera_core::event::Event;
use antikythera_core::event_text;
use antikythera_core::state::Zone;
use antikythera_core::ids::PlayerId;
use antikythera_core::state::GameResult;
use antikythera_core::turn::Step;

use crate::pilot;
use crate::study::{DeckIn, MAX_DECISIONS};

pub struct Options<'a> {
    /// Index (0 or 1) of the deck played by hand, in the order named.
    pub me: usize,
    pub pilots: [&'a str; 2],
    pub seed: u64,
    pub second: bool,
    pub on_play: Option<usize>,
    /// Where each decision the seat's own pilot would have answered
    /// differently is written, one a line.
    pub shadow: Option<&'a Path>,
    /// Print everything the seat has seen, not only what is new.
    pub whole_log: bool,
}

/// One answer: an option's number (from 1), or the pilot's own choice.
enum Answer {
    Option(usize),
    Pilot,
    /// Pass now, and keep passing while the stack is empty until the step
    /// named begins (`None`: until the turn ends).
    PassTo(Option<Step>),
}

/// The answers in `text`: numbers and `p`, separated by white space; a `#`
/// starts a note that runs to the end of the line.
///
/// The first answer of a line was given with its decision in sight; the
/// others were chained sight unseen (the flag).
fn answers(text: &str) -> Result<Vec<(Answer, bool)>, String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        for (i, word) in line.split_whitespace().enumerate() {
            out.push((match word {
                "p" => Answer::Pilot,
                "pt" => Answer::PassTo(None),
                "pc" => Answer::PassTo(Some(Step::BeginningOfCombat)),
                "pa" => Answer::PassTo(Some(Step::DeclareAttackers)),
                "pb" => Answer::PassTo(Some(Step::DeclareBlockers)),
                "pm" => Answer::PassTo(Some(Step::PostcombatMain)),
                "pe" => Answer::PassTo(Some(Step::End)),
                n => Answer::Option(n.parse::<usize>().ok().filter(|n| *n >= 1).ok_or_else(|| format!("answer {word:?}: expected an option's number or p, pt, pc, pa, pb, pm, pe"))?),
            }, i > 0));
        }
    }
    Ok(out)
}

/// A decision the seat is not asked about: one option, the order of its
/// own triggers, or priority with nothing to do but tap for mana.
pub(crate) fn automatic(d: &Decision, engine: &Engine) -> bool {
    if d.options.len() == 1 || matches!(d.kind, DecisionKind::OrderTriggers) {
        return true;
    }
    matches!(d.kind, DecisionKind::PriorityAction)
        && d.options.iter().enumerate().all(|(i, c)| *c == Choice::Pass || d.describe_option(i, engine.state()).contains(": Add "))
}

/// An event as the seat sees it. The engine's text names a card another
/// player moves from hand to library (a mulligan, a card put back), which
/// the seat does not see.
pub(crate) fn seen_as(state: &antikythera_core::state::GameState, e: &Event, seat: PlayerId) -> Option<String> {
    if let Event::ZoneChange { old, new, from: Zone::Hand, to: Zone::Library, .. } = e {
        let owner = state.obj(*new).or_else(|| state.obj(*old)).map(|o| o.owner);
        if owner != Some(seat) {
            return Some("The opponent puts a card from their hand into their library.".to_string());
        }
    }
    event_text::describe(state, e, seat)
}

/// The kind of decision with the cards and objects it names by name.
pub(crate) fn kind_text(d: &Decision, engine: &Engine) -> String {
    let state = engine.state();
    let name = |id: antikythera_core::ids::ObjId| state.name_of_or_lki(id).to_string();
    match d.kind {
        DecisionKind::ChooseTarget { spell, index } => return format!("target {} of {}", index + 1, name(spell)),
        DecisionKind::ChooseMode { spell } => return format!("mode of {}", name(spell)),
        DecisionKind::ChooseX { spell } => return format!("X of {}", name(spell)),
        DecisionKind::Kicker { spell } => return format!("kicker of {}", name(spell)),
        DecisionKind::AssignCombatDamage { attacker } => return format!("combat damage of {}", name(attacker)),
        DecisionKind::ChooseAttackTarget { attacker } => return format!("what {} attacks", name(attacker)),
        _ => {}
    }
    let mut out = String::new();
    let text = format!("{:?}", d.kind);
    let mut rest = text.as_str();
    while let Some(i) = rest.find("CardRef(") {
        let open = i + "CardRef(".len();
        let digits = rest[open..].chars().take_while(char::is_ascii_digit).count();
        out.push_str(&rest[..i]);
        match rest[open..open + digits].parse::<u32>() {
            Ok(n) => out.push_str(&state.pool.get(antikythera_core::card::CardRef(n)).name),
            Err(_) => out.push('?'),
        }
        rest = rest[open + digits..].strip_prefix(')').unwrap_or(&rest[open + digits..]);
    }
    out.push_str(rest);
    if !state.stack.is_empty() && out.contains("ObjId") {
        out.push_str(" (see the stack)");
    }
    out
}

/// Where a call left the game.
#[derive(Debug, PartialEq, Eq)]
pub enum Played {
    /// At a decision of the seat with no answer yet, after this many.
    Asked(usize),
    /// Over: whether the seat won (`None`: a draw or no result).
    Over(Option<bool>),
}

/// Play the game as far as the answers go.
pub fn play(pool: &Arc<CardPool>, decks: [&DeckIn; 2], answers_text: &str, o: &Options) -> Result<Played, String> {
    let given = answers(answers_text)?;
    // Seats and seeds as `diag::trace` has them.
    let mut agent_seeds = [o.seed.wrapping_mul(31).wrapping_add(1), o.seed.wrapping_mul(31).wrapping_add(2)];
    let (decks, pilots, me) = if o.second {
        agent_seeds.swap(0, 1);
        ([decks[1], decks[0]], [o.pilots[1], o.pilots[0]], 1 - o.me)
    } else {
        (decks, o.pilots, o.me)
    };
    let seat = PlayerId(u8::try_from(me).unwrap_or(0));
    let config = GameConfig {
        decks: vec![decks[0].md.main.clone(), decks[1].md.main.clone()],
        starting_life: 20,
        seed: o.seed,
        logging: true,
        starting_player: o.on_play.map(|s| PlayerId(u8::from(s == 1))),
        sideboards: vec![decks[0].md.sideboard.clone(), decks[1].md.sideboard.clone()],
    };
    let mut engine = Engine::new(pool.clone(), &config);
    let mut agents: [Box<dyn Agent>; 2] = [
        pilot::by_name(pilots[0], agent_seeds[0]).ok_or("unknown pilot")?,
        pilot::by_name(pilots[1], agent_seeds[1]).ok_or("unknown pilot")?,
    ];
    // The shadow list asks a pilot of its own, so that asking changes
    // nothing in the game played.
    let mut shadower = pilot::by_name(pilots[me], agent_seeds[me]).ok_or("unknown pilot")?;
    let mut used = 0usize;
    // Where the log stood at the seat's last answered decision.
    let mut seen = 0usize;
    let mut shadow = String::new();
    let mut steps = 0u32;
    // A standing pass: the turn it was given in and the step it ends at.
    // One given before the seat's own main phase also ends there, so a pass
    // in the upkeep can't pass the turn's land and spells away.
    let mut standing: Option<(u32, Option<Step>, bool)> = None;
    // The turn of the seat's last answer, and chained answers dropped.
    let mut answered_in = 0u32;
    let mut dropped = 0usize;
    let result = loop {
        let d = match engine.current() {
            StepResult::Over(r) => break Some(*r),
            StepResult::Decision(d) => d.clone(),
        };
        if steps >= MAX_DECISIONS {
            break None;
        }
        steps += 1;
        if let Some((turn, to, early)) = standing
            && (engine.state().turn_number != turn
                || Some(engine.state().step) == to
                || (early && engine.state().active_player == seat && engine.state().step == Step::PrecombatMain))
        {
            standing = None;
        }
        let pass = d.options.iter().position(|c| *c == Choice::Pass);
        let c = if d.player != seat {
            agents[d.player.index()].choose_in(&engine, &d)
        } else if let (Some(_), Some(pass), DecisionKind::PriorityAction, true) = (standing, pass, d.kind, engine.state().stack.is_empty()) {
            u32::try_from(pass).unwrap_or(0)
        } else if automatic(&d, &engine) {
            if d.options.len() == 1 { 0 } else { agents[me].choose_in(&engine, &d) }
        } else {
            // A chained answer meant for a turn that is over is dropped with
            // the rest of its line: it was written for another decision.
            if let Some((_, true)) = given.get(used)
                && answered_in != engine.state().turn_number
            {
                while let Some((_, true)) = given.get(used) {
                    used += 1;
                    dropped += 1;
                }
            }
            let Some((answer, _)) = given.get(used) else {
                let state = engine.state();
                let from = if o.whole_log { 0 } else { seen };
                println!("You play {} as P{} against {}. Answers so far: {used}.", decks[me].name, me + 1, decks[1 - me].name);
                if dropped > 0 {
                    println!("({dropped} chained answers so far were dropped, not played: the turn they were written for had ended.)");
                }
                println!("\nSince your last answer:");
                for e in &state.log[from..] {
                    if let Some(t) = seen_as(state, e, seat) {
                        println!("  {t}");
                    }
                }
                println!("\n{}", state.describe(seat));
                println!("Decision {} ({}). Options:", used + 1, kind_text(&d, &engine));
                for (i, text) in d.describe_options(state).iter().enumerate() {
                    println!("  {}. {text}", i + 1);
                }
                if let Some(path) = o.shadow {
                    std::fs::write(path, &shadow).map_err(|e| format!("{}: {e}", path.display()))?;
                }
                return Ok(Played::Asked(used));
            };
            used += 1;
            answered_in = engine.state().turn_number;
            let c = match answer {
                Answer::Pilot => agents[me].choose_in(&engine, &d),
                Answer::PassTo(step) => {
                    let (Some(pass), DecisionKind::PriorityAction) = (pass, d.kind) else {
                        return Err(format!("answer {used} is a standing pass, but that decision ({}, turn {}) is not one of priority", kind_text(&d, &engine), engine.state().turn_number));
                    };
                    let early = matches!(engine.state().step, Step::Untap | Step::Upkeep | Step::Draw);
                    standing = Some((engine.state().turn_number, *step, early));
                    u32::try_from(pass).unwrap_or(0)
                }
                Answer::Option(n) => {
                    if *n > d.options.len() {
                        return Err(format!("answer {used} is {n}, but that decision ({:?}, turn {}) has {} options", d.kind, engine.state().turn_number, d.options.len()));
                    }
                    let c = u32::try_from(*n - 1).unwrap_or(0);
                    if o.shadow.is_some() {
                        let theirs = shadower.choose_in(&engine, &d);
                        if theirs != c {
                            let state = engine.state();
                            let _ = writeln!(
                                shadow,
                                "{used}\tturn {}\t{:?}\t{:?}\tmine: {}\tpilot: {}",
                                state.turn_number,
                                state.step,
                                d.kind,
                                d.describe_option(c as usize, state),
                                d.describe_option(theirs as usize, state)
                            );
                        }
                    }
                    c
                }
            };
            seen = engine.state().log.len();
            c
        };
        engine.step(c).map_err(|e| format!("illegal choice: {e}"))?;
    };
    if used < given.len() {
        println!("note: the game ended after {used} answers; {} more were given.", given.len() - used);
    }
    let state = engine.state();
    println!("Since your last answer:");
    for e in &state.log[if o.whole_log { 0 } else { seen }..] {
        if let Some(t) = seen_as(state, e, seat) {
            println!("  {t}");
        }
    }
    println!("\n{}", state.describe(seat));
    match result {
        Some(GameResult::Win { winner }) => println!("GAME OVER: {} on turn {} after {used} answers.", if winner == seat { "you WIN" } else { "you LOSE" }, state.turn_number),
        Some(GameResult::Draw) => println!("GAME OVER: draw."),
        None => println!("GAME OVER: no result (decision cap)."),
    }
    if let Some(path) = o.shadow {
        std::fs::write(path, shadow).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(Played::Over(match result {
        Some(GameResult::Win { winner }) => Some(winner == seat),
        _ => None,
    }))
}

/// Each card of the lists with its cost, types and text, once.
pub fn oracle(pool: &CardPool, decks: &[DeckIn]) {
    for deck in decks {
        println!("== {} ==", deck.name);
        let mut counts: Vec<(String, u32, antikythera_core::card::CardRef)> = Vec::new();
        for r in &deck.md.main {
            let name = pool.get(*r).name.clone();
            match counts.iter_mut().find(|(n, _, _)| *n == name) {
                Some(row) => row.1 += 1,
                None => counts.push((name, 1, *r)),
            }
        }
        for (name, n, r) in counts {
            let def = pool.get(r);
            let mut line = format!("{n} {name}  {}", def.mana_cost);
            if let (Some(p), Some(t)) = (def.power, def.toughness) {
                let _ = write!(line, "  {p}/{t}");
            }
            let legendary = if def.supertypes.contains(antikythera_core::card::Supertype::Legendary) { "Legendary " } else { "" };
            println!("{line}\n    {legendary}{:?} {}\n    {}", def.types, def.subtypes.join(" "), def.oracle_text.replace('\n', "\n    "));
            for face in &def.faces {
                let f = pool.get(*face);
                if f.name != def.name {
                    println!("    // other face: {}  {}\n    {}", f.name, f.mana_cost, f.oracle_text.replace('\n', "\n    "));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decks(pool: &CardPool) -> [DeckIn; 2] {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/decks/meta-2026-12-14");
        ["izzet-prowess.txt", "mono-green-landfall.txt"].map(|name| crate::study::load_deck(pool, &dir.join(name)).expect("deck loads"))
    }

    fn options(seed: u64) -> Options<'static> {
        Options { me: 0, pilots: ["skilled-fast", "skilled-fast"], seed, second: false, on_play: None, shadow: None, whole_log: false }
    }

    #[test]
    fn answers_are_numbers_passes_and_notes() {
        let got = answers("1 pt # keep, then pass the turn\n\n3\np 2").expect("reads");
        let chained: Vec<bool> = got.iter().map(|(_, c)| *c).collect();
        assert_eq!(chained, [false, true, false, false, true]);
        assert!(matches!(got[0].0, Answer::Option(1)));
        assert!(matches!(got[1].0, Answer::PassTo(None)));
        assert!(matches!(got[3].0, Answer::Pilot));
        assert!(answers("0").is_err() && answers("x").is_err());
    }

    /// With no answers the game stops at the seat's first decision, and an
    /// answer moves it on by one. The seat that answers `p` everywhere is
    /// the pilot, so the game ends as the pilots' own game on that seed.
    #[test]
    fn a_game_stops_for_the_seat_and_the_pilots_answers_play_the_pilots_game() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let d = decks(&pool);
        let decks = [&d[0], &d[1]];
        assert_eq!(play(&pool, decks, "", &options(3)).expect("plays"), Played::Asked(0));
        assert_eq!(play(&pool, decks, "1", &options(3)).expect("plays"), Played::Asked(1));
        assert!(play(&pool, decks, "9", &options(3)).is_err());
        for seed in [3, 4] {
            let all = "p\n".repeat(3000);
            let Played::Over(won) = play(&pool, decks, &all, &options(seed)).expect("plays") else { panic!("the game did not end") };
            // The same game through the engine, both seats by the pilot.
            let config = GameConfig { decks: vec![d[0].md.main.clone(), d[1].md.main.clone()], starting_life: 20, seed, logging: false, starting_player: None, sideboards: vec![d[0].md.sideboard.clone(), d[1].md.sideboard.clone()] };
            let mut engine = Engine::new(pool.clone(), &config);
            let mut agents = [pilot::by_name("skilled-fast", seed.wrapping_mul(31).wrapping_add(1)).unwrap(), pilot::by_name("skilled-fast", seed.wrapping_mul(31).wrapping_add(2)).unwrap()];
            let result = loop {
                let dec = match engine.current() {
                    StepResult::Over(r) => break *r,
                    StepResult::Decision(dec) => dec.clone(),
                };
                let c = agents[dec.player.index()].choose_in(&engine, &dec);
                engine.step(c).expect("legal");
            };
            assert_eq!(won, match result { GameResult::Win { winner } => Some(winner == PlayerId(0)), GameResult::Draw => None }, "seed {seed}");
        }
    }

    /// A chained answer written for a turn that has ended is dropped with
    /// the rest of its call, and a standing pass given in the upkeep stops
    /// at the seat's own main phase.
    #[test]
    fn a_chained_answer_does_not_cross_into_the_next_turn() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let d = decks(&pool);
        let decks = [&d[0], &d[1]];
        // Keep; then a line whose first answer passes the turn and whose
        // chained ones would land on a later turn's decisions.
        let Played::Asked(used) = play(&pool, decks, "1\npt 1 1 1 1", &options(3)).expect("plays") else { panic!("over") };
        assert_eq!(used, 6, "the chained answers count as used, not as played");
        let Played::Asked(alone) = play(&pool, decks, "1\npt", &options(3)).expect("plays") else { panic!("over") };
        assert_eq!(alone, 2);
    }
}
