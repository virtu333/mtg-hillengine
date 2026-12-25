//! Pilots: who makes the in-game decisions.
//!
//! `skilled` is the default: a rule policy that answers every decision
//! (`policy`), with a one-step lookahead on top of it (`search`).
//!
//! `pilot` is the first pilot, level 1 of the spec's ladder: Antikythera's
//! one-ply greedy agent with two things it lacks, a mulligan rule and a
//! choice of what to put on the bottom after a London mulligan.
//! `pilot-aggro` also races: it attacks with everything when its clock
//! beats the opponent's. The stock agents (`greedy`, `random`, `mcts:N`)
//! stay available so a finding can be checked across pilots.
//!
//! Match decisions (best of three): the loser of a game chooses to play.
//! Sideboarding is in `board` and `matches`.

use antikythera_agents::{Agent, GreedyAgent};
use antikythera_core::card::CardPool;
use antikythera_core::decision::{Choice, ChoiceId, Decision, DecisionKind};
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::GameState;

use crate::search::{Cards, Config, Scoring, Skilled};

/// The pilot names a study accepts.
pub const NAMES: &str = "skilled, skilled-deep, skilled-hand, skilled-fast, skilled:N, skilled+WEIGHTS, skilled@WEIGHTS, pilot, pilot-aggro, greedy, random, mcts:N, net:WEIGHTS, net-look:WEIGHTS, net-look@deals=N,turns=N,options=N:WEIGHTS, timed:PILOT (checks: skilled-noABPLITCORWSVMK, skilled-turnsN, skilled-far, skilled-nest, skilled-nestall, skilled-nestboth)";

