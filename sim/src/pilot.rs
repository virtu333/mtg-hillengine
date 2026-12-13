//! Pilots: who makes the in-game decisions.
//!
//! Level 1 of the spec's ladder. `pilot` is Antikythera's one-ply greedy
//! agent with two things it lacks: a mulligan rule and a choice of what
//! to put on the bottom after a London mulligan. `pilot-aggro` also
//! races: it attacks with everything when its clock beats the
//! opponent's. The stock agents (`greedy`, `random`, `mcts:N`) stay
//! available so a finding can be checked across pilots.
//!
//! Match decisions (best of three): the loser of a game chooses to play,
//! and nobody sideboards yet, since no guide is wired in. Post-board
//! games are main-deck games.

use antikythera_agents::{Agent, GreedyAgent};
use antikythera_core::decision::{Choice, ChoiceId, Decision, DecisionKind};
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::GameState;

/// The pilot names a study accepts.
pub const NAMES: &str = "pilot, pilot-aggro, greedy, random, mcts:N";

/// A fresh pilot for one game. `None` for an unknown name.
pub fn by_name(name: &str, seed: u64) -> Option<Box<dyn Agent>> {
    match name {
        "pilot" => Some(Box::new(Pilot::new(Style::Midrange))),
        "pilot-aggro" => Some(Box::new(Pilot::new(Style::Aggro))),
        other => antikythera_agents::by_name(other, seed).map(|a| a as Box<dyn Agent>),
    }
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
