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
//! At the land drop the lands are compared with each other, and the land
//! is not always first. A play that the land's trigger should see (a warp
//! cast of a landfall permanent, a crew beside one) is weighed like
//! another land (`land`). A play that may find a card to play this turn
//! comes before the land when the pilot would make it next anyway and it
//! is paid for the same way (`sooner`): the cards it shows are then seen
//! with the land drop still to make.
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
use antikythera_core::digest::state_digest;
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
    pub skip: u16,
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
    /// Attackers are not sent at a planeswalker together
    /// (`Policy::lone_attackers`): the pilot of before 2026-12-18.
    pub lone_attackers: bool,
}

pub const SKIP_ATTACKS: u16 = 1;
pub const SKIP_BLOCKS: u16 = 2;
pub const SKIP_PRIORITY: u16 = 4;
pub const SKIP_LANDS: u16 = 8;
pub const SKIP_INNER: u16 = 16;
/// Not a kind of decision: without the "this play, then keep the mana
/// open" options at a priority decision (holding is all or nothing).
pub const SKIP_THEN: u16 = 32;
/// Not a kind of decision: a land always comes before another play of the
/// main phase, as the policy has it (`sooner`, and the plays `land` tries
/// beside the lands).
pub const SKIP_ORDER: u16 = 64;
/// Not a kind of decision: the rule policy without what a deck's role
/// adds to it (`Policy::no_role`), in the pilot's own decisions and in
/// the players it imagines.
pub const SKIP_ROLE: u16 = 128;
/// Not a kind of decision: a spell is weighed with the first target or
/// mode the policy would give it, and no other (`Skilled::aims`).
pub const SKIP_AIMS: u16 = 256;
/// Leave the lookahead free to answer a target question against the
/// policy's veto, and to ask again about a target it has already weighed
/// (the pilot of before 2026-12-25).
pub const SKIP_VETO: u16 = 512;
/// Mulligans and bottoms as before 2026-12-25 (`Policy::old_hands`).
pub const SKIP_HANDS: u16 = 1024;
/// No search for a way to win this turn (`Skilled::kill`).
pub const SKIP_KILL: u16 = 2048;
/// Positions a search for a win this turn may look at.
const KILL_NODES: u32 = 1500;
/// Choices of its own it may string together.
const KILL_DEPTH: usize = 14;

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
        Config { search: true, samples: 4, max_options: 5, cap: 220, budget: 1500, scoring: Scoring::Fitted, cards: Cards::Shipped, turns: 1, skip: 0, nest: 0, nest_all: false, nest_me: false, lone_attackers: false }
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
    /// The option at this index with this answer to the first question it
    /// asks (a target, a mode, X, a kicker), and with `hold` nothing more
    /// at sorcery speed for the rest of the turn.
    Aim { option: usize, answer: Choice, hold: bool },
    Attack(Vec<ObjId>),
    Block(Vec<(ObjId, ObjId)>),
}

pub struct Skilled {
    policy: Policy,
    /// The answer that made a play the best one (`Cand::Aim`), given when
    /// the play asks its first question.
    aim: Option<Choice>,
    /// The rest of a line found to win this turn, first choice first.
    kill: std::collections::VecDeque<Choice>,
    /// The turn the line was found in and the deal it was found on.
    kill_at: (u32, u64),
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
    /// Asking what it would do next on a copy of the game (`sooner`).
    peeking: bool,
    /// What it answered there, kept for when the game comes to that
    /// decision: one question gets one answer.
    planned: Option<Plan>,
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
/// At or below this a policy score says "never".
const VETO: f64 = -50.0;
const TIE_FITTED: f64 = 0.01;

/// The pilot's answer to a decision it has looked at on a copy of the
/// game, before the game came to it.
struct Plan {
    /// The state at that decision (`state_digest`).
    digest: u64,
    turn: u32,
    /// The option chosen; None where the policy chooses.
    pick: Option<(ChoiceId, Choice)>,
    /// The turn held with that choice (`Policy::hold_turn`).
    hold: u32,
}

/// What a play cost its player (`Skilled::paid`).
struct Paid {
    tapped: Vec<ObjId>,
    life: i32,
    /// The player's lands left untapped.
    open: Vec<ObjId>,
}

/// Whether resolving this play may hand its player a card to play this
/// turn: a spell that draws or looks for cards, a permanent that does so
/// as it enters, an ability that does. A land found that way before the
/// land drop is one the turn can still use.
fn finds_cards(state: &GameState, c: &Choice) -> bool {
    match c {
        Choice::Cast(id) => state.objects.get(*id).is_some_and(|o| pf::finds_cards(state.pool.get(o.def))),
        Choice::Activate { ability, .. } => matches!(state.pool.ability(*ability), AbilityDef::Activated(a) if !a.is_mana_ability() && pf::finds_line(&a.text.to_lowercase())),
        _ => false,
    }
}

/// Whether the player could cast a counterspell now, as far as the table
/// shows: one of their untapped lands makes blue mana. A rough reading,
/// on the careful side for lands: a land that makes blue only beside
/// another land, or by a type chosen as it entered, counts. Blue mana
/// from anything else (a Treasure, a creature) does not.
fn blue_open(state: &GameState, p: PlayerId) -> bool {
    const BLUE: u8 = 1 << 1;
    state.permanents_of(p).any(|id| {
        let o = &state.objects[id];
        !o.tapped && state.pool.get(o.def).is_land() && pf::land(&state.pool, o.def).colors & BLUE != 0
    })
}

/// Whether this play gains from being made before the turn's land: a
/// landfall permanent that only its warp cost puts down before the land
/// (the policy already casts one in full first), and a crew while a
/// landfall permanent is in play, since what the land's trigger does to a
/// creature it can't do to a Vehicle nobody is driving.
fn sees_land(state: &GameState, me: PlayerId, c: &Choice) -> bool {
    let landfall = |id: ObjId| state.objects.get(id).is_some_and(|o| pf::of(&state.pool, o.def).is(pf::LANDFALL));
    match c {
        Choice::CastWarp(id) => state.objects.get(*id).is_some_and(|o| {
            let p = pf::of(&state.pool, o.def);
            p.is(pf::LANDFALL) && p.is(pf::PERMANENT)
        }),
        Choice::Activate { ability, .. } => matches!(state.pool.ability(*ability), AbilityDef::Activated(a) if a.cost.crew > 0) && state.permanents_of(me).any(landfall),
        _ => false,
    }
}

fn same_set<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

impl Skilled {
    pub fn new(seed: u64, cfg: Config) -> Self {
        let mut policy = Policy::new();
        policy.no_role = cfg.skip & SKIP_ROLE != 0;
        policy.old_hands = cfg.skip & SKIP_HANDS != 0;
        policy.lone_attackers = cfg.lone_attackers;
        Skilled { policy, cfg, seed: seed ^ 0x9e37_79b9_7f4a_7c15, attack_plan: None, block_plan: None, aim: None, kill: std::collections::VecDeque::new(), kill_at: (0, 0), looks: 0, model: None, quiet: false, peeking: false, planned: None }
    }