/// The skilled pilot's settings from its name: `skilled`, then any of
/// `-hand`, `-fast`, `-deep`, `-nest`, `-nestall`, `-nestboth`, `-no` with
/// letters, then `:N`, then `+FILE`, then `@FILE`.
fn skilled(name: &str) -> Option<Config> {
    let mut rest = name.strip_prefix("skilled")?;
    let mut cfg = Config::default();
    loop {
        if let Some(r) = rest.strip_prefix("-hand") {
            cfg.scoring = Scoring::Hand;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("-fast") {
            cfg.search = false;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("-far") {
            // To the end of the game: a lookahead is scored by who won it,
            // and only one that runs out of decisions by the evaluation.
            cfg.turns = 500;
            cfg.cap = 6000;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("-turns") {
            let digits = r.chars().take_while(char::is_ascii_digit).count();
            cfg.turns = r[..digits].parse().ok().filter(|k| (1..=50).contains(k))?;
            cfg.cap = cfg.turns * Config::default().cap;
            rest = &r[digits..];
        } else if let Some(r) = rest.strip_prefix("-deep") {
            cfg.turns = 2;
            cfg.cap = 2 * Config::default().cap;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("-nestboth") {
            cfg.nest = 2;
            cfg.nest_all = true;
            cfg.nest_me = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("-nestall") {
            cfg.nest = 2;
            cfg.nest_all = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("-nest") {
            cfg.nest = 2;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("-no") {
            // No lookahead at the kinds named by letters: Attacks, Blocks,
            // Priority (what to cast), Lands, Inner choices (targets, modes).
            // Not kinds: Then (a play, then the mana kept open), Cards (by
            // the rules), Order (a play weighed before the land), Role
            // (what a control deck's rules add), W (attackers sent together
            // at a planeswalker), S (a spell weighed with other targets
            // than the policy's).
            let letters = r.chars().take_while(|c| "ABPLITCORWSVMK".contains(*c)).count();
            if letters == 0 {
                return None;
            }
            for c in r[..letters].chars() {
                if c == 'C' {
                    cfg.cards = Cards::Rules;
                    continue;
                }
                if c == 'W' {
                    cfg.lone_attackers = true;
                    continue;
                }
                cfg.skip |= match c {
                    'A' => crate::search::SKIP_ATTACKS,
                    'B' => crate::search::SKIP_BLOCKS,
                    'P' => crate::search::SKIP_PRIORITY,
                    'L' => crate::search::SKIP_LANDS,
                    'T' => crate::search::SKIP_THEN,
                    'O' => crate::search::SKIP_ORDER,
                    'R' => crate::search::SKIP_ROLE,
                    'S' => crate::search::SKIP_AIMS,
                    'V' => crate::search::SKIP_VETO,
                    'M' => crate::search::SKIP_HANDS,
                    'K' => crate::search::SKIP_KILL,
                    _ => crate::search::SKIP_INNER,
                };
            }
            rest = &r[letters..];
        } else {
            break;
        }
    }
    if let Some(r) = rest.strip_prefix(':') {
        let digits = r.chars().take_while(char::is_ascii_digit).count();
        cfg.samples = r[..digits].parse().ok().filter(|k| *k >= 1)?;
        rest = &r[digits..];
    }
    if let Some(r) = rest.strip_prefix('+') {
        // The file's name runs to the first `@`, so it can't hold one.
        // With `-noC` the name asks for two things at once.
        let end = r.find('@').unwrap_or(r.len());
        if end == 0 || cfg.cards == Cards::Rules {
            return None;
        }
        cfg.cards = Cards::File(crate::value::intern(&r[..end]));
        rest = &r[end..];
    }
    if let Some(path) = rest.strip_prefix('@') {
        cfg.scoring = Scoring::File(crate::value::intern(path));
        rest = "";
    }
    rest.is_empty().then_some(cfg)
}

/// A fresh pilot for one game. `None` for an unknown name.
///
/// `skilled` looks ahead to its own next turn and scores what it finds
/// with the fitted model shipped with hillsim (the hand-set evaluation
/// when none is shipped). `skilled-hand` always scores with the hand-set
/// evaluation; `skilled-deep` looks a turn further; `skilled-fast` is the
/// rule policy alone, with no lookahead. `:N` tries N deals of the hidden
/// cards per option instead of 4, and `@FILE` scores with fitted weights
/// read from FILE: `skilled-deep:6@weights.tsv`.
///
/// Two families of names are for checks of what the lookahead is worth,
/// not for studies. `skilled-no` with letters leaves kinds of decision to
/// the policy alone: `A` attacks, `B` blocks, `P` what to cast or
/// activate, `L` which land, `I` targets and modes (`skilled-noAB`).
/// `T` is not a kind of decision: it takes away the "this play, then
/// keep the mana open" options, so holding is all or nothing again.
/// `C` has the rules choose cards (Stock Up, Duress, scry, discards) and
/// not the shipped strategic model; `+FILE` has the strategic model in
/// FILE choose them (`skilled+cards.tsv@score.tsv`). `O` plays the land
/// before anything else, as the policy has it, and `R` leaves out what a
/// deck's role adds to the policy (`skilled-fast-noR` for the policy
/// alone). `W` sends an attacker at a planeswalker only where its own
/// power removes it, as before 2026-12-18. `S` weighs a spell only with
/// the target or mode the policy would give it, as before 2026-12-22.
/// `skilled-turnsN` looks N of its own turns ahead and `skilled-far` to
/// the end of the game (about 15 times the cost). Neither played recorded
/// turns more like the player did (`results/2026-12-18-real-positions.md`).
/// `skilled-nest` has the imagined opponent look ahead too on its own
/// turn (two deals), `skilled-nestall` also at its responses on the
/// pilot's turn, and `skilled-nestboth` has the pilot's own later
/// decisions in a lookahead looked ahead at as well. The nested ones cost
/// 10 to 60 times as much a game.
pub fn by_name(name: &str, seed: u64) -> Option<Box<dyn Agent>> {
    // Any pilot with a clock on it (`timed:`).
    if let Some(inner) = name.strip_prefix("timed:") {
        return by_name(inner, seed).map(|agent| Box::new(Timed { name: inner.to_string(), agent }) as Box<dyn Agent>);
    }
    // The learned player (`net`).
    if crate::net::parse(name).is_some() {
        return crate::net::NetAgent::by_name(name, seed).map(|a| Box::new(a) as Box<dyn Agent>);
    }
    // Another program in the seat (`ext`).
    if let Some(command) = name.strip_prefix("ext:") {
        return (!command.trim().is_empty()).then(|| Box::new(crate::ext::Ext::new(command, seed)) as Box<dyn Agent>);
    }
    if name.starts_with("skilled") {
        return skilled(name).map(|cfg| Box::new(Skilled::new(seed, cfg)) as Box<dyn Agent>);
    }
    match name {
        "pilot" => Some(Box::new(Pilot::new(Style::Midrange))),
        "pilot-aggro" => Some(Box::new(Pilot::new(Style::Aggro))),
        other => antikythera_agents::by_name(other, seed).map(|a| a as Box<dyn Agent>),
    }
}

/// Whether `name` is a pilot that can play: a known name, and for
/// `@FILE` a file of weights that reads. Checked before any game, because a
/// pilot that fell back to the hand-set evaluation would still be reported
/// under the file's name.
pub fn check(name: &str, pool: &CardPool) -> Result<(), String> {
    if let Some(inner) = name.strip_prefix("timed:") {
        return check(inner, pool);
    }
    if crate::net::parse(name).is_some() {
        return crate::net::check(name, pool).map_err(|e| format!("pilot {name}: {e}"));
    }
    if by_name(name, 0).is_none() {
        return Err(format!("unknown pilot {name}; use one of {NAMES}"));
    }
    if name.starts_with("skilled")
        && let Some(cfg) = skilled(name)
    {
        if let Scoring::File(path) = cfg.scoring {
            crate::value::check_file(path, pool).map_err(|e| format!("pilot {name}: {e}"))?;
        }
        if let Cards::File(path) = cfg.cards {
            crate::value::check_file(path, pool).map_err(|e| format!("pilot {name}: {e}"))?;
            if crate::value::from_file(path, pool).and_then(crate::value::Model::strat).is_none() {
                return Err(format!("pilot {name}: {path} is not a strategic model (first line \"{}\")", crate::strat::HEADER));
            }
        }
    }
    Ok(())
}

/// What tells one pilot from another, in a study's id and as the pilot
/// a report names: its name, and for each file of weights in the name
/// (`+FILE`, `@FILE`) the hash of the text that was read. A name alone
/// would give a refit written to the same file the id of the study played
/// with the old weights, and a reader of reports (the workspace groups
/// studies by the pilots a report names) would take the new results for
/// an update of the old. A name without a file is its own identity.
pub fn identity(name: &str, pool: &CardPool) -> String {
    if let Some(inner) = name.strip_prefix("timed:") {
        return identity(inner, pool);
    }
    let mut key = name.to_string();
    if crate::net::parse(name).is_some() {
        key.push_str(" weights ");
        key.push_str(crate::net::file_hash(name, pool).as_deref().unwrap_or("unread"));
    }
    if name.starts_with("skilled")
        && let Some(cfg) = skilled(name)
    {
        let files = [if let Cards::File(path) = cfg.cards { Some(path) } else { None }, if let Scoring::File(path) = cfg.scoring { Some(path) } else { None }];
        for path in files.into_iter().flatten() {
            key.push_str(" weights ");
            key.push_str(crate::value::file_hash(path, pool).as_deref().unwrap_or("unread"));
        }
    }
    key
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Greedy's attacks: only creatures no blocker eats for free.
    Midrange,
    /// Also attacks with everything when the race favours it.
    Aggro,
}

pub struct Pilot {
    inner: GreedyAgent,
    style: Style,
    /// Mulligans taken this game.
    mulligans: u32,
}

impl Pilot {
    pub fn new(style: Style) -> Self {
        Pilot {
            inner: GreedyAgent::default(),
            style,
            mulligans: 0,
        }
    }

    fn lands_in_hand(state: &GameState, me: PlayerId) -> (usize, usize) {
        let hand = &state.player(me).hand;
        let lands = hand
            .iter()
            .filter(|id| state.def_of(**id).is_some_and(|d| d.is_land()))
            .count();
        (lands, hand.len())
    }

    /// Keep seven with two to five lands, six likewise, anything at five.
    fn mulligan(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        let (lands, _) = Self::lands_in_hand(state, d.player);
        let keep = self.mulligans >= 2 || (2..=5).contains(&lands);
        let want = if keep { Choice::Keep } else { Choice::Mulligan };
        match d.options.iter().position(|c| *c == want) {
            Some(i) => {
                if want == Choice::Mulligan {
                    self.mulligans += 1;
                }
                u32::try_from(i).unwrap_or(0)
            }
            None => 0,
        }
    }

    /// Bottom a land when more than half the hand is land, otherwise the
    /// most expensive spell.
    fn bottom(state: &GameState, d: &Decision) -> ChoiceId {
        let (lands, size) = Self::lands_in_hand(state, d.player);
        let too_many_lands = lands * 2 > size;
        let mut best = (0usize, i64::MIN);
        for (i, c) in d.options.iter().enumerate() {
            let Choice::Bottom(id) = c else { continue };
            let Some(def) = state.def_of(*id) else { continue };
            let score = if def.is_land() {
                if too_many_lands { 1_000 } else { -1_000 }
            } else {
                i64::from(def.mana_cost.mana_value())
            };
            if score > best.1 {
                best = (i, score);
            }
        }
        u32::try_from(best.0).unwrap_or(0)
    }

    /// Racing: if our creatures kill in two swings and theirs can't kill us
    /// first, attack with everything. `None` leaves the choice to greedy.
    fn race(state: &GameState, d: &Decision) -> Option<ChoiceId> {
        let me = d.player;
        let opp = state.opponent(me);
        // Options can be every legal subset of attackers: take each
        // creature once.
        let eligible: Vec<ObjId> = d
            .options
            .iter()
            .flat_map(|c| match c {
                Choice::Attackers(set) => set.clone(),
                Choice::AddAttacker(id) => vec![*id],
                _ => Vec::new(),
            })
            .collect::<std::collections::BTreeSet<ObjId>>()
            .into_iter()
            .collect();
        if eligible.is_empty() {
            return None;
        }
        let power = |id: &ObjId| state.characteristics(*id).map_or(0, |c| c.power().max(0));
        let ours: i32 = eligible.iter().map(power).sum();
        let theirs: i32 = state.creatures_of(opp).map(|id| power(&id)).sum();
        let their_blockers = state
            .creatures_of(opp)
            .filter(|id| !state.objects[*id].tapped)
            .count();
        let opp_life = state.player(opp).life;
        let my_life = state.player(me).life;
        // Blocked attackers deal nothing: discount the strongest ones.
        let mut powers: Vec<i32> = eligible.iter().map(power).collect();
        powers.sort_unstable();
        let unblocked: i32 = powers.iter().rev().skip(their_blockers).sum();
        let my_clock = if unblocked <= 0 { u32::MAX } else { (opp_life.max(1) + unblocked - 1) as u32 / unblocked as u32 };
        let their_clock = if theirs <= 0 { u32::MAX } else { (my_life.max(1) + theirs - 1) as u32 / theirs as u32 };
        if ours <= 0 || my_clock > 2 || my_clock > their_clock {
            return None;
        }
        let all: std::collections::HashSet<ObjId> = eligible.iter().copied().collect();
        let mut best = (None, i64::MIN);
        for (i, c) in d.options.iter().enumerate() {
            let s = match c {
                Choice::Attackers(set) => i64::try_from(set.iter().filter(|x| all.contains(x)).count()).unwrap_or(0),
                Choice::AddAttacker(_) => 1,
                Choice::Done => 0,
                _ => i64::MIN,
            };
            if s > best.1 {
                best = (Some(u32::try_from(i).unwrap_or(0)), s);
            }
        }
        best.0
    }
}

impl Agent for Pilot {
    fn choose(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        match d.kind {
            DecisionKind::Mulligan => self.mulligan(state, d),
            DecisionKind::Bottom => Self::bottom(state, d),
            DecisionKind::DeclareAttackers if self.style == Style::Aggro => {
                Self::race(state, d).unwrap_or_else(|| self.inner.choose(state, d))
            }
            _ => self.inner.choose(state, d),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{SKIP_ATTACKS, SKIP_BLOCKS, SKIP_INNER, SKIP_LANDS, SKIP_PRIORITY};

    /// A pilot is refused before any game when its name is unknown or its
    /// weights don't read: it would play by the hand-set evaluation under
    /// the file's name.
    #[test]
    fn a_pilot_that_cannot_play_as_named_is_refused() {
        let pool = crate::testing::pool();
        for ok in ["skilled", "skilled-fast", "pilot", "greedy"] {
            assert_eq!(check(ok, &pool), Ok(()), "{ok}");
        }
        assert!(check("skilful", &pool).unwrap_err().contains("unknown pilot"));
        let missing = check("skilled@/no/such/weights.txt", &pool).unwrap_err();
        assert!(missing.contains("/no/such/weights.txt"), "{missing}");
        let path = std::env::temp_dir().join(format!("hillsim-bad-weights-{}.txt", std::process::id()));
        std::fs::write(&path, "these are not weights\n").unwrap();
        let bad = check(&format!("skilled@{}", path.display()), &pool);
        std::fs::remove_file(&path).unwrap();
        assert!(bad.is_err(), "{bad:?}");
    }

    /// Weights refitted under the same file name play other games, so a
    /// study's id has to tell them apart: the id reads what the file
    /// held, not only what it is called.
    #[test]
    fn the_content_of_a_weights_file_is_in_a_study_id() {
        use crate::study::{Side, deck_from_text, sha_hex, study_id};
        let pool = crate::testing::pool();
        // A name without a file is its own identity.
        for name in ["skilled", "skilled-noC", "skilled-deep:6", "pilot", "greedy"] {
            assert_eq!(identity(name, &pool), name);
        }
        // Two files of the shipped weights, one with a line of comment more:
        // the same model, another text.
        let dir = std::env::temp_dir();
        let file = |tag: &str, text: &str| {
            let path = dir.join(format!("hillsim-identity-{}-{tag}.tsv", std::process::id()));
            std::fs::write(&path, text).unwrap();
            path.display().to_string()
        };
        let shipped = crate::strat::SHIPPED;
        let refit = format!("{shipped}# fitted again\n");
        let (one, two, twin) = (file("one", shipped), file("two", &refit), file("twin", shipped));
        let hash = |text: &str| sha_hex(text)[..12].to_string();
        assert_eq!(identity(&format!("skilled+{one}"), &pool), format!("skilled+{one} weights {}", hash(shipped)));
        assert_eq!(identity(&format!("skilled@{two}"), &pool), format!("skilled@{two} weights {}", hash(&refit)));
        // Both files of a name, cards first.
        assert_eq!(identity(&format!("skilled+{one}@{two}"), &pool), format!("skilled+{one}@{two} weights {} weights {}", hash(shipped), hash(&refit)));
        // The same text under another name hashes the same: the hash is of
        // the content alone.
        assert!(identity(&format!("skilled@{twin}"), &pool).ends_with(&format!(" weights {}", hash(shipped))));
        assert_ne!(hash(shipped), hash(&refit));
        // A file is read once: written over after that, it still counts
        // as what the games of this process are played with.
        std::fs::write(&one, &refit).unwrap();
        assert_eq!(identity(&format!("skilled+{one}"), &pool), format!("skilled+{one} weights {}", hash(shipped)));
        // A file that is not there has no content to name.
        assert_eq!(identity("skilled@/no/such/weights.tsv", &pool), "skilled@/no/such/weights.tsv weights unread");
        for path in [&one, &two, &twin] {
            std::fs::remove_file(path).unwrap();
        }
        // The id of a study follows the identity of either pilot.
        let list = "60 Forest\n";
        let deck = deck_from_text(&pool, "forests", list).unwrap();
        let id = |a: &str, b: &str| study_id(&pool, &Side { deck: &deck, pilot: a }, &Side { deck: &deck, pilot: b }, 1, 10, "game1", "");
        let (with_one, with_two) = (format!("skilled@{one}"), format!("skilled@{two}"));
        assert_eq!(id("skilled", "skilled"), id("skilled", "skilled"));
        assert_ne!(id(&with_one, "skilled"), id("skilled", "skilled"));
        assert_ne!(id(&with_one, "skilled"), id(&with_two, "skilled"));
        assert_ne!(id("skilled", &with_one), id("skilled", &with_two));
    }

    #[test]
    fn skilled_names() {
        let plain = skilled("skilled").expect("the default");
        assert!(plain.search && plain.skip == 0 && plain.nest == 0 && plain.samples == 4);
        assert!(!skilled("skilled-fast").expect("policy alone").search);
        assert_eq!(skilled("skilled:16").expect("deals").samples, 16);
        assert_eq!(skilled("skilled-deep").expect("deep").turns, 2);
        // Checks: kinds of decision left to the policy.
        assert_eq!(skilled("skilled-noAB").expect("skips").skip, SKIP_ATTACKS | SKIP_BLOCKS);
        assert_eq!(skilled("skilled-noPLI").expect("skips").skip, SKIP_PRIORITY | SKIP_LANDS | SKIP_INNER);
        assert_eq!(skilled("skilled-noO").expect("skips").skip, crate::search::SKIP_ORDER);
        assert_eq!(skilled("skilled-noCO").expect("skips").skip, crate::search::SKIP_ORDER);
        // The rule policy alone, without what a deck's role adds.
        let plain_rules = skilled("skilled-fast-noR").expect("skips");
        assert!(!plain_rules.search && plain_rules.skip == crate::search::SKIP_ROLE);
        assert!(skilled("skilled-no").is_none() && skilled("skilled-noX").is_none());
        // Checks: lookaheads inside the lookahead.
        let nest = skilled("skilled-nest").expect("nest");
        assert!(nest.nest == 2 && !nest.nest_all && !nest.nest_me);
        let all = skilled("skilled-nestall").expect("nestall");
        assert!(all.nest == 2 && all.nest_all && !all.nest_me);
        let both = skilled("skilled-deep-nestboth:8").expect("nestboth");
        assert!(both.nest == 2 && both.nest_all && both.nest_me && both.turns == 2 && both.samples == 8);
        assert!(skilled("skilled-nested").is_none() && skilled("skilful").is_none() && skilled("skilled:0").is_none());
        assert!(by_name("skilled-noA", 1).is_some() && by_name("pilot", 1).is_some() && by_name("nobody", 1).is_none());
    }
}

/// Time spent choosing, by pilot name: seconds, decisions with a choice,
/// and games. `timed:PILOT` plays as PILOT and adds to this.
fn clock() -> &'static std::sync::Mutex<std::collections::BTreeMap<String, (f64, u64, u64)>> {
    static CLOCK: std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeMap<String, (f64, u64, u64)>>> = std::sync::OnceLock::new();
    CLOCK.get_or_init(Default::default)
}

/// `timed:PILOT`: PILOT, with the time of each of its decisions kept.
/// The time is this thread's wall clock, so it is a core's time as long as
/// the games have a core each.
struct Timed {
    name: String,
    agent: Box<dyn Agent>,
}

impl Timed {
    fn add(&self, seconds: f64, decisions: u64, games: u64) {
        let mut clock = clock().lock().expect("clock");
        let row = clock.entry(self.name.clone()).or_default();
        row.0 += seconds;
        row.1 += decisions;
        row.2 += games;
    }
}

impl Agent for Timed {
    fn choose(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        let start = std::time::Instant::now();
        let choice = self.agent.choose(state, d);
        self.add(start.elapsed().as_secs_f64(), u64::from(d.options.len() > 1), 0);
        choice
    }

    fn choose_in(&mut self, engine: &antikythera_core::engine::Engine, d: &Decision) -> ChoiceId {
        let start = std::time::Instant::now();
        let choice = self.agent.choose_in(engine, d);
        self.add(start.elapsed().as_secs_f64(), u64::from(d.options.len() > 1), 0);
        choice
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        self.add(0.0, 0, 1);
    }
}

/// One line for each timed pilot, or nothing.
pub fn timings() -> String {
    let clock = clock().lock().expect("clock");
    clock.iter().map(|(name, (seconds, decisions, games))| format!("time {name}: {:.2} ms a decision with a choice, {:.3} core-s a game ({seconds:.3} s, {decisions} decisions, {games} games)\n", 1000.0 * seconds / (*decisions).max(1) as f64, seconds / (*games).max(1) as f64)).collect()
}
