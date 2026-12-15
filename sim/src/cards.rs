//! Card choices by the strategic model.
//!
//! The rule policy picks a card by its cost and the lands in play
//! (`Policy::want`), whatever is on the battlefield. Here a card is worth
//! what it does to the chance of winning, as the strategic model reads
//! the position with the card in the hand it would join, or gone from the
//! hand it would leave. So a sweeper is worth more against three
//! creatures than against none, and removal more with something to kill.
//!
//! Each function answers `None` when the offer is not one it reads (the
//! rules then choose). Both players inside a lookahead choose the same
//! way, each from its own hand as that lookahead dealt it.
//!
//! The other player's hand is not read. In the copy of the position that
//! the model looks at, their hand is put back with their library, all but
//! the cards an effect is showing the pilot: it knows what they have
//! left, as the lookahead does, and not where it is.

use antikythera_core::decision::{Choice, ChoiceId, Decision, DecisionKind};
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::{GameState, Target, Zone};

use crate::strat::Model;

/// A copy of the position to move cards about in, with no more of the
/// other player's hand in it than the pilot is shown.
struct Seen<'a> {
    m: &'a Model,
    s: GameState,
    me: PlayerId,
}

impl<'a> Seen<'a> {
    /// `shown` are cards of the other player's hand on offer to the pilot.
    fn new(m: &'a Model, state: &GameState, me: PlayerId, shown: &[ObjId]) -> Self {
        let mut s = state.clone();
        let them = s.player_mut(state.opponent(me));
        let (stay, back): (Vec<ObjId>, Vec<ObjId>) = them.hand.iter().partition(|id| shown.contains(id));
        them.hand = stay;
        them.library.extend(back);
        Seen { m, s, me }
    }

    /// The pilot's chance of winning as the model reads the copy.
    fn chance(&self) -> f64 {
        self.m.win_probability(&self.s, self.me)
    }

    /// The pilot's chance with `card` in `p`'s hand as well, and with
    /// `binned` in `p`'s graveyard.
    fn with(&mut self, p: PlayerId, card: ObjId, binned: Option<ObjId>) -> f64 {
        self.s.player_mut(p).hand.push(card);
        if let Some(b) = binned {
            self.s.player_mut(p).graveyard.push(b);
        }
        let v = self.chance();
        if binned.is_some() {
            self.s.player_mut(p).graveyard.pop();
        }
        self.s.player_mut(p).hand.pop();
        v
    }

    /// The pilot's chance with `card` gone from `p`'s hand, to the
    /// graveyard when `binned`.
    fn without(&mut self, p: PlayerId, card: ObjId, binned: bool) -> f64 {
        let Some(i) = self.s.player(p).hand.iter().position(|c| *c == card) else { return self.chance() };
        self.s.player_mut(p).hand.remove(i);
        if binned {
            self.s.player_mut(p).graveyard.push(card);
        }
        let v = self.chance();
        if binned {
            self.s.player_mut(p).graveyard.pop();
        }
        self.s.player_mut(p).hand.insert(i, card);
        v
    }
}

fn best(scores: &[(usize, f64)]) -> Option<ChoiceId> {
    let mut top: Option<(usize, f64)> = None;
    for (i, v) in scores {
        if top.is_none_or(|(_, t)| *v > t) {
            top = Some((*i, *v));
        }
    }
    top.and_then(|(i, _)| ChoiceId::try_from(i).ok())
}

/// Cards on offer with their option numbers: of one owner, and all in a
/// hand or all outside one.
struct Offer {
    cards: Vec<(usize, ObjId)>,
    owner: PlayerId,
    in_hand: bool,
}

impl Offer {
    /// The cards that are another player's: what the pilot is shown of
    /// that player's hand.
    fn shown(&self, me: PlayerId) -> Vec<ObjId> {
        if self.owner == me { Vec::new() } else { self.cards.iter().map(|(_, id)| *id).collect() }
    }
}

/// The offer a decision makes, when every option is a card or `Done`.
fn offer(state: &GameState, d: &Decision) -> Option<Offer> {
    let mut cards = Vec::new();
    for (i, c) in d.options.iter().enumerate() {
        match c {
            Choice::Discard { card, .. } => cards.push((i, *card)),
            Choice::Done => {}
            _ => return None,
        }
    }
    let place = |id: ObjId| state.objects.get(id).map(|o| (o.owner, o.zone == Zone::Hand));
    let (owner, in_hand) = place(cards.first()?.1)?;
    cards.iter().all(|(_, id)| place(*id) == Some((owner, in_hand))).then_some(Offer { cards, owner, in_hand })
}

