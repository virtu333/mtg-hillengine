//! The skilled pilot: the fast policy, checked by looking ahead.
//!
//! At a decision that matters (what to cast, what to aim at, whether to
//! attack or block, whether to answer the opponent's spell) the pilot
//! tries each sensible option in a copy of the game, lets the fast policy
//! play both seats until its own next turn begins, and scores where that
//! leaves it (`eval`). It does this a few times per option, each time
//! with the cards it can't see (the opponent's hand, both libraries)
//! dealt afresh from what could be there, and takes the option with the
//! best average. Every option meets the same deals, so the comparison is
//! between the options and not between lucky and unlucky draws.
//!
//! "Keep the mana open" is an option like any other in a main phase: the
//! copy passes without casting anything at sorcery speed, and the policy
//! then answers the opponent's turn with the instants in hand. That is
//! how the pilot comes to hold up a counterspell instead of tapping out.
//!
//! The pilot never sees hidden cards: every copy is determinized first
//! (`Engine::determinize`). A decision met in the middle of an event (a
//! "you may" as a land enters, a card to pick while a spell resolves) is
//! one the engine can't determinize, so the pilot doesn't look ahead
//! there and the policy answers alone. That is about one decision in ten
//! of those it would otherwise look ahead at.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use antikythera_agents::Agent;
use antikythera_core::card::{AbilityDef, Keyword};
use antikythera_core::decision::{Choice, ChoiceId, Decision, DecisionKind, StepResult};
use antikythera_core::engine::Engine;
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::{GameResult, GameState, Target, Zone};

use crate::eval;
use crate::policy::{Policy, Timing, timing};
use crate::profile as pf;
use crate::value::{self, Model};

#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Lookahead on; off leaves the fast policy alone.
    pub search: bool,
    /// Deals of the hidden cards tried per option.
    pub samples: u32,
    /// Options tried at a priority decision, beyond passing.
    pub max_options: usize,
    /// Decisions a lookahead may take before it is scored where it stands.
    pub cap: u32,
    /// Decisions per game the pilot looks ahead at. Past that it plays the
    /// fast policy alone, so a game that goes on for thousands of decisions
    /// (a loop, a board of forty tokens) still ends in reasonable time.
    pub budget: u32,
    /// How the end of a lookahead is scored.
    pub scoring: Scoring,
    pub cards: Cards,
    /// How far a lookahead plays: to the start of the pilot's own next
    /// turn (1), or of the one after (2).
    pub turns: u32,
    /// Kinds of decision left to the policy alone, for checks of what the
    /// lookahead is worth where (`SKIP_*`).
    pub skip: u8,
    /// In a lookahead, the opponent's own turn is played by a pilot that
    /// looks ahead too (with this many deals), not by the policy alone.
    /// 0 is off.
    pub nest: u32,
    /// With `nest`: the imagined opponent looks ahead at its responses on
    /// the pilot's turn as well.
    pub nest_all: bool,
    /// With `nest`: the pilot's own later decisions in a lookahead are
    /// played by a pilot that looks ahead too.
    pub nest_me: bool,
}

pub const SKIP_ATTACKS: u8 = 1;
pub const SKIP_BLOCKS: u8 = 2;
pub const SKIP_PRIORITY: u8 = 4;
pub const SKIP_LANDS: u8 = 8;
pub const SKIP_INNER: u8 = 16;
/// Not a kind of decision: without the "this play, then keep the mana
/// open" options at a priority decision (holding is all or nothing).
pub const SKIP_THEN: u8 = 32;

/// What reads the position a lookahead ends in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scoring {
    /// The fitted model shipped with hillsim (`value`), or the hand-set
    /// evaluation when none is shipped.
    Fitted,
    /// The hand-set evaluation (`eval`).
    Hand,
    /// A fitted model read from this file.
    File(&'static str),
}

/// What chooses a card where an effect offers some (Stock Up, Duress,
/// scry, a discard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cards {
    /// The strategic model shipped with hillsim (`strat::shipped`), or
    /// the rules when none is shipped.
    Shipped,
    /// The policy's rules: a card's cost against the lands in play.
    Rules,
    /// The strategic model read from this file.
    File(&'static str),
}

impl Default for Config {
    fn default() -> Self {
        Config { search: true, samples: 4, max_options: 5, cap: 220, budget: 1500, scoring: Scoring::Fitted, cards: Cards::Shipped, turns: 1, skip: 0, nest: 0, nest_all: false, nest_me: false }
    }
}

/// Lookahead use over the process, for the run summary: pilots finished,
/// decisions looked ahead at, the most by one pilot in one game, and
/// pilots that ran out of budget.
static PILOTS: AtomicU64 = AtomicU64::new(0);
static LOOKS: AtomicU64 = AtomicU64::new(0);
static MOST: AtomicU64 = AtomicU64::new(0);
static SPENT: AtomicU64 = AtomicU64::new(0);

/// Set by `hillsim trace --explain`: print each lookahead's options and
/// their scores.
pub static EXPLAIN: AtomicBool = AtomicBool::new(false);

/// Set by `hillsim usage --overrules`: keep every priority decision the
/// lookahead took, with what the policy alone would have done there.
pub static TALLY: AtomicBool = AtomicBool::new(false);
static OVERRULES: Mutex<Vec<Overrule>> = Mutex::new(Vec::new());

/// One priority decision the lookahead took. `policy` and `pick` are empty
/// when it chose what the policy would have.
pub struct Overrule {
    pub seat: usize,
    pub when: Timing,
    /// What the policy alone would have done.
    pub policy: String,
    /// What the lookahead did.
    pub pick: String,
    /// How much better the lookahead scored its pick than the policy's
    /// choice, in the evaluation's units (NaN when the policy's choice was
    /// not among the options tried). Past about 100, a game was won or
    /// lost inside the lookahead.
    pub margin: f64,
}

/// The decisions kept since the last call.
pub fn take_overrules() -> Vec<Overrule> {
    OVERRULES.lock().map(|mut rows| std::mem::take(&mut *rows)).unwrap_or_default()
}