    /// A policy for a lookahead that chooses cards as this pilot does, so
    /// that a Stock Up tried in a lookahead finds what the pilot would
    /// take.
    fn fresh(&self, hold_turn: u32) -> Policy {
        let mut p = Policy::fresh(hold_turn);
        p.cards = self.policy.cards;
        p.no_role = self.policy.no_role;
        p.lone_attackers = self.policy.lone_attackers;
        p.roles = self.policy.roles;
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
            Cand::Aim { option, answer, .. } => {
                if !Self::apply(sim, root, me, &Cand::Option(*option)) {
                    return false;
                }
                let at = match sim.current() {
                    StepResult::Decision(d) if d.player == me => d.options.iter().position(|c| c == answer),
                    _ => None,
                };
                at.and_then(|k| u32::try_from(k).ok()).is_some_and(|k| sim.step(k).is_ok())
            }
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
                let hold = if matches!(cand, Cand::Hold(_) | Cand::Then(_) | Cand::Aim { hold: true, .. }) { turn } else { self.policy.hold_turn };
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
                Cand::Aim { option, answer, hold } => format!("{} [{}]{}", d.describe_option(*option, state), answer.describe(state), if *hold { ", then keep the mana open" } else { "" }),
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
        if let Some(plan) = self.planned.take() {
            if plan.digest == state_digest(state) && plan.pick.as_ref().is_none_or(|(c, want)| d.options.get(*c as usize) == Some(want)) {
                // Already weighed, with the land still in hand.
                self.policy.hold_turn = plan.hold;
                return plan.pick.map(|(c, _)| c);
            }
            // Still to come: the land's own triggers resolve first.
            if plan.turn == state.turn_number && !(when == Timing::Main && state.stack.is_empty()) {
                self.planned = Some(plan);
            }
        }
        // An answer kept from before the budget ran out stood above; no
        // new lookahead past it.
        if when == Timing::Other || self.looks >= self.cfg.budget {
            return None;
        }
        let holding = self.policy.hold_turn == state.turn_number && state.active_player == me;
        if when == Timing::Main && d.options.iter().any(|c| matches!(c, Choice::PlayLand(_))) {
            if self.cfg.skip & SKIP_LANDS != 0 {
                return None;
            }
            let pick = self.land(engine, d);
            if self.cfg.skip & SKIP_ORDER != 0 || self.peeking || holding {
                return pick;
            }
            // The land about to be played, by the lookahead or the policy.
            let land = pick.map_or_else(|| self.policy_pick(state, d) as usize, |c| c as usize);
            if !matches!(d.options.get(land), Some(Choice::PlayLand(_))) {
                return pick;
            }
            return self.sooner(engine, d, land).or(pick);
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
        if self.cfg.skip & (SKIP_AIMS | SKIP_INNER) == 0 {
            let then = cands.iter().any(|c| matches!(c, Cand::Then(_)));
            for (i, s, _) in &scored {
                for answer in self.aims(engine, me, *i) {
                    // Behind the play as the policy would aim it, so that
                    // a tie leaves the aim to the policy.
                    cands.push(Cand::Aim { option: *i, answer: answer.clone(), hold: false });
                    prefer.push(*s - 0.6);
                    if then {
                        cands.push(Cand::Aim { option: *i, answer, hold: true });
                        prefer.push(*s - 0.7);
                    }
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
                Cand::Option(i) | Cand::Then(i) | Cand::Aim { option: i, .. } => Some(*i),
                _ => None,
            };
            let row = if chosen == Some(liked) {
                Overrule { seat: me.index(), when, policy: String::new(), pick: String::new(), margin: 0.0 }
            } else {
                let pick = match &cands[k] {
                    Cand::Option(i) | Cand::Then(i) | Cand::Aim { option: i, .. } => d.options[*i].describe(state),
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
            Cand::Hold(i) => {
                self.policy.hold_turn = state.turn_number;
                u32::try_from(*i).ok()
            }
            Cand::Then(i) => {
                self.policy.hold_turn = state.turn_number;
                self.settle(engine, me, &cands, *i);
                u32::try_from(*i).ok()
            }
            Cand::Aim { option, answer, hold } => {
                self.aim = Some(answer.clone());
                if *hold {
                    self.policy.hold_turn = state.turn_number;
                }
                u32::try_from(*option).ok()
            }
            Cand::Option(i) => {
                self.settle(engine, me, &cands, *i);
                u32::try_from(*i).ok()
            }
            _ => None,
        }
    }

    /// A play weighed beside the same play with other targets or modes, and
    /// chosen as the policy would aim it, keeps the policy's aim: the
    /// question was answered on the full number of deals, and asking it
    /// again on fewer could turn the answer over by noise.
    fn settle(&mut self, engine: &Engine, me: PlayerId, cands: &[Cand], i: usize) {
        if self.cfg.skip & SKIP_VETO != 0 || !cands.iter().any(|c| matches!(c, Cand::Aim { option, .. } if *option == i)) {
            return;
        }
        let mut sim = engine.clone();
        if u32::try_from(i).ok().is_none_or(|k| sim.step(k).is_err()) {
            return;
        }
        if let StepResult::Decision(asked) = sim.current()
            && asked.player == me
        {
            let liked = self.policy_pick(sim.state(), asked) as usize;
            self.aim = asked.options.get(liked).cloned();
        }
    }

    /// Other answers than the policy's to the first question the option at
    /// `i` asks: up to three targets, modes, X or a kicker. The policy may
    /// aim a play badly, and the play is then turned down for its target:
    /// each of these is weighed as a play of its own.
    fn aims(&self, engine: &Engine, me: PlayerId, i: usize) -> Vec<Choice> {
        let mut sim = engine.clone();
        if u32::try_from(i).ok().is_none_or(|k| sim.step(k).is_err()) {
            return Vec::new();
        }
        let StepResult::Decision(asked) = sim.current() else { return Vec::new() };
        let kinds = matches!(asked.kind, DecisionKind::ChooseTarget { .. } | DecisionKind::ChooseMode { .. } | DecisionKind::ChooseX { .. } | DecisionKind::Kicker { .. });
        if asked.player != me || asked.options.len() < 2 || !kinds {
            return Vec::new();
        }
        let liked = self.policy_pick(sim.state(), asked) as usize;
        Self::inner_options(sim.state(), asked, liked).into_iter().skip(1).map(|k| asked.options[k].clone()).filter(|c| *c != Choice::Done).take(3).collect()
    }

    /// Which land to play, where the hand offers different ones and the
    /// policy means to play one now: each is tried. A play that
    /// gains from seeing the land enter (`sees_land`) is weighed beside the
    /// lands, and made first where that is clearly better than the best
    /// land; in a tie the land goes first, as the policy has it.
    fn land(&mut self, engine: &Engine, d: &Decision) -> Option<ChoiceId> {
        let state = engine.state();
        let me = d.player;
        let liked = self.policy_pick(state, d) as usize;
        if !matches!(d.options.get(liked), Some(Choice::PlayLand(_))) {
            return None;
        }
        let mut lands: Vec<(usize, f64, String)> = Vec::new();
        let mut first: Vec<(usize, String)> = Vec::new();
        let order = self.cfg.skip & SKIP_ORDER == 0 && !self.peeking && !(self.policy.hold_turn == state.turn_number && state.active_player == me);
        for (i, c) in d.options.iter().enumerate() {
            let name = c.describe(state);
            if matches!(c, Choice::PlayLand(_)) {
                if lands.iter().any(|(_, _, n)| *n == name) {
                    continue;
                }
                let s = self.policy.option_score(state, me, Timing::Main, c);
                lands.push((i, s, name));
            } else if order && sees_land(state, me, c) && !first.iter().any(|(_, n)| *n == name) {
                first.push((i, name));
            }
        }
        if lands.len() + first.len() < 2 {
            return None;
        }
        lands.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        lands.truncate(4);
        first.truncate(2);
        let top = lands[0].1;
        let mut cands: Vec<Cand> = lands.iter().map(|(i, _, _)| Cand::Option(*i)).collect();
        let mut prefer: Vec<f64> = lands.iter().map(|(_, s, _)| s - top).collect();
        for (i, _) in &first {
            cands.push(Cand::Option(*i));
            // Under the policy's land, over a land it likes less.
            prefer.push(-0.5);
        }
        let samples = self.cfg.samples.saturating_sub(1).max(2);
        let values = self.evaluate(engine, d, &cands, samples);
        let k = self.best(&values, &prefer);
        self.explain(state, d, if first.is_empty() { "which land" } else { "the land, or a play before it" }, &cands, &values, &prefer, k);
        match &cands[k] {
            Cand::Option(i) => u32::try_from(*i).ok(),
            _ => None,
        }
    }

    /// A play that may find this turn's land (`finds_cards`) comes before
    /// the land, when it is what the pilot would do next with the land
    /// played and what is already in play pays for it the same way. Only
    /// the order changes: whether to make the play at all is still asked
    /// with the land played, on a copy of the game. The cards the play
    /// then shows are there before the land drop is spent.
    ///
    /// The land stays first where it could matter while the play is on the
    /// stack: the opponent has blue mana open (`blue_open`), and the new
    /// land would be one of two or more left untapped to pay with
    /// ("counter target spell unless its controller pays").
    fn sooner(&mut self, engine: &Engine, d: &Decision, land: usize) -> Option<ChoiceId> {
        let state = engine.state();
        let me = d.player;
        let finds: Vec<usize> = (0..d.options.len()).filter(|i| finds_cards(state, &d.options[*i])).collect();
        if finds.is_empty() {
            return None;
        }
        // The land played on a copy, up to the pilot's next decision of
        // the main phase with nothing on the stack.
        let mut sim = engine.clone();
        sim.step(u32::try_from(land).ok()?).ok()?;
        let mut policy = self.fresh(self.policy.hold_turn);
        let mut steps = 0;
        let next = loop {
            let StepResult::Decision(n) = sim.current() else { return None };
            let n = n.clone();
            let s = sim.state();
            if s.turn_number != state.turn_number || s.step != state.step {
                return None;
            }
            let c = match n.kind {
                DecisionKind::PriorityAction if n.player == me && s.stack.is_empty() => break n,
                // A trigger of the land on the stack: it resolves.
                DecisionKind::PriorityAction => u32::try_from(n.options.iter().position(|c| *c == Choice::Pass)?).ok()?,
                // What the land asks as it enters, and a trigger's target.
                // Nothing here shows a hidden card.
                DecisionKind::YouMay { .. } | DecisionKind::ChooseOption { .. } | DecisionKind::ChooseMode { .. } | DecisionKind::ChooseTarget { .. } | DecisionKind::ChooseColor | DecisionKind::ChooseType
                    if n.player == me =>
                {
                    policy.choose(s, &n)
                }
                _ => return None,
            };
            steps += 1;
            if steps > 16 || sim.step(c).is_err() {
                return None;
            }
        };
        // The copy holds the real library: nothing may have left it or
        // come to hand, or the answer below would rest on a card not seen.
        let (was, is) = (state.player(me), sim.state().player(me));
        let them = PlayerId(1 - me.0);
        if sim.mid_decision()
            || is.library.len() != was.library.len()
            || is.hand.len() + 1 != was.hand.len()
            || is.hand.iter().any(|id| !was.hand.contains(id))
            || sim.state().player(them).library.len() != state.player(them).library.len()
            || sim.state().player(them).hand.len() != state.player(them).hand.len()
        {
            return None;
        }
        if !self.quiet && EXPLAIN.load(Ordering::Relaxed) {
            println!("      P{} asks what comes next with the land played ({}):", me.0 + 1, d.describe_option(land, state));
        }
        let held = self.policy.hold_turn;
        self.peeking = true;
        let pick = self.priority(&sim, &next);
        self.peeking = false;
        let hold = std::mem::replace(&mut self.policy.hold_turn, held);
        let chosen = pick.map_or_else(|| self.policy_pick(sim.state(), &next) as usize, |c| c as usize);
        // Whatever follows, the answer stands when the land is played.
        let plan = Plan { digest: state_digest(sim.state()), turn: state.turn_number, pick: pick.and_then(|c| Some((c, next.options.get(c as usize)?.clone()))), hold: if pick.is_some() { hold } else { held } };
        let mut first = self.first(engine, d, &sim, &next, chosen, &finds);
        // `chosen` may be the pick of a policy with nothing activated yet
        // this turn; the pilot's own may refuse it.
        if first.is_some_and(|now| !self.policy.allows(state, &d.options[now as usize])) {
            first = None;
        }
        if first.is_none() {
            self.planned = Some(plan);
            return None;
        }
        // "This play, then keep the mana open" keeps its second half: the
        // turn is held from here, as it would be with the land played.
        self.policy.hold_turn = plan.hold;
        if !self.quiet && EXPLAIN.load(Ordering::Relaxed) {
            println!("      P{}: what is in play pays for it the same way, so it comes before the land", me.0 + 1);
        }
        first
    }

    /// The play `chosen` at `next` (the decision after the land, in the
    /// copy `sim`), as an option of `d` (the decision with the land still
    /// in hand), if it is one of `finds` and may come first.
    fn first(&self, engine: &Engine, d: &Decision, sim: &Engine, next: &Decision, chosen: usize, finds: &[usize]) -> Option<ChoiceId> {
        let state = engine.state();
        let me = d.player;
        let want = next.options.get(chosen)?;
        let now = d.options.iter().position(|c| c == want)?;
        if !finds.contains(&now) {
            return None;
        }
        let before = self.paid(engine, now)?;
        let after = self.paid(sim, chosen)?;
        if before.tapped != after.tapped || before.life != after.life {
            return None;
        }
        let old: Vec<ObjId> = state.permanents_of(me).collect();
        let new_open = after.open.iter().any(|id| !old.contains(id));
        if new_open && after.open.len() >= 2 && blue_open(state, PlayerId(1 - me.0)) {
            return None;
        }
        u32::try_from(now).ok()
    }

    /// What making the play at option `i` of the decision `from` stands at
    /// costs its player, on a copy: the permanents it taps, the life it
    /// pays, and the lands left untapped with the play on the stack. The
    /// policy answers what the play asks on the way. None if the play
    /// can't be made or asks the other player something.
    fn paid(&self, from: &Engine, i: usize) -> Option<Paid> {
        let mut sim = from.clone();
        let (me, life) = match sim.current() {
            StepResult::Decision(d) => (d.player, sim.state().player(d.player).life),
            StepResult::Over(_) => return None,
        };
        let untapped = |state: &GameState| -> Vec<ObjId> { state.permanents_of(me).filter(|id| !state.objects[*id].tapped).collect() };
        let was = untapped(sim.state());
        sim.step(u32::try_from(i).ok()?).ok()?;
        let mut policy = self.fresh(self.policy.hold_turn);
        for _ in 0..24 {
            let StepResult::Decision(d) = sim.current() else { return None };
            if matches!(d.kind, DecisionKind::PriorityAction) {
                let state = sim.state();
                let still = untapped(state);
                let mut tapped: Vec<ObjId> = was.iter().copied().filter(|id| !still.contains(id)).collect();
                tapped.sort();
                let open = still.into_iter().filter(|id| state.characteristics(*id).is_some_and(|c| c.is_land())).collect();
                return Some(Paid { tapped, life: life - state.player(me).life, open });
            }
            if d.player != me {
                return None;
            }
            let d = d.clone();
            let c = policy.choose(sim.state(), &d);
            sim.step(c).ok()?;
        }
        None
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

    /// The next choice of a line that wins this turn, if there is one.
    ///
    /// The lookahead scores a play by where the rule policy takes the turn
    /// from there, so it finds a kill only when the policy plays it out: not
    /// two pumps on one attacker, a pump after blocks and burn after combat,
    /// or the mode that gives evasion. Here the pilot's own choices for the
    /// rest of the turn are searched outright on one deal of the hidden
    /// cards. The opponent blocks as the policy would and casts nothing: a
    /// win that only an answer in their hand stops is worth going for.
    fn kill_step(&mut self, engine: &Engine, d: &Decision) -> Option<ChoiceId> {
        let state = engine.state();
        let me = d.player;
        if !self.cfg.search || self.quiet || self.cfg.skip & SKIP_KILL != 0 || state.active_player != me {
            self.kill.clear();
            return None;
        }
        // A line found earlier in the turn is followed while it still
        // wins from here: the opponent may have blocked or answered in a
        // way the search did not expect, and the rest of the line is then
        // cards spent on nothing.
        if !self.kill.is_empty() {
            let (turn, seed) = self.kill_at;
            let mut sim = engine.clone();
            sim.determinize(me, seed);
            if turn == state.turn_number && self.kill_holds(sim, me, turn) {
                if let Some(i) = self.kill.pop_front().and_then(|next| d.options.iter().position(|c| *c == next)) {
                    return u32::try_from(i).ok();
                }
            }
            self.kill.clear();
        }
        let starts = matches!(d.kind, DecisionKind::PriorityAction | DecisionKind::DeclareAttackers);
        if !starts || engine.mid_decision() || !state.stack.is_empty() {
            return None;
        }
        // Not worth a search unless the board and hand could plausibly add
        // up to their life.
        let opp = state.opponent(me);
        let power: i32 = state.creatures_of(me).filter_map(|id| state.characteristics(id)).map(|c| c.power().max(0)).sum();
        let spells = state.player(me).hand.iter().filter(|id| state.def_of(**id).is_some_and(|def| !def.is_land())).count();
        if state.player(opp).life > 2 * power + 5 * i32::try_from(spells).unwrap_or(0) {
            return None;
        }
        let mut sim = engine.clone();
        let seed = self.next_seed();
        sim.determinize(me, seed);
        let mut line = Vec::new();
        let mut nodes = 0;
        if !self.kill_line(&sim, me, state.turn_number, &mut line, &mut nodes) || line.is_empty() {
            return None;
        }
        self.kill = line.into();
        self.kill_at = (state.turn_number, seed);
        let first = self.kill.pop_front()?;
        d.options.iter().position(|c| *c == first).and_then(|i| u32::try_from(i).ok())
    }

    /// What the search has the other player do: pass priority, and block
    /// and choose as the rule policy would.
    fn kill_foe(foe: &mut Policy, state: &GameState, d: &Decision) -> usize {
        match (d.kind, d.options.iter().position(|c| *c == Choice::Pass)) {
            (DecisionKind::PriorityAction, Some(pass)) => pass,
            _ => foe.choose(state, d) as usize,
        }
    }

    /// Whether the rest of the line found still wins from this position.
    fn kill_holds(&self, mut sim: Engine, me: PlayerId, turn: u32) -> bool {
        let mut foe = self.fresh(0);
        let mut rest = self.kill.iter();
        for _ in 0..KILL_NODES {
            let d = match sim.current() {
                StepResult::Over(GameResult::Win { winner }) => return *winner == me,
                StepResult::Over(_) => return false,
                StepResult::Decision(d) => d.clone(),
            };
            let state = sim.state();
            if state.turn_number != turn {
                return false;
            }
            let i = if d.options.len() == 1 {
                Some(0)
            } else if d.player != me {
                Some(Self::kill_foe(&mut foe, state, &d))
            } else {
                rest.next().and_then(|next| d.options.iter().position(|c| c == next))
            };
            if i.and_then(|i| u32::try_from(i).ok()).is_none_or(|k| sim.step(k).is_err()) {
                return false;
            }
        }
        false
    }

    /// Depth-first over the pilot's own choices this turn: whether some
    /// line wins the game before the turn ends, left in `line`.
    fn kill_line(&self, at: &Engine, me: PlayerId, turn: u32, line: &mut Vec<Choice>, nodes: &mut u32) -> bool {
        let mut sim = at.clone();
        let mut foe = self.fresh(0);
        let mut own = self.fresh(0);
        loop {
            let d = match sim.current() {
                StepResult::Over(GameResult::Win { winner }) => return *winner == me,
                StepResult::Over(_) => return false,
                StepResult::Decision(d) => d.clone(),
            };
            let state = sim.state();
            if state.turn_number != turn || matches!(state.step, antikythera_core::turn::Step::End | antikythera_core::turn::Step::Cleanup) {
                return false;
            }
            *nodes += 1;
            if *nodes > KILL_NODES {
                return false;
            }
            let pass = d.options.iter().position(|c| *c == Choice::Pass);
            // One answer, or several to try in turn.
            let mut tries: Vec<usize> = Vec::new();
            if d.options.len() == 1 {
                tries.push(0);
            } else if d.player != me {
                tries.push(Self::kill_foe(&mut foe, state, &d));
            } else {
                match d.kind {
                    DecisionKind::PriorityAction => {
                        for (i, c) in d.options.iter().enumerate() {
                            let mana = matches!(c, Choice::Activate { ability, .. } if matches!(state.pool.ability(*ability), AbilityDef::Activated(a) if a.is_mana_ability()));
                            if Some(i) != pass && !mana && line.len() < KILL_DEPTH {
                                tries.push(i);
                            }
                        }
                        tries.extend(pass);
                    }
                    // Everything attacks, and attacks the player.
                    DecisionKind::DeclareAttackers => {
                        let add = d.options.iter().position(|c| matches!(c, Choice::AddAttacker(_)));
                        let all = d.options.iter().enumerate().filter_map(|(i, c)| if let Choice::Attackers(set) = c { Some((set.len(), i)) } else { None }).max().map(|(_, i)| i);
                        tries.push(add.or(all).or_else(|| d.options.iter().position(|c| *c == Choice::Done)).unwrap_or(0));
                    }
                    DecisionKind::ChooseAttackTarget { .. } => {
                        tries.push(d.options.iter().position(|c| matches!(c, Choice::Target(Target::Player(_)))).unwrap_or(0));
                    }
                    DecisionKind::ChooseTarget { .. } | DecisionKind::ChooseMode { .. } | DecisionKind::ChooseX { .. } | DecisionKind::Kicker { .. } | DecisionKind::YouMay { .. } | DecisionKind::OptionalCost { .. } => {
                        let liked = own.choose(state, &d) as usize;
                        tries = Self::inner_options(state, &d, liked);
                    }
                    _ => tries.push(own.choose(state, &d) as usize),
                }
            }
            if let [only] = tries[..] {
                let recorded = d.player == me && d.options.len() > 1;
                if recorded {
                    line.push(d.options[only].clone());
                }
                if u32::try_from(only).ok().is_none_or(|k| sim.step(k).is_err()) {
                    return false;
                }
                continue;
            }
            for i in tries {
                let mut next = sim.clone();
                if u32::try_from(i).ok().is_none_or(|k| next.step(k).is_err()) {
                    continue;
                }
                let kept = line.len();
                line.push(d.options[i].clone());
                if self.kill_line(&next, me, turn, line, nodes) {
                    return true;
                }
                line.truncate(kept);
                if *nodes > KILL_NODES {
                    return false;
                }
            }
            return false;
        }
    }

    /// A decision inside an action (a target, a mode, a yes or no): try
    /// each option, or the likeliest few of many.
    fn inner(&mut self, engine: &Engine, d: &Decision) -> Option<ChoiceId> {
        let state = engine.state();
        let liked = self.policy_pick(state, d);
        let mut idx = Self::inner_options(state, d, liked as usize);
        // A target the policy rules out (a pump on the other side's
        // creature, a draw for the opponent) is not weighed: the deals are
        // too few to tell such a target from the right one, and the
        // evaluation can't see what the spell was for.
        if self.cfg.skip & SKIP_VETO == 0
            && let DecisionKind::ChooseTarget { spell, index } | DecisionKind::CopyTarget { spell, index } = d.kind
        {
            let scores = Policy::target_scores(state, d, spell, index);
            if scores[liked as usize] > VETO {
                idx.retain(|i| scores[*i] > VETO);
            }
        }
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
        self.policy.read_roles(engine.state());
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
        if let Some(c) = self.kill_step(engine, d) {
            self.aim = None;
            self.policy.note(d, c);
            return c;
        }
        // The target or mode a play was picked for.
        if let Some(answer) = self.aim.take()
            && d.kind != DecisionKind::PriorityAction
            && let Some(c) = d.options.iter().position(|c| *c == answer).and_then(|i| u32::try_from(i).ok())
        {
            self.policy.note(d, c);
            return c;
        }
        // The question asked with the land played (`sooner`) may have used
        // up the budget; its answer is still followed.
        let planned = self.planned.is_some() && d.kind == DecisionKind::PriorityAction;
        if self.cfg.search && (self.looks < self.cfg.budget || planned) {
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

    use antikythera_core::turn::Step;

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

    /// The default pilot's answer at the first decision of the position,
    /// with `skip` taken away from it.
    fn answer(setup: &str, skip: u16) -> (Skilled, Engine, String) {
        let engine = position(setup);
        let d = match engine.current() {
            StepResult::Decision(d) => d.clone(),
            other => panic!("no decision: {other:?}"),
        };
        let mut p = Skilled::new(7, Config { skip, ..Config::default() });
        p.quiet = true;
        let c = p.choose_in(&engine, &d);
        let said = d.describe_option(c as usize, engine.state());
        (p, engine, said)
    }

    /// Stock Up and an Island in hand on turn 5, with `mine` Islands in
    /// play and the opponent's two lands as given.
    fn stock_up(mine: u32, theirs: &str) -> String {
        format!("  battlefield A: {mine} \"Island\"\n  hand A: \"Stock Up\", \"Island\"\n  library A: 12 \"Island\"\n  battlefield B: 2 {theirs}\n  library B: 12 \"Forest\"\n  start turn 5 A precombat_main")
    }

    #[test]
    fn a_spell_that_may_find_the_land_comes_before_the_land() {
        // Three Islands pay for Stock Up, so its five cards are seen with
        // the land drop still to make.
        assert_eq!(answer(&stock_up(3, "\"Forest\" tapped"), 0).2, "cast Stock Up");
        // Without the order rule, as the policy has it: the land first.
        assert_eq!(answer(&stock_up(3, "\"Forest\" tapped"), SKIP_ORDER).2, "play Island");
        // With two Islands it can't be cast yet: the land first.
        assert_eq!(answer(&stock_up(2, "\"Forest\" tapped"), 0).2, "play Island");
        // A spell that finds nothing stays behind the land, though it is
        // what the pilot casts next and the same lands pay for it.
        let giant = stock_up(4, "\"Forest\" tapped").replace("\"Stock Up\"", "\"Wind Drake\"");
        let (p, _, said) = answer(&giant, 0);
        assert_eq!(said, "play Island");
        assert!(p.planned.is_none(), "nothing was asked");
        // With blue mana open across the table and enough of its own, the
        // new land could pay for "counter unless you pay": the land first.
        assert_eq!(answer(&stock_up(4, "\"Island\""), 0).2, "play Island");
        // Tapped Islands and untapped Forests counter nothing.
        assert_eq!(answer(&stock_up(4, "\"Island\" tapped"), 0).2, "cast Stock Up");
        assert_eq!(answer(&stock_up(4, "\"Forest\""), 0).2, "cast Stock Up");
        // A new land that would be the only one left untapped pays for
        // no such thing.
        assert_eq!(answer(&stock_up(3, "\"Island\""), 0).2, "cast Stock Up");
    }

    /// Where the land stays first, the pilot has already asked what comes
    /// after it. That answer is the one it gives when the game gets
    /// there: asking again would cast the spell more often than a pilot
    /// that asks once.
    #[test]
    fn what_comes_after_the_land_is_asked_once() {
        let (mut p, mut engine, said) = answer(&stock_up(4, "\"Island\""), 0);
        assert_eq!(said, "play Island");
        let plan = p.planned.as_ref().expect("an answer is kept");
        let (_, want) = plan.pick.clone().expect("a play, not a pass by the policy");
        assert_eq!(want.describe(engine.state()), "cast Stock Up");
        let looks = p.looks;
        let land = match engine.current() {
            StepResult::Decision(d) => d.options.iter().position(|c| matches!(c, Choice::PlayLand(_))).expect("a land to play"),
            other => panic!("no decision: {other:?}"),
        };
        engine.step(u32::try_from(land).unwrap()).expect("a legal choice");
        let d = match engine.current() {
            StepResult::Decision(d) => d.clone(),
            other => panic!("no decision: {other:?}"),
        };
        let c = p.choose_in(&engine, &d);
        assert_eq!(d.describe_option(c as usize, engine.state()), "cast Stock Up");
        assert_eq!(p.looks, looks, "no second lookahead");
        assert!(p.planned.is_none());
        // The answer stands when asking it used up the budget, and nothing
        // more is looked at after it.
        let (mut p, mut engine, _) = answer(&stock_up(4, "\"Island\""), 0);
        p.cfg.budget = p.looks;
        engine.step(u32::try_from(land).unwrap()).expect("a legal choice");
        let d = match engine.current() {
            StepResult::Decision(d) => d.clone(),
            other => panic!("no decision: {other:?}"),
        };
        let c = p.choose_in(&engine, &d);
        assert_eq!(d.describe_option(c as usize, engine.state()), "cast Stock Up");
        assert!(p.planned.is_none() && p.looks == p.cfg.budget);
        // An answer for another state is dropped, and the pilot looks again.
        let (mut p, mut engine, _) = answer(&stock_up(4, "\"Island\""), 0);
        p.planned.as_mut().expect("an answer is kept").digest ^= 1;
        let looks = p.looks;
        engine.step(u32::try_from(land).unwrap()).expect("a legal choice");
        let d = match engine.current() {
            StepResult::Decision(d) => d.clone(),
            other => panic!("no decision: {other:?}"),
        };
        p.choose_in(&engine, &d);
        assert!(p.planned.is_none());
        assert!(p.looks > looks, "a lookahead of its own");
    }

    /// The pilot's plays over its main phase from the position, with
    /// `skip` taken away from it, and whether it ends the phase holding
    /// its mana.
    fn main_phase(setup: &str, skip: u16) -> (Vec<String>, bool) {
        let mut engine = position(setup);
        let turn = engine.state().turn_number;
        let mut p = Skilled::new(7, Config { skip, ..Config::default() });
        p.quiet = true;
        let mut other = Policy::fresh(0);
        let mut said = Vec::new();
        for _ in 0..60 {
            let d = match engine.current() {
                StepResult::Decision(d) => d.clone(),
                _ => break,
            };
            if engine.state().step != Step::PrecombatMain || engine.state().turn_number != turn {
                break;
            }
            let c = if d.player == A { p.choose_in(&engine, &d) } else { other.choose(engine.state(), &d) };
            if d.player == A && d.kind == DecisionKind::PriorityAction && d.options[c as usize] != Choice::Pass {
                said.push(d.describe_option(c as usize, engine.state()));
            }
            engine.step(c).expect("a legal choice");
        }
        (said, p.policy.hold_turn == turn)
    }

    /// "This play, then keep the mana open" is one answer. When the play
    /// moves before the land, the turn is still held after it: the land
    /// is played and nothing else is cast.
    #[test]
    fn a_play_moved_before_the_land_keeps_the_mana_open_after_it() {
        // A counterspell to hold, and a second draw spell the rules would
        // cast with the mana left.
        let setup = "  battlefield A: 6 \"Island\"\n  hand A: \"Stock Up\", \"Island\", \"Cancel\", \"Divination\"\n  library A: 4 \"Island\", 4 \"Cancel\", 4 \"Divination\"\n  battlefield B: 5 \"Mountain\" tapped\n  hand B: 4 \"Hill Giant\"\n  library B: 6 \"Mountain\", 6 \"Hill Giant\"\n  start turn 9 A precombat_main";
        // As before the order rule: the land, Stock Up, and the rest held.
        let (plays, held) = main_phase(setup, SKIP_ORDER);
        assert_eq!(plays, ["play Island", "cast Stock Up"]);
        assert!(held);
        // With it: Stock Up first, and the turn is held from that answer
        // on, not from a second look after the land.
        let (p, engine, said) = answer(setup, 0);
        assert_eq!(said, "cast Stock Up");
        assert_eq!(p.policy.hold_turn, engine.state().turn_number);
        let (plays, held) = main_phase(setup, 0);
        assert_eq!(plays.first().map(String::as_str), Some("cast Stock Up"));
        assert!(plays.len() == 2 && plays[1].starts_with("play "), "{plays:?}");
        assert!(held);
    }

    #[test]
    fn plays_that_gain_from_the_land_entering_are_told_apart() {
        let options = |battlefield: &str| -> (Vec<String>, Vec<String>, bool) {
            let engine = position(&format!("  battlefield A: 3 \"Forest\", \"Lumbering Worldwagon\", {battlefield}\n  hand A: \"Mightform Harmonizer\", \"Stock Up\", \"Forest\"\n  library A: 12 \"Forest\"\n  library B: 12 \"Forest\"\n  start turn 5 A precombat_main"));
            let d = match engine.current() {
                StepResult::Decision(d) => d.clone(),
                other => panic!("no decision: {other:?}"),
            };
            let state = engine.state();
            let said = |keep: &dyn Fn(&Choice) -> bool| -> Vec<String> { d.options.iter().filter(|c| keep(c)).map(|c| c.describe(state).chars().take(44).collect()).collect() };
            let crew = |c: &Choice| matches!(c, Choice::Activate { ability, .. } if matches!(state.pool.ability(*ability), AbilityDef::Activated(a) if a.cost.crew > 0));
            (said(&|c| sees_land(state, A, c)), said(&|c| finds_cards(state, c)), d.options.iter().any(crew))
        };
        // Three Forests pay Harmonizer's warp cost and not its full cost.
        // With no landfall permanent in play, a crew gains nothing from
        // coming before the land. No blue mana: Stock Up is not on offer.
        let (sees, finds, crew) = options("2 \"Grizzly Bears\"");
        assert_eq!(sees, vec!["cast Mightform Harmonizer for its warp cost".to_string()]);
        assert!(crew, "the Worldwagon can be crewed");
        assert!(finds.is_empty(), "{finds:?}");
        // With a Harmonizer in play, the Worldwagon it crews is a creature
        // for the land's trigger only if the crew comes first.
        let (sees, _, crew) = options("\"Mightform Harmonizer\"");
        assert!(crew);
        assert_eq!(sees.len(), 2, "{sees:?}");
        assert!(sees.iter().any(|s| s.starts_with("activate Lumbering Worldwagon")), "{sees:?}");
    }

    /// The rule changes the order and nothing else, so it asks that the
    /// spell is paid for the same way before the land as after it.
    #[test]
    fn the_land_goes_first_where_it_would_help_pay() {
        let board = |lands: &str, land: &str| format!("  battlefield A: {lands}\n  hand A: \"Stock Up\", \"{land}\"\n  library A: 12 \"Island\"\n  battlefield B: 2 \"Forest\" tapped\n  library B: 12 \"Forest\"\n  start turn 5 A precombat_main");
        // With the Island played it pays the blue, and Steam Vents stays
        // open for either colour. Before the Island, Steam Vents pays it.
        let (p, engine, said) = answer(&board("\"Steam Vents\", \"Mountain\", \"Mountain\"", "Island"), 0);
        assert_eq!(said, "play Island");
        let next = p.planned.as_ref().and_then(|plan| plan.pick.as_ref()).map(|(_, c)| c.describe(engine.state()));
        assert_eq!(next.as_deref(), Some("cast Stock Up"));
        // An Island in play pays the blue either way: Stock Up first.
        assert_eq!(answer(&board("\"Island\", \"Mountain\", \"Mountain\", \"Mountain\"", "Steam Vents"), 0).2, "cast Stock Up");
        // A land that asks something as it enters is no obstacle.
        assert_eq!(answer(&board("\"Island\", \"Island\", \"Island\"", "Multiversal Passage"), 0).2, "cast Stock Up");
    }

    /// The copy the pilot asks on holds the real library. A land that
    /// shows a card as it enters (surveil 1) would show the real one, so
    /// the pilot asks nothing there and plays as it did before.
    #[test]
    fn no_question_is_asked_past_a_card_the_land_would_show() {
        let (p, _, said) = answer("  battlefield A: 3 \"Island\"\n  hand A: \"Stock Up\", \"Undercity Sewers\"\n  library A: 12 \"Island\"\n  battlefield B: 2 \"Forest\" tapped\n  library B: 12 \"Forest\"\n  start turn 5 A precombat_main", 0);
        assert_eq!(said, "play Undercity Sewers");
        assert!(p.planned.is_none());
        assert_eq!(p.looks, 0, "one land, and nothing weighed beside it");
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

    /// A spell is weighed with other targets and modes than the policy's,
    /// each as a play of its own.
    #[test]
    fn a_spell_is_weighed_with_each_of_its_targets() {
        let setup = "  battlefield A: 2 \"Swamp\", \"Mountain\"\n  battlefield B: \"Colossal Dreadmaw\", \"Serra Angel\", \"Craw Wurm\"\n  hand A: \"Murder\"\n  start turn 1 A precombat_main";
        let engine = position(setup);
        let d = match engine.current() {
            StepResult::Decision(d) => d.clone(),
            other => panic!("no decision: {other:?}"),
        };
        let aims = |skip: u16| {
            SEEN.with(|s| s.borrow_mut().clear());
            Skilled::new(7, Config { skip, ..Config::default() }).priority(&engine, &d);
            SEEN.with(|s| s.borrow().iter().filter_map(|c| if let Cand::Aim { answer, .. } = c { Some(answer.describe(engine.state())) } else { None }).collect::<std::collections::BTreeSet<_>>())
        };
        // Murder at one of the three is the policy's play; the other two
        // are plays beside it. Never at a creature of its own.
        let got = aims(0);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(aims(SKIP_AIMS).is_empty());
        // Each can be carried out: the creature named dies.
        for answer in ["Colossal Dreadmaw", "Serra Angel", "Craw Wurm"] {
            let id = engine.state().permanents_of(PlayerId(1)).find(|id| engine.state().name_of(*id) == answer).expect("in play");
            let option = d.options.iter().position(|c| matches!(c, Choice::Cast(_))).expect("castable");
            let mut sim = engine.clone();
            assert!(Skilled::apply(&mut sim, &d, A, &Cand::Aim { option, answer: Choice::Target(Target::Object(id)), hold: false }));
            for _ in 0..10 {
                let StepResult::Decision(q) = sim.current() else { break };
                if sim.state().stack.is_empty() && !matches!(q.kind, DecisionKind::ChooseTarget { .. }) && sim.state().player(A).hand.is_empty() {
                    break;
                }
                let pass = q.options.iter().position(|c| *c == Choice::Pass).unwrap_or(0);
                sim.step(u32::try_from(pass).expect("small")).expect("legal");
            }
            assert!(!sim.state().permanents_of(PlayerId(1)).any(|x| x == id), "{answer} survived");
        }
    }
}