/// A card to discard: the pilot's own that its hand misses least, or
/// from a hand it was shown (Duress) the card that hand misses most.
pub fn discard(m: &Model, state: &GameState, d: &Decision) -> Option<ChoiceId> {
    let o = offer(state, d)?;
    if !o.in_hand {
        return None;
    }
    let mut seen = Seen::new(m, state, d.player, &o.shown(d.player));
    best(&o.cards.iter().map(|(i, id)| (*i, seen.without(o.owner, *id, true))).collect::<Vec<_>>())
}

/// A card for an effect to act on: from the pilot's hand the one to give
/// up, from another hand the one to take, from the pilot's other cards
/// (the top of its library for Stock Up) the one to have.
pub fn choose_card(m: &Model, state: &GameState, d: &Decision) -> Option<ChoiceId> {
    let me = d.player;
    let o = offer(state, d)?;
    let mut seen = Seen::new(m, state, me, &o.shown(me));
    let scores: Vec<(usize, f64)> = match (o.owner == me, o.in_hand) {
        (true, false) => o.cards.iter().map(|(i, id)| (*i, seen.with(me, *id, None))).collect(),
        (true, true) => o.cards.iter().map(|(i, id)| (*i, seen.without(me, *id, false))).collect(),
        (false, true) => o.cards.iter().map(|(i, id)| (*i, seen.without(o.owner, *id, true))).collect(),
        (false, false) => return None,
    };
    best(&scores)
}

/// A card found in the library for the hand (Stock Up's two of the top
/// five), as its option number and whether it is a land. `None` unless
/// the effect on the stack puts what it finds into the hand and nowhere
/// else.
pub fn search(m: &Model, state: &GameState, d: &Decision) -> Option<(ChoiceId, bool)> {
    let me = d.player;
    let text = state.stack.last().and_then(|id| state.def_of(*id))?.oracle_text.to_lowercase();
    if !text.contains("into your hand") || text.contains("onto the battlefield") || text.contains("into your graveyard") {
        return None;
    }
    let mut seen = Seen::new(m, state, me, &[]);
    let mut scores = Vec::new();
    for (i, c) in d.options.iter().enumerate() {
        if let Choice::Target(Target::Object(id)) = c {
            if state.objects.get(*id).is_none_or(|o| o.owner != me) {
                return None;
            }
            scores.push((i, seen.with(me, *id, None)));
        }
    }
    let pick = best(&scores)?;
    let land = match &d.options[pick as usize] {
        Choice::Target(Target::Object(id)) => state.def_of(*id).is_some_and(antikythera_core::card::CardDef::is_land),
        _ => false,
    };
    Some((pick, land))
}