/// (pilots, decisions looked ahead at, most in one game, pilots out of budget)
pub fn lookahead_use() -> (u64, u64, u64, u64) {
    (PILOTS.load(Ordering::Relaxed), LOOKS.load(Ordering::Relaxed), MOST.load(Ordering::Relaxed), SPENT.load(Ordering::Relaxed))
}

/// One thing the pilot could do at the decision in front of it.
#[derive(Clone, Debug)]
enum Cand {
    /// The option at this index.
    Option(usize),
    /// Pass (the option at this index) and cast nothing at sorcery speed
    /// for the rest of the turn.
    Hold(usize),
    /// The option at this index, and nothing more at sorcery speed for
    /// the rest of the turn: a play with the rest of the mana kept open.
    Then(usize),
    Attack(Vec<ObjId>),
    Block(Vec<(ObjId, ObjId)>),
}

pub struct Skilled {
    policy: Policy,
    cfg: Config,
    seed: u64,
    /// An attack being declared one creature at a time: the turn and the
    /// whole set.
    attack_plan: Option<(u32, Vec<ObjId>)>,
    block_plan: Option<(u32, Vec<(ObjId, ObjId)>)>,
    /// Decisions looked ahead at so far this game.
    looks: u32,
    /// The fitted model, once looked up (None inside: the hand-set
    /// evaluation).
    model: Option<Option<&'static Model>>,
    /// A pilot inside another pilot's lookahead: left out of the totals.
    quiet: bool,
}

