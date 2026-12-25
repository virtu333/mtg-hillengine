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
//! rules then choose), and none of them stops early where an effect says
//! "up to", as the rules don't. Both players inside a lookahead choose
//! the same way, each from its own hand as that lookahead dealt it.
//!
//! The other player's hand is not read. In the copy of the position that
//! the model looks at, the cards of their hand that no effect is showing
//! the pilot are dealt afresh from their hand and library together: as
//! many cards as they hold, picked by the count of each card left and
//! nothing else. It is one deal, where a lookahead tries four.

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

/// Where a card was before it was moved.
enum Was {
    Library(usize),
    Graveyard(usize),
    Elsewhere,
}

impl<'a> Seen<'a> {
    /// `shown` are cards of the other player's hand on offer to the pilot.
    fn new(m: &'a Model, state: &GameState, me: PlayerId, shown: &[ObjId]) -> Self {
        let mut s = state.clone();
        let op = state.opponent(me);
        let them = s.player_mut(op);
        let (stay, back): (Vec<ObjId>, Vec<ObjId>) = them.hand.iter().partition(|id| shown.contains(id));
        let held = back.len();
        // Their unseen cards in an order that says nothing of where each
        // one is: by card, copies of one card being alike.
        let mut pool: Vec<ObjId> = back.into_iter().chain(them.library.iter().copied()).collect();
        pool.sort_by_key(|id| (state.objects.get(*id).map_or(u32::MAX, |o| o.def.0), *id));
        // Then shuffled by what both players can count.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64 ^ (u64::from(state.turn_number) << 32) ^ ((pool.len() as u64) << 8) ^ held as u64;
        let mut next = || {
            seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        for i in (1..pool.len()).rev() {
            pool.swap(i, (next() % (i as u64 + 1)) as usize);
        }
        let library = pool.split_off(held.min(pool.len()));
        them.hand = stay;
        them.hand.extend(pool);
        them.library = library;
        Seen { m, s, me }
    }

    /// Take `card` out of `p`'s library or graveyard for a while.
    fn lift(&mut self, p: PlayerId, card: ObjId) -> Was {
        let player = self.s.player_mut(p);
        if let Some(i) = player.library.iter().position(|c| *c == card) {
            player.library.remove(i);
            Was::Library(i)
        } else if let Some(i) = player.graveyard.iter().position(|c| *c == card) {
            player.graveyard.remove(i);
            Was::Graveyard(i)
        } else {
            Was::Elsewhere
        }
    }

    fn put_back(&mut self, p: PlayerId, card: ObjId, was: &Was) {
        let player = self.s.player_mut(p);
        match was {
            Was::Library(i) => player.library.insert(*i, card),
            Was::Graveyard(i) => player.graveyard.insert(*i, card),
            Was::Elsewhere => {}
        }
    }

    /// The pilot's chance of winning as the model reads the copy.
    fn chance(&self) -> f64 {
        self.m.win_probability(&self.s, self.me)
    }

    /// The pilot's chance with `card` moved to `p`'s hand from where it
    /// is, and with `binned` moved to `p`'s graveyard.
    fn with(&mut self, p: PlayerId, card: ObjId, binned: Option<ObjId>) -> f64 {
        let from = self.lift(p, card);
        self.s.player_mut(p).hand.push(card);
        let bin = binned.map(|b| {
            let was = self.lift(p, b);
            self.s.player_mut(p).graveyard.push(b);
            (b, was)
        });
        let v = self.chance();
        if let Some((b, was)) = bin {
            self.s.player_mut(p).graveyard.pop();
            self.put_back(p, b, &was);
        }
        self.s.player_mut(p).hand.pop();
        self.put_back(p, card, &from);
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

/// The position and the question as they stand when a player is asked to
/// discard after drawing in the same resolution ("draw two cards, then
/// discard a card"). The engine asks from the state before the spell or
/// ability resolved: the cards drawn are still in the library there, and
/// the options name them by ids that state does not know. Here the hand is
/// the one the options show, those cards taken out of the library. `None`
/// where the state already shows every card on offer.
pub fn after_draw(state: &GameState, d: &Decision) -> Option<(GameState, Decision)> {
    let me = d.player;
    let known = |c: &Choice| if let Choice::Discard { card, .. } = c { state.objects.get(*card).map(|o| (o.owner, o.zone)) } else { None };
    let offered = || d.options.iter().filter(|c| matches!(c, Choice::Discard { .. }));
    // The state is right, or the cards are another player's.
    if offered().all(|c| known(c).is_some()) || offered().filter_map(known).any(|at| at != (me, Zone::Hand)) {
        return None;
    }
    let mut s = state.clone();
    let mut asked = d.clone();
    let mut library = state.player(me).library.clone();
    let mut hand = state.player(me).hand.clone();
    hand.clear();
    for c in &mut asked.options {
        let Choice::Discard { card, def } = c else { continue };
        if !state.objects.contains_key(*card) {
            let at = library.iter().position(|id| state.objects.get(*id).is_some_and(|o| o.def == *def))?;
            *card = library.remove(at);
            if let Some(o) = s.objects.get_mut(*card) {
                o.zone = Zone::Hand;
            }
        }
        hand.push(*card);
    }
    // A card of the old hand that is not on offer has been discarded
    // already, unless the effect may be declined: then the offer is of
    // some kinds of card only ("a nonland card, or two cards").
    // So it is for "draw three cards, then discard one of them".
    let some_kinds = d.options.contains(&Choice::Done) || effect(state).is_some_and(|text| ["discard one of them", "of them.", "of those cards"].iter().any(|w| text.contains(w)));
    for id in &state.player(me).hand {
        if !hand.contains(id) {
            if some_kinds {
                hand.push(*id);
            } else {
                if let Some(o) = s.objects.get_mut(*id) {
                    o.zone = Zone::Graveyard;
                }
                s.player_mut(me).graveyard.push(*id);
            }
        }
    }
    let p = s.player_mut(me);
    p.library = library;
    p.hand = hand;
    Some((s, asked))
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

/// The rules text, in lowercase, of the spell or ability now resolving.
fn effect(state: &GameState) -> Option<String> {
    Some(state.stack.last().and_then(|id| state.def_of(*id))?.oracle_text.to_lowercase())
}

/// A card for an effect to act on. Read here: a card of another hand to
/// take, one of the pilot's own to discard, and one of its other cards to
/// put into its hand. Which of those an offer is, the text of the effect
/// has to say; any other offer (a card to exile from a graveyard, one to
/// cast from the hand) is left to the rules.
pub fn choose_card(m: &Model, state: &GameState, d: &Decision) -> Option<ChoiceId> {
    choose_card_for(m, state, d, &effect(state)?)
}

fn choose_card_for(m: &Model, state: &GameState, d: &Decision, text: &str) -> Option<ChoiceId> {
    let me = d.player;
    let o = offer(state, d)?;
    let to_hand = text.contains("into your hand") || text.contains("to your hand");
    let mut seen = Seen::new(m, state, me, &o.shown(me));
    let scores: Vec<(usize, f64)> = match (o.owner == me, o.in_hand) {
        (true, false) if to_hand => o.cards.iter().map(|(i, id)| (*i, seen.with(me, *id, None))).collect(),
        (true, true) if text.contains("discard") => o.cards.iter().map(|(i, id)| (*i, seen.without(me, *id, true))).collect(),
        (false, true) => o.cards.iter().map(|(i, id)| (*i, seen.without(o.owner, *id, true))).collect(),
        _ => return None,
    };
    best(&scores)
}

/// A card found in the library for the hand (Stock Up's two of the top
/// five), as its option number and whether it is a land. `None` unless
/// the effect on the stack puts what it finds into the hand and nowhere
/// else.
pub fn search(m: &Model, state: &GameState, d: &Decision) -> Option<(ChoiceId, bool)> {
    let me = d.player;
    let text = effect(state)?;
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
    // A scry compares every card with one average; a surveil has an
    // average for each card, taken with that card in the graveyard.
    let plain = if surveil { 0.0 } else { average(&mut seen, None) };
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
        let stock_up = "look at the top five cards of your library. put two of them into your hand and the rest on the bottom of your library in any order.";
        assert_eq!(picked(state, &d, choose_card_for(&model(), state, &d, stock_up)), "Day of Judgment");
        // An effect that does something else with the card is not read:
        // the card to exile is not the card the pilot would most like.
        assert!(choose_card_for(&model(), state, &d, "exile a card from your graveyard.").is_none());
        // Nor are cards of two owners, or some in a hand and some not.
        let mixed = [three[0], card(state, &state.permanents_of(B).collect::<Vec<_>>(), "Forest")];
        assert!(choose_card_for(&model(), state, &offer_of(state, A, DecisionKind::ChooseCard, &mixed), stock_up).is_none());
        // With nothing resolving there is no text to go by.
        assert!(choose_card(&model(), state, &d).is_none());
    }

    /// A card of the pilot's own hand is given up by the model only when
    /// the effect discards it.
    #[test]
    fn a_card_of_the_hand_is_read_only_for_a_discard() {
        let e = position(
            "  battlefield A: 4 \"Swamp\"\n  hand A: \"Murder\", \"Divination\"\n  battlefield B: \"Colossal Dreadmaw\", 6 \"Forest\"\n  start turn 9 A precombat_main",
        );
        let state = e.state();
        let d = offer_of(state, A, DecisionKind::ChooseCard, &state.player(A).hand);
        assert_eq!(picked(state, &d, choose_card_for(&model(), state, &d, "draw two cards, then discard a card.")), "Divination");
        assert!(choose_card_for(&model(), state, &d, "you may cast a spell from your hand without paying its mana cost.").is_none());
    }

    /// A card that goes from the library to the hand is counted once: the
    /// share of sweepers among the pilot's unseen cards does not move.
    #[test]
    fn a_card_from_the_library_is_moved_not_copied() {
        let only = |name: &str| {
            let text: String = std::iter::once(format!("{}\n", strat::HEADER)).chain(strat::NAMES.iter().map(|n| format!("{n}\t{}\n", if *n == name { 1.0 } else { 0.0 }))).collect();
            Model::parse(&text).expect("reads")
        };
        let e = position(
            "  battlefield A: 7 \"Plains\"\n  library A: \"Day of Judgment\", \"Divination\", 38 \"Plains\"\n  battlefield B: 4 \"Grizzly Bears\", 4 \"Forest\"\n  library B: 20 \"Forest\"\n  start turn 9 A precombat_main",
        );
        let state = e.state();
        let lib = state.player(A).library.clone();
        let sweeper = card(state, &lib, "Day of Judgment");
        let draw = card(state, &lib, "Divination");
        for name in ["their creatures a sweeper of mine would take", "my edge in a long game"] {
            let m = only(name);
            let mut seen = Seen::new(&m, state, A, &[]);
            let base = seen.chance();
            assert!((seen.with(A, sweeper, None) - base).abs() < 1e-9, "{name}");
            assert!((seen.with(A, draw, None) - base).abs() < 1e-9, "{name}");
            // The copy is as it was.
            assert_eq!(seen.s.player(A).library, lib);
            assert!(seen.s.player(A).hand.is_empty() && seen.s.player(A).graveyard.is_empty());
        }
        // Surveil does take the sweeper out of the unseen cards.
        let m = only("their creatures a sweeper of mine would take");
        let mut seen = Seen::new(&m, state, A, &[]);
        assert!(seen.with(A, draw, Some(sweeper)) < seen.with(A, draw, None) - 1e-6);
        assert_eq!(seen.s.player(A).library, lib);
        assert!(seen.s.player(A).graveyard.is_empty());
    }

    /// What the other player holds does not move a choice: the model's
    /// copy of the position has their hand dealt afresh from all the
    /// cards the pilot can't see.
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
            // As many cards as they hold, of the same cards in all.
            assert_eq!(seen.s.player(B).hand.len(), state.player(B).hand.len());
            assert_eq!(seen.s.player(B).library.len(), state.player(B).library.len());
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
        assert_eq!(seen.s.player(B).hand.len(), 3);
        assert!(two.iter().all(|id| seen.s.player(B).hand.contains(id)));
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