/// Which cards on top of the library go away. A card stays when the
/// chance of winning with it drawn is at least the average chance over
/// the other cards of the library. The average is of chances, so a
/// pilot far behind sends away a card that changes nothing for the few
/// cards that would (it plays to its outs), and one far ahead keeps the
/// sure thing. For surveil the average is taken with the card in the
/// graveyard, so a card the graveyard can use goes there.
pub fn scry(m: &Model, state: &GameState, d: &Decision) -> Option<ChoiceId> {
    let me = d.player;
    let surveil = matches!(d.kind, DecisionKind::Surveil { .. });
    let all: Vec<ObjId> = d
        .options
        .iter()
        .filter_map(|c| match c {
            Choice::ScryBottom(v) | Choice::SurveilGraveyard(v) => Some(v),
            _ => None,
        })
        .max_by_key(|v| v.len())
        .cloned()?;
    if all.iter().any(|id| state.objects.get(*id).is_none_or(|o| o.owner != me)) {
        return None;
    }
    // The other cards of the library, one of each with its count.
    let mut rest: Vec<(ObjId, u32)> = Vec::new();
    for id in &state.player(me).library {
        if all.contains(id) {
            continue;
        }
        let Some(o) = state.objects.get(*id) else { continue };
        match rest.iter_mut().find(|(r, _)| state.objects[*r].def == o.def) {
            Some((_, n)) => *n += 1,
            None => rest.push((*id, 1)),
        }
    }
    let total: u32 = rest.iter().map(|(_, n)| n).sum();
    if total == 0 {
        return None;
    }
    let mut seen = Seen::new(m, state, me, &[]);
    let average = |seen: &mut Seen, binned: Option<ObjId>| rest.iter().map(|(id, n)| f64::from(*n) * seen.with(me, *id, binned)).sum::<f64>() / f64::from(total);
    let plain = average(&mut seen, None);
    let away: Vec<ObjId> = all
        .iter()
        .copied()
        .filter(|id| {
            let other = if surveil { average(&mut seen, Some(*id)) } else { plain };
            seen.with(me, *id, None) < other
        })
        .collect();
    d.options
        .iter()
        .position(|c| matches!(c, Choice::ScryBottom(v) | Choice::SurveilGraveyard(v) if v.len() == away.len() && v.iter().all(|x| away.contains(x))))
        .and_then(|i| ChoiceId::try_from(i).ok())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use antikythera_core::engine::Engine;

    use super::*;
    use crate::strat;

    const A: PlayerId = PlayerId(0);
    const B: PlayerId = PlayerId(1);

    fn position(setup: &str) -> Engine {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let text = format!("scenario \"s\" {{\n{setup}\n  run_to turn 1\n}}\n");
        let sc = antikythera_scenario::parse(&text).expect("parses");
        antikythera_scenario::start_engine(&pool, &sc[0]).expect("engine starts")
    }

    /// A model that knows a few things: a sweeper is good against more
    /// creatures, removal with something to kill, a card over no card.
    fn model() -> Model {
        let weight = |name: &str| match name {
            "my sweeper against their extra creatures" => 2.0,
            "their sweeper against my extra creatures" => -2.0,
            "my removal with a target" => 1.0,
            "their removal with a target" => -1.0,
            "my removal without a target" => -0.5,
            "their removal without a target" => 0.5,
            "my spells in hand" => 0.4,
            "their spells in hand" => -0.4,
            "my lands in hand" => 0.3,
            "their lands in hand" => -0.3,
            _ => 0.0,
        };
        let text: String = std::iter::once(format!("{}\n", strat::HEADER)).chain(strat::NAMES.iter().map(|n| format!("{n}\t{}\n", weight(n)))).collect();
        Model::parse(&text).expect("reads")
    }

    fn card(state: &GameState, ids: &[ObjId], name: &str) -> ObjId {
        *ids.iter().find(|id| state.name_of(**id) == name).unwrap_or_else(|| panic!("no {name}"))
    }

    fn offer_of(state: &GameState, player: PlayerId, kind: DecisionKind, ids: &[ObjId]) -> Decision {
        Decision { player, kind, options: ids.iter().map(|id| Choice::Discard { card: *id, def: state.objects[*id].def }).collect(), labels: Vec::new() }
    }

    fn picked<'a>(state: &'a GameState, d: &Decision, c: Option<ChoiceId>) -> &'a str {
        match &d.options[c.expect("the model chooses") as usize] {
            Choice::Discard { card, .. } => state.name_of(*card),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_sweeper_is_taken_from_a_hand_that_would_use_it() {
        // Opportunity costs more, which is all the rules look at.
        let e = position(
            "  battlefield A: 3 \"Grizzly Bears\", 2 \"Swamp\"\n  battlefield B: 4 \"Plains\", 2 \"Island\"\n  hand B: \"Day of Judgment\", \"Opportunity\"\n  start turn 9 A precombat_main",
        );
        let state = e.state();
        let d = offer_of(state, A, DecisionKind::Discard, &state.player(B).hand);
        assert_eq!(picked(state, &d, discard(&model(), state, &d)), "Day of Judgment");
        // With no creatures to lose, either card is one card.
        let e = position("  battlefield A: 2 \"Swamp\"\n  battlefield B: 4 \"Plains\", 2 \"Island\"\n  hand B: \"Opportunity\", \"Day of Judgment\"\n  start turn 9 A precombat_main");
        let state = e.state();
        let d = offer_of(state, A, DecisionKind::Discard, &state.player(B).hand);
        assert_eq!(picked(state, &d, discard(&model(), state, &d)), state.name_of(state.player(B).hand[0]));
    }

    #[test]
    fn a_discard_keeps_the_removal_that_has_a_target() {
        let e = position(
            "  battlefield A: 4 \"Swamp\"\n  hand A: \"Murder\", \"Divination\"\n  battlefield B: \"Colossal Dreadmaw\", 6 \"Forest\"\n  start turn 9 A precombat_main",
        );
        let state = e.state();
        let d = offer_of(state, A, DecisionKind::Discard, &state.player(A).hand);
        assert_eq!(picked(state, &d, discard(&model(), state, &d)), "Divination");
    }

    #[test]
    fn the_card_for_the_hand_is_the_one_the_board_asks_for() {
        let e = position(
            "  battlefield A: 5 \"Plains\"\n  library A: \"Jeskai Revelation\", \"Day of Judgment\", \"Plains\", 20 \"Island\"\n  battlefield B: 4 \"Grizzly Bears\", 4 \"Forest\"\n  start turn 9 A precombat_main",
        );
        let state = e.state();
        let lib = &state.player(A).library;
        let three = [card(state, lib, "Jeskai Revelation"), card(state, lib, "Day of Judgment"), card(state, lib, "Plains")];
        let d = offer_of(state, A, DecisionKind::ChooseCard, &three);
        assert_eq!(picked(state, &d, choose_card(&model(), state, &d)), "Day of Judgment");
        // Cards of two owners, or some in a hand and some not, are not read.
        let mixed = [three[0], card(state, &state.permanents_of(B).collect::<Vec<_>>(), "Forest")];
        assert!(choose_card(&model(), state, &offer_of(state, A, DecisionKind::ChooseCard, &mixed)).is_none());
    }

    /// What the other player holds does not move a choice: the model's
    /// copy of the position has their hand back in their library.
    #[test]
    fn the_other_hand_is_not_read() {
        // Every input has a weight, so one that read their hand would show.
        let text: String = std::iter::once(format!("{}\n", strat::HEADER)).chain(strat::NAMES.iter().enumerate().map(|(i, n)| format!("{n}\t{}\n", 0.1 * ((i % 7) as f32 - 3.0)))).collect();
        let m = Model::parse(&text).expect("reads");
        let gains = |hand: &str, library: &str| {
            let e = position(&format!(
                "  battlefield A: 5 \"Plains\", 3 \"Grizzly Bears\"\n  hand A: \"Murder\"\n  library A: \"Day of Judgment\", \"Divination\", 20 \"Plains\"\n  battlefield B: 2 \"Grizzly Bears\", 6 \"Island\"\n  hand B: {hand}\n  library B: {library}, 20 \"Island\"\n  start turn 9 A precombat_main"
            ));
            let state = e.state();
            let mut seen = Seen::new(&m, state, A, &[]);
            assert!(seen.s.player(B).hand.is_empty());
            assert_eq!(seen.s.player(B).library.len(), state.player(B).library.len() + state.player(B).hand.len());
            let base = seen.chance();
            let lib = &state.player(A).library;
            [seen.with(A, card(state, lib, "Day of Judgment"), None) - base, seen.with(A, card(state, lib, "Divination"), None) - base, seen.without(A, state.player(A).hand[0], true) - base]
        };
        let a = gains("\"Day of Judgment\", \"Cancel\", \"Colossal Dreadmaw\"", "\"Opportunity\", \"Island\", \"Murder\"");
        let b = gains("\"Opportunity\", \"Island\", \"Murder\"", "\"Day of Judgment\", \"Cancel\", \"Colossal Dreadmaw\"");
        for (x, y) in a.iter().zip(&b) {
            assert!((x - y).abs() < 1e-9, "{a:?} against {b:?}");
        }
        assert!(a.iter().all(|x| x.abs() > 1e-3), "{a:?}");
        // A hand the pilot is shown stays, and only what it is shown of it.
        let e = position("  battlefield A: 2 \"Swamp\"\n  hand B: \"Cancel\", \"Opportunity\", \"Island\"\n  library B: 20 \"Island\"\n  start turn 9 A precombat_main");
        let state = e.state();
        let two = [card(state, &state.player(B).hand, "Cancel"), card(state, &state.player(B).hand, "Opportunity")];
        let seen = Seen::new(&m, state, A, &two);
        assert_eq!(seen.s.player(B).hand.len(), 2);
        assert!(seen.s.player(B).hand.iter().all(|id| two.contains(id)));
    }

    #[test]
    fn scry_sends_away_removal_that_kills_nothing_here() {
        let top = |creature: &str, kind: DecisionKind| {
            let e = position(&format!(
                "  battlefield A: 6 \"Mountain\"\n  library A: \"Shock\", 12 \"Mountain\", 4 \"Divination\"\n  battlefield B: \"{creature}\", 6 \"Forest\"\n  start turn 9 A precombat_main"
            ));
            let state = e.state();
            let shock = card(state, &state.player(A).library, "Shock");
            let surveil = matches!(kind, DecisionKind::Surveil { .. });
            let away = |v: Vec<ObjId>| if surveil { Choice::SurveilGraveyard(v) } else { Choice::ScryBottom(v) };
            let d = Decision { player: A, kind, options: vec![away(Vec::new()), away(vec![shock])], labels: Vec::new() };
            scry(&model(), state, &d).expect("the model chooses")
        };
        // Shock kills the Bears and stays; it does nothing to the Dreadmaw
        // and an average card of this library (a land) is better.
        assert_eq!(top("Grizzly Bears", DecisionKind::Scry { count: 1 }), 0);
        assert_eq!(top("Colossal Dreadmaw", DecisionKind::Scry { count: 1 }), 1);
        assert_eq!(top("Colossal Dreadmaw", DecisionKind::Surveil { count: 1 }), 1);
    }
}