impl Drop for Skilled {
    fn drop(&mut self) {
        if !self.cfg.search || self.quiet {
            return;
        }
        let n = u64::from(self.looks);
        PILOTS.fetch_add(1, Ordering::Relaxed);
        LOOKS.fetch_add(n, Ordering::Relaxed);
        MOST.fetch_max(n, Ordering::Relaxed);
        if self.looks >= self.cfg.budget {
            SPENT.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Scores this close are a tie, settled by the policy's own preference:
/// in the hand-set evaluation's units, and as a chance of winning.
const TIE_HAND: f64 = 0.15;
const TIE_FITTED: f64 = 0.01;

fn same_set<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

impl Skilled {
    pub fn new(seed: u64, cfg: Config) -> Self {
        Skilled { policy: Policy::new(), cfg, seed: seed ^ 0x9e37_79b9_7f4a_7c15, attack_plan: None, block_plan: None, looks: 0, model: None, quiet: false }
    }

    /// A policy for a lookahead that chooses cards as this pilot does, so
    /// that a Stock Up tried in a lookahead finds what the pilot would
    /// take.
    fn fresh(&self, hold_turn: u32) -> Policy {
        let mut p = Policy::fresh(hold_turn);
        p.cards = self.policy.cards;
        p
    }

    fn next_seed(&mut self) -> u64 {
        // SplitMix64.
        self.seed = self.seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Play `sim` on with the fast policy in both seats until `me`'s turn
    /// `stop_turn` begins, and score it. With `nest`, pilots that look
    /// ahead themselves take the decisions the settings name; they are
    /// seeded from `seed`, the deal's own, so every option tried on a deal
    /// meets the same ones.
    fn rollout(&self, mut sim: Engine, me: PlayerId, stop_turn: u32, mut policies: [Policy; 2], seed: u64) -> f64 {
        let model = self.model.flatten();
        let mut them = (self.cfg.nest > 0).then(|| {
            let cfg = Config { samples: self.cfg.nest, nest: 0, budget: 40, ..self.cfg };
            let mut p = Skilled::new(seed, cfg);
            p.quiet = true;
            p.model = self.model;
            p.policy.cards = self.policy.cards;
            p
        });
        let mut mine = (self.cfg.nest > 0 && self.cfg.nest_me).then(|| {
            let cfg = Config { samples: self.cfg.nest, nest: 0, budget: 40, ..self.cfg };
            let mut p = Skilled::new(seed ^ 0x5555, cfg);
            p.quiet = true;
            p.model = self.model;
            p.policy = self.fresh(policies[me.index()].hold_turn);
            p
        });
        let score = |state: &GameState| match model {
            Some(m) => m.win_probability(state, me),
            None => eval::evaluate(state, me),
        };
        let (win, draw, loss) = if model.is_some() { (1.0, 0.5, 0.0) } else { (eval::WIN, 0.0, -eval::WIN) };
        let mut steps = 0u32;
        loop {
            let choice = match sim.current() {
                StepResult::Over(GameResult::Win { winner }) => return if *winner == me { win } else { loss },
                StepResult::Over(GameResult::Draw) => return draw,
                StepResult::Decision(d) => {
                    if sim.state().turn_number >= stop_turn || steps >= self.cfg.cap {
                        return score(sim.state());
                    }
                    match &mut them {
                        Some(p) if d.player != me && (self.cfg.nest_all || sim.state().active_player != me) => p.choose_in(&sim, d),
                        _ if d.player == me && mine.is_some() => mine.as_mut().map_or(0, |p| p.choose_in(&sim, d)),
                        _ => policies[d.player.index()].choose(sim.state(), d),
                    }
                }
            };
            steps += 1;
            if sim.step(choice).is_err() {
                return score(sim.state());
            }
        }
    }

    /// Scores within this of the best are a tie.
    fn tie(&self) -> f64 {
        if self.model.flatten().is_some() { TIE_FITTED } else { TIE_HAND }
    }

    /// Do `cand` in `sim`, which stands at (a determinized copy of) the
    /// decision `root`. False if it can't be done there.
    fn apply(sim: &mut Engine, root: &Decision, me: PlayerId, cand: &Cand) -> bool {
        match cand {
            Cand::Option(i) | Cand::Hold(i) | Cand::Then(i) => {
                let want = &root.options[*i];
                let at = match sim.current() {
                    StepResult::Decision(d) if d.options.get(*i) == Some(want) => Some(*i),
                    StepResult::Decision(d) => d.options.iter().position(|c| c == want),
                    StepResult::Over(_) => None,
                };
                at.and_then(|k| u32::try_from(k).ok()).is_some_and(|k| sim.step(k).is_ok())
            }
            Cand::Attack(set) => {
                for _ in 0..set.len() + 2 {
                    let (c, last) = match sim.current() {
                        StepResult::Decision(d) if d.player == me && matches!(d.kind, DecisionKind::DeclareAttackers) => {
                            let c = Policy::attack_choice(d, set);
                            (c, !matches!(d.options[c as usize], Choice::AddAttacker(_)))
                        }
                        _ => return true,
                    };
                    if sim.step(c).is_err() {
                        return false;
                    }
                    if last {
                        break;
                    }
                }
                true
            }
            Cand::Block(set) => {
                for _ in 0..set.len() + 2 {
                    let (c, last) = match sim.current() {
                        StepResult::Decision(d) if d.player == me && matches!(d.kind, DecisionKind::DeclareBlockers) => {
                            let c = Policy::block_choice(d, set);
                            (c, !matches!(d.options[c as usize], Choice::AddBlock { .. }))
                        }
                        _ => return true,
                    };
                    if sim.step(c).is_err() {
                        return false;
                    }
                    if last {
                        break;
                    }
                }
                true
            }
        }
    }

    /// The average score of each candidate over `samples` deals of the
    /// hidden cards.
    fn evaluate(&mut self, engine: &Engine, root: &Decision, cands: &[Cand], samples: u32) -> Vec<f64> {
        let me = root.player;
        let state = engine.state();
        let turn = state.turn_number;
        let stop_turn = if state.active_player == me { turn + 2 } else { turn + 1 } + 2 * self.cfg.turns.saturating_sub(1);
        self.looks += 1;
        let mut sums = vec![0.0f64; cands.len()];
        let mut counts = vec![0u32; cands.len()];
        for _ in 0..samples {
            // `searched` lets no decision in the middle of an event through,
            // so the copy can always be dealt afresh.
            let mut base = engine.clone();
            let seed = self.next_seed();
            base.determinize(me, seed);
            for (k, cand) in cands.iter().enumerate() {
                let mut sim = base.clone();
                if !Self::apply(&mut sim, root, me, cand) {
                    continue;
                }
                let hold = if matches!(cand, Cand::Hold(_) | Cand::Then(_)) { turn } else { self.policy.hold_turn };
                let mut policies = [self.fresh(0), self.fresh(0)];
                policies[me.index()] = self.fresh(hold);
                // Every option of a deal meets the same imagined pilots.
                sums[k] += self.rollout(sim, me, stop_turn, policies, seed);
                counts[k] += 1;
            }
        }
        sums.iter().zip(&counts).map(|(s, n)| if *n > 0 { s / f64::from(*n) } else { f64::NEG_INFINITY }).collect()
    }

    /// The best candidate; among those within a tie of it, the one the
    /// policy likes most (`prefer`, higher first).
    fn best(&self, values: &[f64], prefer: &[f64]) -> usize {
        let tie = self.tie();
        let top = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mut pick = 0usize;
        let mut pick_pref = f64::NEG_INFINITY;
        for (i, v) in values.iter().enumerate() {
            if *v >= top - tie && prefer[i] > pick_pref {
                pick = i;
                pick_pref = prefer[i];
            }
        }
        pick
    }

    /// Print what a lookahead weighed (`hillsim trace --explain`).
    #[allow(clippy::too_many_arguments)]
    fn explain(&self, state: &GameState, d: &Decision, what: &str, cands: &[Cand], values: &[f64], prefer: &[f64], pick: usize) {
        if self.quiet || !EXPLAIN.load(Ordering::Relaxed) {
            return;
        }
        // A fitted score is a chance of winning: shown in percent.
        let scale = if self.model.flatten().is_some() { 100.0 } else { 1.0 };
        let name = |ids: &[ObjId]| ids.iter().map(|id| state.name_of(*id).to_string()).collect::<Vec<_>>().join(", ");
        println!("      P{} weighs {what} ({:?}):", d.player.0 + 1, state.step);
        for (i, c) in cands.iter().enumerate() {
            let text = match c {
                Cand::Option(k) => d.describe_option(*k, state),
                Cand::Hold(_) => "keep the mana open this turn".to_string(),
                Cand::Then(k) => format!("{}, then keep the mana open", d.describe_option(*k, state)),
                Cand::Attack(set) => if set.is_empty() { "no attack".to_string() } else { format!("attack with {}", name(set)) },
                Cand::Block(set) => {
                    if set.is_empty() {
                        "no blocks".to_string()
                    } else {
                        set.iter().map(|(b, a)| format!("{} blocks {}", state.name_of(*b), state.name_of(*a))).collect::<Vec<_>>().join(", ")
                    }
                }
            };
            let short: String = text.chars().take(70).collect();
            println!("        {} {:>8.2}  (policy {:>6.1})  {short}", if i == pick { ">" } else { " " }, values[i] * scale, prefer[i]);
        }
    }

    fn priority(&mut self, engine: &Engine, d: &Decision) -> Option<ChoiceId> {
        let state = engine.state();
        let me = d.player;
        let when = timing(state, me);
        let pass = d.options.iter().position(|c| *c == Choice::Pass)?;
        if when == Timing::Other {
            return None;
        }
        let holding = self.policy.hold_turn == state.turn_number && state.active_player == me;
        if when == Timing::Main && d.options.iter().any(|c| matches!(c, Choice::PlayLand(_))) {
            return if self.cfg.skip & SKIP_LANDS == 0 { self.land(engine, d) } else { None };
        }
        if self.cfg.skip & SKIP_PRIORITY != 0 {
            return None;
        }
        if when == Timing::Main && holding {
            // A held turn stays held.
            return None;
        }
        let mut scored: Vec<(usize, f64, String)> = Vec::new();
        for (i, c) in d.options.iter().enumerate() {
            if i == pass {
                continue;
            }
            if let Choice::Activate { ability, .. } = c
                && matches!(state.pool.ability(*ability), AbilityDef::Activated(a) if a.is_mana_ability()) {
                    continue;
                }
            let s = self.policy.option_score(state, me, when, c);
            if s <= -50.0 {
                continue;
            }
            // Two copies of a card are one option.
            let name = c.describe(state);
            if scored.iter().any(|(_, _, n)| *n == name) {
                continue;
            }
            scored.push((i, s, name));
        }
        if scored.is_empty() {
            return None;
        }
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(self.cfg.max_options);
        let mut cands = vec![Cand::Option(pass)];
        let mut prefer = vec![0.0];
        for (i, s, _) in &scored {
            cands.push(Cand::Option(*i));
            prefer.push(*s);
        }
        let fast_in_hand = state.player(me).hand.iter().any(|id| {
            let p = state.objects.get(*id).map(|o| pf::of(&state.pool, o.def)).unwrap_or_default();
            p.is(pf::FAST) && !p.is(pf::LAND)
        });
        if when == Timing::Main && fast_in_hand {
            cands.push(Cand::Hold(pass));
            prefer.push(-0.5);
            // Holding is not all or nothing: each play is also tried with
            // the rest of the turn's mana kept open.
            if self.cfg.skip & SKIP_THEN == 0 {
                for (i, s, _) in &scored {
                    cands.push(Cand::Then(*i));
                    prefer.push(*s - 0.5);
                }
            }
        }
        #[cfg(test)]
        tests::SEEN.with(|seen| *seen.borrow_mut() = cands.clone());
        let values = self.evaluate(engine, d, &cands, self.cfg.samples);
        let k = self.best(&values, &prefer);
        self.explain(state, d, "what to do", &cands, &values, &prefer, k);
        if !self.quiet && TALLY.load(Ordering::Relaxed) {
            let liked = self.policy_pick(state, d) as usize;
            let chosen = match &cands[k] {
                Cand::Option(i) | Cand::Then(i) => Some(*i),
                _ => None,
            };
            let row = if chosen == Some(liked) {
                Overrule { seat: me.index(), when, policy: String::new(), pick: String::new(), margin: 0.0 }
            } else {
                let pick = match &cands[k] {
                    Cand::Option(i) | Cand::Then(i) => d.options[*i].describe(state),
                    _ => "keep the mana open".to_string(),
                };
                // What the policy's choice scored, when it was among the
                // options tried.
                let liked_value = cands.iter().position(|c| matches!(c, Cand::Option(i) if *i == liked)).map(|j| values[j]);
                Overrule { seat: me.index(), when, policy: d.options[liked].describe(state), pick, margin: liked_value.map_or(f64::NAN, |v| values[k] - v) }
            };
            if let Ok(mut rows) = OVERRULES.lock() {
                rows.push(row);
            }
        }
        match &cands[k] {
            Cand::Hold(i) | Cand::Then(i) => {
                self.policy.hold_turn = state.turn_number;
                u32::try_from(*i).ok()
            }
            Cand::Option(i) => u32::try_from(*i).ok(),
            _ => None,
        }
    }

    /// Which land to play, when the hand offers different ones and the
    /// policy means to play one now: each is tried.
    fn land(&mut self, engine: &Engine, d: &Decision) -> Option<ChoiceId> {
        let state = engine.state();
        let me = d.player;
        let liked = self.policy_pick(state, d) as usize;
        if !matches!(d.options.get(liked), Some(Choice::PlayLand(_))) {
            return None;
        }
        let mut lands: Vec<(usize, f64, String)> = Vec::new();
        for (i, c) in d.options.iter().enumerate() {
            if !matches!(c, Choice::PlayLand(_)) {
                continue;
            }
            let name = c.describe(state);
            if lands.iter().any(|(_, _, n)| *n == name) {
                continue;
            }
            let s = self.policy.option_score(state, me, Timing::Main, c);
            lands.push((i, s, name));
        }
        if lands.len() < 2 {
            return None;
        }
        lands.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        lands.truncate(4);
        let top = lands[0].1;
        let cands: Vec<Cand> = lands.iter().map(|(i, _, _)| Cand::Option(*i)).collect();
        let prefer: Vec<f64> = lands.iter().map(|(_, s, _)| s - top).collect();
        let samples = self.cfg.samples.saturating_sub(1).max(2);
        let values = self.evaluate(engine, d, &cands, samples);
        let k = self.best(&values, &prefer);
        self.explain(state, d, "which land", &cands, &values, &prefer, k);
        u32::try_from(lands[k].0).ok()
    }

    /// The options of a decision inside an action that are worth trying:
    /// the policy's pick first, then the others, or the likeliest few of
    /// many.
    fn inner_options(state: &GameState, d: &Decision, liked: usize) -> Vec<usize> {
        let n = d.options.len();
        // Options that are the same thing are one option: the same words
        // for permanents of one player in the same state. Two tokens of a
        // name are one option; a tapped one and an untapped one, or one
        // with a counter and one without, are two.
        let mut seen: Vec<(String, Option<(PlayerId, String)>)> = Vec::new();
        let mut distinct = |i: usize| {
            let what = match &d.options[i] {
                Choice::Target(Target::Object(id)) => state.objects.get(*id).map(|o| (o.controller, Self::shape(state, *id))),
                _ => None,
            };
            let key = (d.describe_option(i, state), what);
            if seen.contains(&key) {
                false
            } else {
                seen.push(key);
                true
            }
        };
        // The policy's pick first, so it stands for the options like it.
        let mut idx: Vec<usize> = vec![liked];
        distinct(liked);
        let done = d.options.iter().position(|c| *c == Choice::Done).filter(|i| *i != liked);
        let (rest, most): (Vec<usize>, usize) = match d.kind {
            _ if n <= 6 => ((0..n).collect(), n),
            DecisionKind::ChooseTarget { spell, index } | DecisionKind::CopyTarget { spell, index } => {
                // Of many targets, the pick and the ones the policy likes
                // most, five targets in all, and declining where it is
                // offered. Declining comes last unless it is the pick, so
                // among options that score alike a target goes first.
                let scores = Policy::target_scores(state, d, spell, index);
                let mut order: Vec<usize> = (0..n).filter(|i| Some(*i) != done).collect();
                order.sort_by(|a, b| scores[*b].partial_cmp(&scores[*a]).unwrap_or(std::cmp::Ordering::Equal));
                (order, if d.options[liked] == Choice::Done { 6 } else { 5 })
            }
            // Of many other options, the first and the last three beside
            // the pick (and declining, should it be none of those).
            _ => (vec![0, 1, 2, n - 3, n - 2, n - 1], 7),
        };
        for i in rest {
            if idx.len() >= most {
                break;
            }
            if i != liked && Some(i) != done && distinct(i) {
                idx.push(i);
            }
        }
        if let Some(done) = done {
            idx.push(done);
        }
        idx
    }

    /// A decision inside an action (a target, a mode, a yes or no): try
    /// each option, or the likeliest few of many.
    fn inner(&mut self, engine: &Engine, d: &Decision) -> Option<ChoiceId> {
        let state = engine.state();
        let liked = self.policy_pick(state, d);
        let idx = Self::inner_options(state, d, liked as usize);
        if idx.len() <= 1 {
            return None;
        }
        let cands: Vec<Cand> = idx.iter().map(|i| Cand::Option(*i)).collect();
        let prefer: Vec<f64> = idx.iter().map(|i| if *i == liked as usize { 1.0 } else { 0.0 }).collect();
        let samples = self.cfg.samples.saturating_sub(1).max(2);
        let values = self.evaluate(engine, d, &cands, samples);
        let k = self.best(&values, &prefer);
        self.explain(state, d, "a choice", &cands, &values, &prefer, k);
        u32::try_from(idx[k]).ok()
    }

    /// What tells two permanents of one name apart as targets: whether a
    /// card or a token, size, keywords, whether tapped, damage, counters,
    /// what is attached to it and what it is attached to, whether it came
    /// under its controller's control this turn, and its part in combat.
    fn shape(state: &GameState, id: ObjId) -> String {
        let Some(o) = state.objects.get(id) else { return String::new() };
        if o.zone != Zone::Battlefield {
            return String::new();
        }
        let c = state.characteristics(id);
        let size = c.as_ref().filter(|c| c.is_creature()).map_or(String::new(), |c| format!("{}/{}", c.power(), c.toughness()));
        let keywords = c.as_ref().map_or(String::new(), |c| format!("{:?}", c.keywords));
        let mut attached: Vec<&str> = [PlayerId(0), PlayerId(1)].into_iter().flat_map(|p| state.permanents_of(p)).filter(|a| state.objects[*a].attached_to == Some(id)).map(|a| state.name_of(a)).collect();
        attached.sort_unstable();
        let on = o.attached_to.map_or("", |host| state.name_of(host));
        let fight = state.combat.as_ref().map_or("", |cb| match cb.attacker(id) {
            Some(a) if a.blockers.is_empty() => "attacks",
            Some(_) => "attacks, blocked",
            None if cb.is_in_combat(id) => "blocks",
            None => "",
        });
        format!("{:?} {size} {keywords} t{} d{} c{:?} a{attached:?} on {on} new{} {fight}", o.kind, o.tapped, o.damage, o.counters, !o.controlled_since_turn_start)
    }

    /// What the fast policy would choose, without recording it.
    fn policy_pick(&self, state: &GameState, d: &Decision) -> ChoiceId {
        self.fresh(self.policy.hold_turn).choose(state, d)
    }

    fn attackers(&mut self, engine: &Engine, d: &Decision) -> Option<ChoiceId> {
        let state = engine.state();
        let me = d.player;
        let turn = state.turn_number;
        if let Some((t, set)) = &self.attack_plan {
            if *t == turn {
                let c = Policy::attack_choice(d, set);
                if !matches!(d.options[c as usize], Choice::AddAttacker(_)) {
                    self.attack_plan = None;
                }
                return Some(c);
            }
            self.attack_plan = None;
        }
        let eligible = Policy::eligible_attackers(d);
        if eligible.is_empty() {
            return None;
        }
        let base = Policy::attack_set(state, me, &eligible);
        let opp = state.opponent(me);
        let blockers: Vec<_> = state.creatures_of(opp).filter(|id| !state.objects[*id].tapped).filter_map(|id| state.characteristics(id)).collect();
        let evasive: Vec<ObjId> = eligible
            .iter()
            .copied()
            .filter(|id| {
                state.characteristics(*id).is_some_and(|a| {
                    a.power() > 0 && blockers.iter().all(|b| a.has(Keyword::Unblockable) || (a.has(Keyword::Flying) && !(b.has(Keyword::Flying) || b.has(Keyword::Reach))))
                })
            })
            .collect();
        let mut by_value: Vec<ObjId> = eligible.clone();
        by_value.sort_by(|a, b| eval::permanent_value(state, *b).partial_cmp(&eval::permanent_value(state, *a)).unwrap_or(std::cmp::Ordering::Equal));
        let mut sets: Vec<Vec<ObjId>> = vec![base.clone(), Vec::new(), eligible.clone(), evasive];
        // Everything but one creature kept home, for the two best.
        for keep in by_value.iter().take(2) {
            sets.push(eligible.iter().copied().filter(|x| x != keep).collect());
        }
        // The policy's attack with one more creature.
        for extra in by_value.iter().filter(|x| !base.contains(x)).take(2) {
            let mut s = base.clone();
            s.push(*extra);
            sets.push(s);
        }
        let full = d.options.iter().any(|c| matches!(c, Choice::Attackers(_)));
        let mut unique: Vec<Vec<ObjId>> = Vec::new();
        for s in sets {
            let legal = !full || d.options.iter().any(|c| matches!(c, Choice::Attackers(o) if same_set(o, &s)));
            if legal && !unique.iter().any(|u| same_set(u, &s)) {
                unique.push(s);
            }
        }
        unique.truncate(7);
        if unique.is_empty() {
            return None;
        }
        let pick = if unique.len() == 1 {
            0
        } else {
            let cands: Vec<Cand> = unique.iter().map(|s| Cand::Attack(s.clone())).collect();
            let prefer: Vec<f64> = unique.iter().map(|s| if same_set(s, &base) { 1.0 } else { 0.0 }).collect();
            let values = self.evaluate(engine, d, &cands, self.cfg.samples);
            let k = self.best(&values, &prefer);
            self.explain(state, d, "attacks", &cands, &values, &prefer, k);
            k
        };
        let set = unique.swap_remove(pick);
        let c = Policy::attack_choice(d, &set);
        if matches!(d.options[c as usize], Choice::AddAttacker(_)) {
            self.attack_plan = Some((turn, set));
        }
        Some(c)
    }

    fn blockers(&mut self, engine: &Engine, d: &Decision) -> Option<ChoiceId> {
        let state = engine.state();
        let me = d.player;
        let turn = state.turn_number;
        if let Some((t, set)) = &self.block_plan {
            if *t == turn {
                let c = Policy::block_choice(d, set);
                if !matches!(d.options[c as usize], Choice::AddBlock { .. }) {
                    self.block_plan = None;
                }
                return Some(c);
            }
            self.block_plan = None;
        }
        let legal = Policy::legal_blocks(d);
        if legal.is_empty() {
            return None;
        }
        let base = Policy::block_set(state, me, &legal);
        let combat = state.combat.as_ref()?;
        let mut attackers: Vec<(ObjId, i32)> = combat
            .attackers
            .iter()
            .filter(|a| matches!(a.attacking, Target::Player(p) if p == me))
            .filter_map(|a| state.characteristics(a.id).map(|c| (a.id, c.power())))
            .collect();
        attackers.sort_by_key(|(_, p)| -p);
        let value = |id: ObjId| eval::permanent_value(state, id);
        let mut sets: Vec<Vec<(ObjId, ObjId)>> = vec![base.clone(), Vec::new()];
        // Everything blocked that can be, cheapest bodies first.
        let mut all: Vec<(ObjId, ObjId)> = Vec::new();
        for (a, _) in &attackers {
            let b = legal
                .iter()
                .filter(|(b, at)| at == a && !all.iter().any(|(used, _)| used == b))
                .min_by(|x, y| value(x.0).partial_cmp(&value(y.0)).unwrap_or(std::cmp::Ordering::Equal));
            if let Some(pair) = b {
                all.push(*pair);
            }
        }
        sets.push(all);
        // The two biggest attackers, each met alone by the cheapest
        // blocker, by the biggest, and by two at once.
        for (a, _) in attackers.iter().take(2) {
            let mut mine: Vec<ObjId> = legal.iter().filter(|(_, at)| at == a).map(|(b, _)| *b).collect();
            mine.sort_by(|x, y| value(*x).partial_cmp(&value(*y)).unwrap_or(std::cmp::Ordering::Equal));
            if let Some(cheap) = mine.first() {
                sets.push(vec![(*cheap, *a)]);
                let mut with = base.clone();
                if !with.iter().any(|(b, at)| b == cheap || at == a) {
                    with.push((*cheap, *a));
                    sets.push(with);
                }
            }
            if let Some(big) = mine.last() {
                sets.push(vec![(*big, *a)]);
            }
            if mine.len() >= 2 {
                sets.push(vec![(mine[mine.len() - 1], *a), (mine[mine.len() - 2], *a)]);
            }
        }
        let full = d.options.iter().any(|c| matches!(c, Choice::Blocks(_)));
        let mut unique: Vec<Vec<(ObjId, ObjId)>> = Vec::new();
        for s in sets {
            let ok = !full || d.options.iter().any(|c| matches!(c, Choice::Blocks(o) if same_set(o, &s)));
            if ok && !unique.iter().any(|u| same_set(u, &s)) {
                unique.push(s);
            }
        }
        unique.truncate(8);
        if unique.is_empty() {
            return None;
        }
        let pick = if unique.len() == 1 {
            0
        } else {
            let cands: Vec<Cand> = unique.iter().map(|s| Cand::Block(s.clone())).collect();
            let prefer: Vec<f64> = unique.iter().map(|s| if same_set(s, &base) { 1.0 } else { 0.0 }).collect();
            let samples = self.cfg.samples.saturating_sub(1).max(2);
            let values = self.evaluate(engine, d, &cands, samples);
            let k = self.best(&values, &prefer);
            self.explain(state, d, "blocks", &cands, &values, &prefer, k);
            k
        };
        let set = unique.swap_remove(pick);
        let c = Policy::block_choice(d, &set);
        if matches!(d.options[c as usize], Choice::AddBlock { .. }) {
            self.block_plan = Some((turn, set));
        }
        Some(c)
    }

    fn searched(&mut self, engine: &Engine, d: &Decision) -> Option<ChoiceId> {
        // The engine can't deal the hidden cards afresh in the middle of
        // an event, and a lookahead on the real ones would read them.
        if engine.mid_decision() {
            return None;
        }
        match d.kind {
            DecisionKind::PriorityAction => self.priority(engine, d),
            DecisionKind::DeclareAttackers if self.cfg.skip & SKIP_ATTACKS != 0 => None,
            DecisionKind::DeclareBlockers if self.cfg.skip & SKIP_BLOCKS != 0 => None,
            DecisionKind::DeclareAttackers => self.attackers(engine, d),
            DecisionKind::DeclareBlockers => self.blockers(engine, d),
            _ if self.cfg.skip & SKIP_INNER != 0 => None,
            DecisionKind::ChooseTarget { .. }
            | DecisionKind::CopyTarget { .. }
            | DecisionKind::ChooseMode { .. }
            | DecisionKind::YouMay { .. }
            | DecisionKind::ChooseX { .. }
            | DecisionKind::Kicker { .. }
            | DecisionKind::OptionalCost { .. }
            | DecisionKind::Bargain { .. }
            | DecisionKind::Offspring { .. }
            | DecisionKind::Gift { .. }
            | DecisionKind::Teamwork { .. }
            | DecisionKind::ChooseAdditionalCost { .. }
            | DecisionKind::ChooseOption { .. }
            | DecisionKind::ChooseCard
            | DecisionKind::ChooseSacrifice { .. }
            | DecisionKind::Edict
            | DecisionKind::PutFromHand
            | DecisionKind::CastFromExile { .. }
            | DecisionKind::ChooseCopy
            | DecisionKind::Divide { .. } => self.inner(engine, d),
            _ => None,
        }
    }
}

impl Agent for Skilled {
    fn choose(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        self.policy.choose(state, d)
    }

    fn choose_in(&mut self, engine: &Engine, d: &Decision) -> ChoiceId {
        if d.options.len() <= 1 {
            return 0;
        }
        if self.model.is_none() {
            let pool = &engine.state().pool;
            self.model = Some(match self.cfg.scoring {
                Scoring::Fitted => value::shipped(pool),
                Scoring::Hand => None,
                Scoring::File(path) => value::from_file(path, pool),
            });
            self.policy.cards = match self.cfg.cards {
                Cards::Shipped => crate::strat::shipped(),
                Cards::Rules => None,
                Cards::File(path) => value::from_file(path, pool).and_then(Model::strat),
            };
        }
        if self.cfg.search && self.looks < self.cfg.budget {
            let held = self.policy.hold_turn;
            if let Some(c) = self.searched(engine, d) {
                if (c as usize) < d.options.len() && self.policy.allows(engine.state(), &d.options[c as usize]) {
                    self.policy.note(d, c);
                    return c;
                }
                // A choice that isn't made holds nothing: "this play, then
                // keep the mana open" would leave the turn held without
                // the play.
                self.policy.hold_turn = held;
            }
        }
        self.policy.choose(engine.state(), d)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::Arc;

    use super::*;

    thread_local! {
        /// The candidates of the last priority decision this thread looked ahead at.
        pub(super) static SEEN: RefCell<Vec<Cand>> = const { RefCell::new(Vec::new()) };
    }

    const A: PlayerId = PlayerId(0);

    /// The position a scenario's setup lines describe.
    fn position(setup: &str) -> Engine {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let text = format!("scenario \"lookahead\" {{\n{setup}\n  run_to turn 1 end\n}}\n");
        let sc = antikythera_scenario::parse(&text).expect("scenario parses");
        antikythera_scenario::start_engine(&pool, &sc[0]).expect("engine starts")
    }

    fn hand_pilot(budget: u32) -> Skilled {
        Skilled::new(7, Config { scoring: Scoring::Hand, budget, ..Config::default() })
    }

    #[test]
    fn best_takes_the_top_score_and_settles_ties_by_the_policy() {
        let p = hand_pilot(10);
        assert_eq!(p.tie(), TIE_HAND);
        // A clear winner wins whatever the policy prefers.
        assert_eq!(p.best(&[1.0, 2.0, 0.0], &[9.0, 0.0, 9.0]), 1);
        // Within the tie of the best, the policy's favourite.
        assert_eq!(p.best(&[1.0, 1.0 + TIE_HAND * 0.9, 0.5], &[0.0, -1.0, 5.0]), 0);
        // Just outside the tie, the score decides.
        assert_eq!(p.best(&[1.0, 1.0 + TIE_HAND * 1.1], &[5.0, 0.0]), 1);
        // Equal scores and preferences: the first, so the order of candidates is the last word.
        assert_eq!(p.best(&[0.3, 0.3, 0.3], &[1.0, 1.0, 1.0]), 0);
        // A candidate that couldn't be tried (no sample) loses to any that was.
        assert_eq!(p.best(&[f64::NEG_INFINITY, -5.0], &[9.0, 0.0]), 1);
        // None tried: the policy's favourite.
        assert_eq!(p.best(&[f64::NEG_INFINITY, f64::NEG_INFINITY], &[0.0, 1.0]), 1);
    }

    /// The first decision of player A in the position, and the pilot's
    /// answer to it at priority.
    fn first_priority(setup: &str) -> (Option<ChoiceId>, Vec<Cand>, Decision) {
        let engine = position(setup);
        let d = match engine.current() {
            StepResult::Decision(d) => d.clone(),
            other => panic!("no decision: {other:?}"),
        };
        assert_eq!(d.player.index(), 0, "player A decides first");
        SEEN.with(|s| s.borrow_mut().clear());
        let mut p = hand_pilot(10);
        let c = p.priority(&engine, &d);
        (c, SEEN.with(|s| s.borrow().clone()), d)
    }

    #[test]
    fn keeping_the_mana_open_is_tried_only_with_a_fast_card_in_hand() {
        // A flash creature in hand at its own main phase: passing, casting it, or holding the turn.
        let (c, cands, d) = first_priority("  battlefield A: 2 \"Island\"\n  hand A: \"Floodpits Drowner\"\n  start turn 1 A precombat_main");
        assert!(cands.iter().any(|c| matches!(c, Cand::Hold(_))), "{cands:?}");
        assert!(matches!(cands[0], Cand::Option(i) if d.options[i] == Choice::Pass), "passing is the first candidate: {cands:?}");
        assert!(c.is_some_and(|c| (c as usize) < d.options.len()));
        // Only sorcery-speed cards: nothing to hold for.
        let (_, cands, _) = first_priority("  battlefield A: 2 \"Forest\"\n  hand A: \"Grizzly Bears\"\n  start turn 1 A precombat_main");
        assert!(!cands.is_empty(), "the bears are worth a look");
        assert!(!cands.iter().any(|c| matches!(c, Cand::Hold(_))), "{cands:?}");
    }

    #[test]
    fn the_budget_caps_lookaheads_and_the_policy_plays_on() {
        for budget in [0, 2] {
            let mut e = position("  battlefield A: 3 \"Island\", \"Grizzly Bears\"\n  battlefield B: 3 \"Forest\", \"Grizzly Bears\"\n  hand A: \"Floodpits Drowner\", \"Opt\"\n  hand B: \"Grizzly Bears\"\n  start turn 1 A precombat_main");
            let mut pilots = [hand_pilot(budget), hand_pilot(budget)];
            let mut steps = 0;
            while let StepResult::Decision(d) = e.current() {
                let d = d.clone();
                let c = pilots[d.player.index()].choose_in(&e, &d);
                e.step(c).expect("a legal choice");
                steps += 1;
                if e.state().turn_number > 4 || steps > 2000 {
                    break;
                }
            }
            assert!(steps > 20, "the game went on ({steps} decisions)");
            for p in &pilots {
                assert!(p.looks <= budget, "{} lookaheads with a budget of {budget}", p.looks);
            }
            if budget > 0 {
                assert_eq!(pilots[0].looks, budget, "player A had more than {budget} decisions worth a look");
            }
            for p in &mut pilots {
                p.quiet = true;
            }
        }
    }

    /// Play turn 1 with the named pilot in both seats.
    fn play_turn(engine: &mut Engine, pilot: &str) {
        let mut pilots = [crate::pilot::by_name(pilot, 5).expect("a pilot"), crate::pilot::by_name(pilot, 6).expect("a pilot")];
        for _ in 0..300 {
            let d = match engine.current() {
                StepResult::Decision(d) if engine.state().turn_number == 1 => d.clone(),
                _ => return,
            };
            let c = pilots[d.player.index()].choose_in(engine, &d);
            engine.step(c).expect("a legal choice");
        }
        panic!("turn 1 did not end");
    }

    fn count(state: &GameState, name: &str) -> usize {
        state.permanents_of(A).filter(|id| state.name_of(*id) == name).count()
    }

    /// Two creatures of one name are one target while they are alike and
    /// two once they differ.
    #[test]
    fn same_named_targets_differ_by_their_state() {
        let options = |bears: &str| {
            let mut e = position(&format!("  battlefield A: \"Mountain\"\n  battlefield B: {bears}\n  hand A: \"Shock\"\n  start turn 1 A precombat_main"));
            for _ in 0..20 {
                let d = match e.current() {
                    StepResult::Decision(d) => d.clone(),
                    _ => panic!("no decision"),
                };
                if matches!(d.kind, DecisionKind::ChooseTarget { .. }) {
                    return Skilled::inner_options(e.state(), &d, 0).len();
                }
                let c = d.options.iter().position(|c| matches!(c, Choice::Cast(_))).or_else(|| d.options.iter().position(|c| !matches!(c, Choice::Pass))).unwrap();
                e.step(c as u32).expect("a legal choice");
            }
            panic!("Shock asked for no target");
        };
        // Either player, and the bears once or twice.
        let alike = options("2 \"Grizzly Bears\"");
        assert_eq!(options("\"Grizzly Bears\", \"Grizzly Bears\" tapped"), alike + 1);
    }

    /// Of many options the pick comes first, declining is kept, and the
    /// count is held: five targets where there is no declining, and the
    /// first and last three of other options beside the pick.
    #[test]
    fn many_options_keep_the_pick_and_the_end() {
        let mut e = position(
            "  battlefield A: \"Mountain\"\n  battlefield B: \"Grizzly Bears\", \"Hill Giant\", \"Craw Wurm\", \"Llanowar Elves\", \"Air Elemental\", \"Serra Angel\", \"Runeclaw Bear\"\n  hand A: \"Shock\"\n  start turn 1 A precombat_main",
        );
        let target = loop {
            let d = match e.current() {
                StepResult::Decision(d) => d.clone(),
                _ => panic!("no decision"),
            };
            if matches!(d.kind, DecisionKind::ChooseTarget { .. }) {
                break d;
            }
            let c = d.options.iter().position(|c| matches!(c, Choice::Cast(_))).or_else(|| d.options.iter().position(|c| !matches!(c, Choice::Pass))).unwrap();
            e.step(c as u32).expect("a legal choice");
        };
        let n = target.options.len();
        assert!(n > 6, "{n} targets");
        for liked in [0, n - 1] {
            let idx = Skilled::inner_options(e.state(), &target, liked);
            assert_eq!(idx[0], liked);
            assert_eq!(idx.len(), 5, "{idx:?}");
        }
        // With declining among them: the pick, four more and "done" last.
        let mut with_done = target.clone();
        with_done.options.push(Choice::Done);
        let idx = Skilled::inner_options(e.state(), &with_done, 3);
        assert_eq!((idx[0], idx.len(), idx.last()), (3, 6, Some(&n)), "{idx:?}");
        // With declining as the pick: it first, and five targets.
        let idx = Skilled::inner_options(e.state(), &with_done, n);
        assert_eq!((idx[0], idx.len()), (n, 6), "{idx:?}");
        assert!(idx[1..].iter().all(|i| *i < n));
        // Nine values of X with the fifth picked: it, the first three and
        // the last three.
        let DecisionKind::ChooseTarget { spell, .. } = target.kind else { unreachable!() };
        let x = Decision { player: target.player, kind: DecisionKind::ChooseX { spell }, options: (0..9).map(Choice::X).collect(), labels: Vec::new() };
        assert_eq!(Skilled::inner_options(e.state(), &x, 4), vec![4, 0, 1, 2, 6, 7, 8]);
    }

    /// A creature that returns itself from the graveyard is brought back
    /// when there is the mana and nothing better to do with it.
    #[test]
    fn a_creature_that_returns_itself_comes_back() {
        let setup = "  battlefield A: 6 \"Forest\"\n  graveyard A: \"Sandman, Shifting Scoundrel\", \"Forest\"\n  start turn 1 A precombat_main";
        for pilot in ["skilled", "skilled-fast"] {
            let mut e = position(setup);
            play_turn(&mut e, pilot);
            assert_eq!(count(e.state(), "Sandman, Shifting Scoundrel"), 1, "{pilot}");
        }
    }
}
