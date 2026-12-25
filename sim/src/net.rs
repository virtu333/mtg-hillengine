//! A learned player: a small network that scores each option of a
//! decision, trained by self-play (`hillsim selfplay`, `sim/train/`).
//!
//! The pilot `net:FILE` plays the option the network scores highest;
//! `net-sample:FILE` draws from its scores, which is how it plays
//! against itself in training; `net-look:FILE` tries the options the
//! network is unsure between in a short lookahead played by the network
//! itself (`NetAgent::look`).
//!
//! What the network is shown is what the deciding seat may see
//! (`encode`): the public zones, its own hand, cards of the other hand
//! that were revealed to it, counts for the hidden zones, and the
//! options. Nothing of the other player's hand or of either library's
//! order goes in.
//!
//! The encoding is written here once and used for both playing and
//! training: `selfplay` writes these numbers to disk, the training script
//! only runs the network on them, and `Model::forward` is the same
//! network in plain Rust. `parity` checks the two agree.
//!
//! Layout of a decision:
//!
//! - `g`: the game as a whole (`NG` numbers): life, cards in hand and
//!   library, lands, the step, what kind of decision it is.
//! - elements: one per visible card, permanent or spell, each in a group
//!   (my hand, my battlefield, ...). An element is the card (its printed
//!   traits, `card_static`, and a learned vector for cards the training
//!   decks play) and how it stands now (`NI` numbers: size, tapped,
//!   attacking, counters).
//! - options: a kind, a few numbers, the element it is about (the card to
//!   cast) and up to two sets of other elements (targets, attackers,
//!   blockers and what they block).
//!
//! Numbers are stored as bytes; a flag that is on is `ON`, and the
//! network reads every byte divided by `ON`.

use std::sync::{Arc, Mutex, OnceLock};

use antikythera_agents::{ActivationGuard, Agent};
use antikythera_core::card::{CardPool, CardRef, CounterKind, Keyword};
use antikythera_core::decision::{Choice, ChoiceId, Decision, DecisionKind, StepResult};
use antikythera_core::engine::Engine;
use antikythera_core::ids::{ObjId, PlayerId};
use antikythera_core::state::{GameResult, GameState, ObjKind, Target};
use antikythera_core::turn::Step;

use crate::profile as pf;

pub const ON: u8 = 8;
/// Numbers about the game as a whole.
pub const NG: usize = 96;
/// Numbers about a card as printed.
pub const NS: usize = 72;
/// Numbers about an element as it stands.
pub const NI: usize = 27;
/// Kinds of option, one-hot.
pub const NK: usize = 64;
/// Numbers of an option.
pub const NN: usize = 8;
pub const GROUPS: usize = 9;
pub const G_MY_HAND: u8 = 0;
pub const G_MY_FIELD: u8 = 1;
pub const G_OPP_FIELD: u8 = 2;
pub const G_MY_YARD: u8 = 3;
pub const G_OPP_YARD: u8 = 4;
pub const G_STACK: u8 = 5;
pub const G_EXILE: u8 = 6;
pub const G_OPP_SEEN: u8 = 7;
/// A card an option names that is in none of the groups above (a card
/// found in a library search).
pub const G_OTHER: u8 = 8;
/// At most this many elements of one group, the newest.
const GROUP_CAP: usize = 40;
/// Elements and options are indexed by a byte.
pub const MAX_ELEMS: usize = 250;
pub const MAX_OPTS: usize = 250;
pub const NONE: u8 = 255;

const KEYWORDS: [Keyword; 14] = [
    Keyword::Flying,
    Keyword::Deathtouch,
    Keyword::Lifelink,
    Keyword::FirstStrike,
    Keyword::DoubleStrike,
    Keyword::Trample,
    Keyword::Menace,
    Keyword::Reach,
    Keyword::Vigilance,
    Keyword::Hexproof,
    Keyword::Indestructible,
    Keyword::Haste,
    Keyword::Flash,
    Keyword::Defender,
];

fn clip(v: i64, max: u8) -> u8 {
    v.clamp(0, i64::from(max)) as u8
}

fn flag(b: bool) -> u8 {
    if b { ON } else { 0 }
}

/// A card as printed, with what `profile` reads from its text.
pub fn card_static(pool: &CardPool, card: CardRef) -> [u8; NS] {
    let d = pool.get(card);
    let p = pf::of(pool, card);
    let mut f = [0u8; NS];
    let mut i = 0;
    let mut put = |v: u8| {
        f[i] = v;
        i += 1;
    };
    put(flag(d.is_creature()));
    put(flag(d.is_land()));
    put(flag(d.is_instant()));
    put(flag(d.is_sorcery()));
    put(flag(p.is(pf::PLANESWALKER)));
    put(flag(d.is_permanent_card()));
    put(flag(d.token));
    put(clip(i64::from(d.mana_cost.mana_value()), 16));
    let colors = d.mana_cost.colors();
    for c in antikythera_core::mana::Color::ALL {
        put(flag(colors.contains(c)));
    }
    put(clip(i64::from(d.power.unwrap_or(0)), 16));
    put(clip(i64::from(d.toughness.unwrap_or(0)), 16));
    put(clip(i64::from(d.loyalty), 16));
    for bit in 0..28 {
        put(flag(p.flags & (1 << bit) != 0));
    }
    put(clip(i64::from(p.damage), 20));
    put(clip(i64::from(p.pump.0), 16));
    put(clip(i64::from(p.pump.1), 16));
    put(clip(i64::from(p.engine), 40));
    put(clip(i64::from(p.mana), 16));
    put(clip(i64::from(p.again), 16));
    for bit in 0..4 {
        put(flag(p.digs & (1 << bit) != 0));
    }
    for k in KEYWORDS {
        put(flag(d.keywords.contains(k)));
    }
    put(flag(d.mana_cost.has_x()));
    debug_assert!(i <= NS);
    f
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Elem {
    pub group: u8,
    pub card: CardRef,
    pub inst: [u8; NI],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opt {
    pub kind: u8,
    pub nums: [u8; NN],
    /// The element the option is about, or `NONE`.
    pub src: u8,
    pub a: Vec<u8>,
    pub b: Vec<u8>,
}

/// One decision as the network reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enc {
    pub g: [u8; NG],
    pub elems: Vec<Elem>,
    /// The element the decision is about (the spell being cast), or `NONE`.
    pub subject: u8,
    pub opts: Vec<Opt>,
}

fn step_index(s: Step) -> usize {
    match s {
        Step::Untap => 0,
        Step::Upkeep => 1,
        Step::Draw => 2,
        Step::PrecombatMain => 3,
        Step::BeginningOfCombat => 4,
        Step::DeclareAttackers => 5,
        Step::DeclareBlockers => 6,
        Step::FirstStrikeDamage => 7,
        Step::CombatDamage => 8,
        Step::EndOfCombat => 9,
        Step::PostcombatMain => 10,
        Step::End => 11,
        Step::Cleanup => 12,
    }
}

/// The kind of decision as a number under 48, and what it is about.
fn kind_of(k: DecisionKind) -> (usize, Option<ObjId>, Option<CardRef>) {
    use DecisionKind as K;
    match k {
        K::Mulligan => (0, None, None),
        K::Bottom => (1, None, None),
        K::PriorityAction => (2, None, None),
        K::ChooseTarget { spell, .. } => (3, Some(spell), None),
        K::DeclareAttackers => (4, None, None),
        K::DeclareBlockers => (5, None, None),
        K::AssignCombatDamage { attacker } => (6, Some(attacker), None),
        K::Discard => (7, None, None),
        K::OrderTriggers => (8, None, None),
        K::ChooseReplacement => (9, None, None),
        K::LegendRule => (10, None, None),
        K::ChooseMode { spell } => (11, Some(spell), None),
        K::YouMay { def } => (12, None, Some(def)),
        K::ChooseCopy => (13, None, None),
        K::ChooseX { spell } => (14, Some(spell), None),
        K::ChooseSacrifice { spell } => (15, Some(spell), None),
        K::ChooseDiscardCost { spell } => (16, Some(spell), None),
        K::ChooseAttackTarget { attacker } => (17, Some(attacker), None),
        K::Scry { .. } => (18, None, None),
        K::Surveil { .. } => (19, None, None),
        K::ChooseColor => (20, None, None),
        K::ChooseType => (21, None, None),
        K::Edict => (22, None, None),
        K::SearchLibrary => (23, None, None),
        K::PayOrCounter { def } => (24, None, Some(def)),
        K::TopOrBottom { def } => (25, None, Some(def)),
        K::ChooseAdditionalCost { spell } => (26, Some(spell), None),
        K::Kicker { spell } => (27, Some(spell), None),
        K::Buyback { spell } => (28, Some(spell), None),
        K::Offspring { spell } => (29, Some(spell), None),
        K::Bargain { spell } => (30, Some(spell), None),
        K::Casualty { spell } => (31, Some(spell), None),
        K::Multikicker { spell } => (32, Some(spell), None),
        K::Replicate { spell } => (33, Some(spell), None),
        K::Teamwork { spell } => (34, Some(spell), None),
        K::Gift { spell } => (35, Some(spell), None),
        K::OptionalCost { spell } => (36, Some(spell), None),
        K::PutFromHand => (37, None, None),
        K::CastFromExile { card } => (38, Some(card), None),
        K::Divide { spell } => (39, Some(spell), None),
        K::ChooseCard => (40, None, None),
        K::ChooseOption { def } => (41, None, Some(def)),
        K::Splice { spell } => (42, Some(spell), None),
        K::Conspire { spell } => (43, Some(spell), None),
        K::CopyTarget { spell, .. } => (44, Some(spell), None),
        K::FormBand { leader } => (45, Some(leader), None),
        K::PhyrexianLife { spell } => (46, Some(spell), None),
    }
}

/// Where the decision kind's one-hot starts in `g`.
const G_KIND: usize = 48;

struct Builder<'a> {
    state: &'a GameState,
    me: PlayerId,
    elems: Vec<Elem>,
    ids: Vec<(ObjId, u8)>,
}

impl Builder<'_> {
    fn inst(&self, id: ObjId, in_play: bool) -> [u8; NI] {
        let s = self.state;
        let o = &s.objects[id];
        let mut f = [0u8; NI];
        f[0] = flag(o.controller == self.me);
        f[1] = flag(o.kind == ObjKind::Token);
        f[2] = flag(o.kind == ObjKind::Ability);
        if !in_play {
            return f;
        }
        let Some(c) = s.characteristics(id) else { return f };
        f[3] = clip(i64::from(c.power()), 24);
        f[4] = clip(i64::from(c.toughness()), 24);
        f[5] = clip(i64::from(o.damage), 24);
        f[6] = flag(o.tapped);
        f[7] = flag(c.is_creature() && !o.controlled_since_turn_start);
        if let Some(cb) = s.combat.as_ref() {
            f[8] = flag(cb.attacker(id).is_some());
            f[9] = flag(cb.blocked_by(id).is_some());
        }
        f[10] = clip(i64::from(o.counters(CounterKind::PlusOnePlusOne)), 24);
        f[11] = clip(i64::from(o.counters(CounterKind::MinusOneMinusOne)), 24);
        f[12] = clip(i64::from(o.counters(CounterKind::Loyalty)), 24);
        f[13] = flag(c.is_creature());
        f[14] = flag(c.is_land());
        for (i, k) in KEYWORDS.iter().take(11).enumerate() {
            f[15 + i] = flag(c.has(*k));
        }
        f[26] = flag(o.attached_to.is_some());
        f
    }

    fn push(&mut self, group: u8, id: ObjId, in_play: bool) -> u8 {
        if self.elems.len() >= MAX_ELEMS {
            return NONE;
        }
        let o = &self.state.objects[id];
        let n = self.elems.len() as u8;
        self.elems.push(Elem { group, card: o.def, inst: self.inst(id, in_play) });
        self.ids.push((id, n));
        n
    }

    fn zone(&mut self, group: u8, ids: &[ObjId], in_play: bool) {
        let from = ids.len().saturating_sub(GROUP_CAP);
        for id in &ids[from..] {
            if self.state.objects.get(*id).is_some() {
                self.push(group, *id, in_play);
            }
        }
    }

    /// The element of an object an option names; one is added for an
    /// object in none of the groups, when the seat may see what it is.
    fn elem(&mut self, id: ObjId) -> u8 {
        if let Some((_, n)) = self.ids.iter().find(|(x, _)| *x == id) {
            return *n;
        }
        let Some(o) = self.state.objects.get(id) else { return NONE };
        // A card of the seat's own that an option names from its library
        // (a search, a look at the top cards) is one it is looking at: the
        // engine offers only what the decider may see, and a choice in the
        // middle of an action is shown against the state before it, where
        // the card is not yet marked as seen.
        let own_library = o.owner == self.me && o.zone == antikythera_core::state::Zone::Library;
        if !(own_library || self.state.visible_to(self.me, id) || self.state.knows(self.me, id)) {
            return NONE;
        }
        self.push(G_OTHER, id, false)
    }

    /// An element for a card named only by its definition.
    fn card(&mut self, card: CardRef) -> u8 {
        if self.elems.len() >= MAX_ELEMS {
            return NONE;
        }
        let n = self.elems.len() as u8;
        self.elems.push(Elem { group: G_OTHER, card, inst: [0; NI] });
        n
    }
}

/// The decision as the seat that makes it may see it.
pub fn encode(state: &GameState, d: &Decision) -> Enc {
    let me = d.player;
    let opp = state.opponent(me);
    let mut b = Builder { state, me, elems: Vec::with_capacity(48), ids: Vec::with_capacity(48) };
    let (mine, theirs) = (state.player(me), state.player(opp));
    b.zone(G_MY_HAND, &mine.hand, false);
    let field: Vec<ObjId> = state.battlefield.iter().copied().collect();
    let my_field: Vec<ObjId> = field.iter().copied().filter(|id| state.objects[*id].controller == me).collect();
    let opp_field: Vec<ObjId> = field.iter().copied().filter(|id| state.objects[*id].controller != me).collect();
    b.zone(G_MY_FIELD, &my_field, true);
    b.zone(G_OPP_FIELD, &opp_field, true);
    b.zone(G_MY_YARD, &mine.graveyard, false);
    b.zone(G_OPP_YARD, &theirs.graveyard, false);
    let stack: Vec<ObjId> = state.stack.iter().copied().collect();
    b.zone(G_STACK, &stack, false);
    // What a spell on the stack is aimed at.
    for id in &stack {
        let Some((_, n)) = b.ids.iter().find(|(x, _)| x == id).copied() else { continue };
        let o = &state.objects[*id];
        let mut at_me = false;
        let mut at_mine = false;
        for t in &o.targets {
            match t {
                Target::Player(p) => at_me |= *p == me,
                Target::Object(x) => at_mine |= state.objects.get(*x).is_some_and(|x| x.controller == me),
            }
        }
        let f = &mut b.elems[usize::from(n)].inst;
        f[3] = flag(at_me);
        f[4] = flag(at_mine);
    }
    let exile: Vec<ObjId> = mine.exile.iter().chain(theirs.exile.iter()).copied().filter(|id| state.visible_to(me, *id)).collect();
    b.zone(G_EXILE, &exile, false);
    let seen: Vec<ObjId> = theirs.hand.iter().copied().filter(|id| state.knows(me, *id)).collect();
    b.zone(G_OPP_SEEN, &seen, false);

    let mut g = [0u8; NG];
    let lands = |ids: &[ObjId], untapped: bool| ids.iter().filter(|id| state.characteristics(**id).is_some_and(|c| c.is_land()) && !(untapped && state.objects[**id].tapped)).count() as i64;
    let creatures = |ids: &[ObjId]| ids.iter().filter(|id| state.characteristics(**id).is_some_and(|c| c.is_creature())).count() as i64;
    let power = |ids: &[ObjId]| ids.iter().filter_map(|id| state.characteristics(*id)).filter(|c| c.is_creature()).map(|c| i64::from(c.power().max(0))).sum::<i64>();
    g[0] = clip(i64::from(mine.life), 60);
    g[1] = clip(i64::from(theirs.life), 60);
    g[2] = clip(mine.hand.len() as i64, 16);
    g[3] = clip(theirs.hand.len() as i64, 16);
    g[4] = clip(mine.library.len() as i64, 60);
    g[5] = clip(theirs.library.len() as i64, 60);
    g[6] = clip(lands(&my_field, false), 16);
    g[7] = clip(lands(&opp_field, false), 16);
    g[8] = clip(lands(&my_field, true), 16);
    g[9] = clip(lands(&opp_field, true), 16);
    g[10] = clip(i64::from(mine.mana_pool.total()), 16);
    g[11] = clip(i64::from(mine.lands_played_this_turn), 4) * ON;
    g[12] = clip(i64::from(state.turn_number), 40);
    g[13] = flag(state.active_player == me);
    g[14] = clip(stack.len() as i64, 8);
    g[15] = clip(d.options.len() as i64, 40);
    g[16] = clip(creatures(&my_field), 16);
    g[17] = clip(creatures(&opp_field), 16);
    g[18] = clip(power(&my_field), 40);
    g[19] = clip(power(&opp_field), 40);
    g[20] = flag(mine.life <= 5);
    g[21] = flag(theirs.life <= 5);
    g[22] = clip(mine.graveyard.len() as i64, 30);
    g[23] = clip(theirs.graveyard.len() as i64, 30);
    g[24] = flag(stack.last().is_some_and(|id| state.objects[*id].controller != me));
    g[32 + step_index(state.step)] = ON;
    let (kind, about, about_card) = kind_of(d.kind);
    g[G_KIND + kind] = ON;
    match d.kind {
        DecisionKind::Scry { count } | DecisionKind::Surveil { count } => g[25] = clip(i64::from(count), 8),
        DecisionKind::ChooseTarget { index, .. } | DecisionKind::CopyTarget { index, .. } => g[26] = clip(index as i64, 8),
        _ => {}
    }
    let subject = match (about, about_card) {
        (Some(id), _) => b.elem(id),
        (None, Some(card)) => b.card(card),
        _ => NONE,
    };

    let mut opts = Vec::with_capacity(d.options.len().min(MAX_OPTS));
    for c in d.options.iter().take(MAX_OPTS) {
        opts.push(option(&mut b, c));
    }
    Enc { g, elems: b.elems, subject, opts }
}

fn option(b: &mut Builder<'_>, c: &Choice) -> Opt {
    use Choice as C;
    let mut o = Opt { src: NONE, ..Opt::default() };
    let me = b.me;
    let target = |b: &mut Builder<'_>, o: &mut Opt, t: &Target| match t {
        Target::Player(p) => {
            if *p == me {
                o.nums[1] = ON;
            } else {
                o.nums[2] = ON;
            }
        }
        Target::Object(id) => {
            let e = b.elem(*id);
            if e != NONE {
                o.a.push(e);
            }
        }
    };
    let src = |b: &mut Builder<'_>, o: &mut Opt, kind: u8, id: ObjId| {
        o.kind = kind;
        o.src = b.elem(id);
    };
    match c {
        C::Keep => o.kind = 0,
        C::Mulligan => o.kind = 1,
        C::Bottom(id) => src(b, &mut o, 2, *id),
        C::Pass => o.kind = 3,
        C::PlayLand(id) => src(b, &mut o, 4, *id),
        C::Cast(id) => src(b, &mut o, 5, *id),
        C::Target(t) => {
            o.kind = 6;
            target(b, &mut o, t);
        }
        C::Attackers(ids) => {
            o.kind = 7;
            o.nums[0] = clip(ids.len() as i64, 24);
            for id in ids {
                let e = b.elem(*id);
                if e != NONE {
                    o.a.push(e);
                }
            }
        }
        C::AddAttacker(id) => src(b, &mut o, 8, *id),
        C::Blocks(pairs) => {
            o.kind = 9;
            o.nums[0] = clip(pairs.len() as i64, 24);
            for (blocker, attacker) in pairs {
                let (x, y) = (b.elem(*blocker), b.elem(*attacker));
                if x != NONE {
                    o.a.push(x);
                }
                if y != NONE {
                    o.b.push(y);
                }
            }
        }
        C::AddBlock { blocker, attacker } => {
            src(b, &mut o, 10, *blocker);
            let e = b.elem(*attacker);
            if e != NONE {
                o.b.push(e);
            }
        }
        C::Done => o.kind = 11,
        C::Division(parts) => {
            o.kind = 12;
            for (i, (t, n)) in parts.iter().enumerate() {
                target(b, &mut o, t);
                if i < 4 {
                    o.nums[3 + i] = clip(i64::from(*n), 24);
                }
            }
        }
        C::Discard { card, def } => {
            o.kind = 13;
            o.src = b.elem(*card);
            if o.src == NONE {
                o.src = b.card(*def);
            }
        }
        C::Trigger(i) => {
            o.kind = 14;
            o.nums[0] = clip(*i as i64, 24);
        }
        C::Replacement { index, def } => {
            o.kind = 15;
            o.nums[0] = clip(*index as i64, 24);
            o.src = b.card(*def);
        }
        C::Activate { source, ability, sacrifice, discard } => {
            src(b, &mut o, 16, *source);
            let state = b.state;
            // Which of the permanent's abilities, and whether it only makes mana.
            if let Some(ch) = state.characteristics(*source) {
                let at = ch.abilities.iter().position(|a| a == ability).unwrap_or(0);
                o.nums[0] = clip(at as i64, 8);
            }
            if let antikythera_core::card::AbilityDef::Activated(a) = state.pool.ability(*ability) {
                o.nums[3] = flag(a.is_mana_ability());
            }
            for id in [sacrifice, discard].into_iter().flatten() {
                let e = b.elem(*id);
                if e != NONE {
                    o.a.push(e);
                }
            }
        }
        C::KeepLegend { obj, def, age } => {
            o.kind = 17;
            o.src = b.elem(*obj);
            if o.src == NONE {
                o.src = b.card(*def);
            }
            o.nums[0] = clip(*age as i64, 8);
        }
        C::Mode(m) => {
            o.kind = 18;
            o.nums[0] = clip(*m as i64, 24);
            if *m < 5 {
                o.nums[3 + *m] = ON;
            }
        }
        C::Accept => o.kind = 19,
        C::Decline => o.kind = 20,
        C::CopyOf { obj, def } => {
            o.kind = 21;
            o.src = b.elem(*obj);
            if o.src == NONE {
                o.src = b.card(*def);
            }
        }
        C::NoCopy => o.kind = 22,
        C::X(n) => {
            o.kind = 23;
            o.nums[0] = clip(i64::from(*n), 24);
        }
        C::Sacrifice(id) => src(b, &mut o, 24, *id),
        C::AttackTarget(t) => {
            o.kind = 25;
            target(b, &mut o, t);
        }
        C::ScryBottom(ids) => {
            o.kind = 26;
            o.nums[0] = clip(ids.len() as i64, 24);
            for id in ids {
                let e = b.elem(*id);
                if e != NONE {
                    o.a.push(e);
                }
            }
        }
        C::SurveilGraveyard(ids) => {
            o.kind = 27;
            o.nums[0] = clip(ids.len() as i64, 24);
            for id in ids {
                let e = b.elem(*id);
                if e != NONE {
                    o.a.push(e);
                }
            }
        }
        C::Color(color) => {
            o.kind = 28;
            let at = antikythera_core::mana::Color::ALL.iter().position(|x| x == color).unwrap_or(0);
            o.nums[3 + at.min(4)] = ON;
        }
        C::Subtype(_) => o.kind = 29,
        C::CastFace { card, face } => {
            src(b, &mut o, 30, *card);
            o.nums[0] = clip(i64::from(*face), 8);
        }
        C::CastEvoke(id) => src(b, &mut o, 31, *id),
        C::CastDash(id) => src(b, &mut o, 32, *id),
        C::CastWarp(id) => src(b, &mut o, 33, *id),
        C::CastFree(id) => src(b, &mut o, 34, *id),
        C::CastSneak(id) => src(b, &mut o, 35, *id),
        C::CastImpending(id) => src(b, &mut o, 36, *id),
        C::CastWebSlinging(id) => src(b, &mut o, 37, *id),
        C::CastHarmonize { card, tap } => {
            src(b, &mut o, 38, *card);
            if let Some(id) = tap {
                let e = b.elem(*id);
                if e != NONE {
                    o.a.push(e);
                }
            }
        }
        C::CastAlt(id) => src(b, &mut o, 39, *id),
        C::CastBestow(id) => src(b, &mut o, 40, *id),
        C::CastMutate(id) => src(b, &mut o, 41, *id),
        C::CastOverload(id) => src(b, &mut o, 42, *id),
        C::CastAwaken(id) => src(b, &mut o, 43, *id),
        C::CastDisturb(id) => src(b, &mut o, 44, *id),
        C::CastGraveyardWay(id) => src(b, &mut o, 45, *id),
        C::Suspend(id) => src(b, &mut o, 46, *id),
        C::Foretell(id) => src(b, &mut o, 47, *id),
        C::Plot(id) => src(b, &mut o, 48, *id),
        C::CastFaceDown(id) => src(b, &mut o, 49, *id),
        C::TurnFaceUp(id) => src(b, &mut o, 50, *id),
        C::Unlock { obj, door } => {
            src(b, &mut o, 51, *obj);
            o.nums[0] = clip(i64::from(*door), 8);
        }
        C::Divide(parts) => {
            o.kind = 52;
            for (i, n) in parts.iter().take(5).enumerate() {
                o.nums[3 + i] = clip(i64::from(*n), 24);
            }
        }
    }
    o
}

// ----- the network -----

/// Sizes of the network's layers, read from the weights file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct Dims {
    /// A learned vector per known card.
    pub emb: usize,
    /// An element after its own layer.
    pub elem: usize,
    /// The two layers that read the position.
    pub hidden: usize,
    /// The two layers that read an option against the position.
    pub opt: usize,
    pub opt2: usize,
}

#[derive(serde::Deserialize)]
struct Header {
    dims: Dims,
    /// Names of the cards with a learned vector; row 0 of the table is
    /// every other card.
    vocab: Vec<String>,
    ng: usize,
    ns: usize,
    ni: usize,
    nk: usize,
    nn: usize,
    groups: usize,
}

/// A layer `y = W x + b`, stored by input so that an input that is zero
/// costs nothing.
struct Layer {
    ins: usize,
    outs: usize,
    /// `ins` runs of `outs` weights.
    w: Vec<f32>,
    b: Vec<f32>,
}

impl Layer {
    fn start(&self) -> Vec<f32> {
        self.b.clone()
    }

    fn add(&self, y: &mut [f32], input: usize, x: f32) {
        if x == 0.0 {
            return;
        }
        let col = &self.w[input * self.outs..(input + 1) * self.outs];
        for (y, w) in y.iter_mut().zip(col) {
            *y += x * w;
        }
    }

    fn add_all(&self, y: &mut [f32], at: usize, xs: &[f32]) {
        for (i, x) in xs.iter().enumerate() {
            self.add(y, at + i, *x);
        }
    }
}

fn relu(v: &mut [f32]) {
    for x in v {
        if *x < 0.0 {
            *x = 0.0;
        }
    }
}

pub struct Model {
    pub dims: Dims,
    /// For each card of the pool, the element layer's output for the card
    /// as printed (its traits and its learned vector, with the bias).
    card_part: Vec<f32>,
    elem: Layer,
    h1: Layer,
    h2: Layer,
    value: Layer,
    opt: Layer,
    opt2: Layer,
    logit: Layer,
    pub hash: String,
}

pub struct Scores {
    pub logits: Vec<f32>,
    /// The position for the deciding seat, from -1 (lost) to 1 (won).
    pub value: f32,
}

impl Model {
    /// Read a weights file written by `sim/train/train.py`: a line of
    /// JSON, then the layers as little-endian f32 in a fixed order.
    pub fn read(path: &str, pool: &CardPool) -> Result<Model, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let nl = bytes.iter().position(|b| *b == b'\n').ok_or_else(|| format!("{path}: not a weights file"))?;
        let head: Header = serde_json::from_slice(&bytes[..nl]).map_err(|e| format!("{path}: {e}"))?;
        if (head.ng, head.ns, head.ni, head.nk, head.nn, head.groups) != (NG, NS, NI, NK, NN, GROUPS) {
            return Err(format!("{path}: written for another encoding of the game than this build's"));
        }
        let d = head.dims;
        let body = &bytes[nl + 1..];
        let mut at = 0usize;
        let mut take = |n: usize| -> Result<Vec<f32>, String> {
            let end = at + n * 4;
            let part = body.get(at..end).ok_or_else(|| format!("{path}: too short"))?;
            at = end;
            Ok(part.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
        };
        let mut layer = |ins: usize, outs: usize| -> Result<Layer, String> { Ok(Layer { ins, outs, w: take(ins * outs)?, b: take(outs)? }) };
        let vocab = head.vocab.len() + 1;
        let emb = layer(vocab, d.emb)?;
        let elem = layer(NS + NI + d.emb, d.elem)?;
        let h1 = layer(NG + (GROUPS + 1) * d.elem, d.hidden)?;
        let h2 = layer(d.hidden, d.hidden)?;
        let value = layer(d.hidden, 1)?;
        let opt = layer(NK + NN + 3 * d.elem + d.hidden, d.opt)?;
        let opt2 = layer(d.opt, d.opt2)?;
        let logit = layer(d.opt2, 1)?;
        if at != body.len() {
            return Err(format!("{path}: longer than its sizes say"));
        }
        if d.emb == 0 || d.elem == 0 || d.hidden == 0 || d.opt == 0 || d.opt2 == 0 {
            return Err(format!("{path}: a layer of no size"));
        }
        // A card is known by the name of its definition, the last card of
        // a name: the rule train.py reads `cards.json` by.
        let rows: std::collections::HashMap<&str, usize> = head.vocab.iter().enumerate().map(|(i, n)| (n.as_str(), i + 1)).collect();
        let mut last: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for i in 0..pool.len() {
            last.insert(pool.get(CardRef(i as u32)).name.as_str(), i);
        }
        let mut row = vec![0usize; pool.len()];
        for (name, i) in last {
            if let Some(r) = rows.get(name) {
                row[i] = *r;
            }
        }
        let mut card_part = vec![0.0f32; pool.len() * d.elem];
        for (i, part) in card_part.chunks_exact_mut(d.elem).enumerate() {
            part.copy_from_slice(&elem.b);
            let s = card_static(pool, CardRef(i as u32));
            for (j, v) in s.iter().enumerate() {
                elem.add(part, j, f32::from(*v) / f32::from(ON));
            }
            let e = &emb.w[row[i] * d.emb..(row[i] + 1) * d.emb];
            // The table has no bias of its own in use: a row is the vector.
            elem.add_all(part, NS + NI, e);
        }
        let _ = (emb.ins, emb.b.len());
        use sha2::Digest;
        let hash = hex::encode(sha2::Sha256::digest(&bytes))[..12].to_string();
        Ok(Model { dims: d, card_part, elem, h1, h2, value, opt, opt2, logit, hash })
    }

    pub fn forward(&self, e: &Enc) -> Scores {
        let d = self.dims;
        let scale = 1.0 / f32::from(ON);
        // Elements.
        let mut phi = vec![0.0f32; e.elems.len() * d.elem];
        for (el, out) in e.elems.iter().zip(phi.chunks_exact_mut(d.elem)) {
            let c = el.card.0 as usize;
            out.copy_from_slice(&self.card_part[c * d.elem..(c + 1) * d.elem]);
            for (j, v) in el.inst.iter().enumerate() {
                self.elem.add(out, NS + j, f32::from(*v) * scale);
            }
            relu(out);
        }
        let of = |i: u8| &phi[usize::from(i) * d.elem..(usize::from(i) + 1) * d.elem];
        // The position.
        let mut pooled = vec![0.0f32; (GROUPS + 1) * d.elem];
        for (i, el) in e.elems.iter().enumerate() {
            let at = usize::from(el.group) * d.elem;
            for (p, x) in pooled[at..at + d.elem].iter_mut().zip(of(i as u8)) {
                *p += x;
            }
        }
        if e.subject != NONE {
            pooled[GROUPS * d.elem..].copy_from_slice(of(e.subject));
        }
        let mut h = self.h1.start();
        for (j, v) in e.g.iter().enumerate() {
            self.h1.add(&mut h, j, f32::from(*v) * scale);
        }
        self.h1.add_all(&mut h, NG, &pooled);
        relu(&mut h);
        let mut h2 = self.h2.start();
        self.h2.add_all(&mut h2, 0, &h);
        relu(&mut h2);
        let mut v = self.value.start();
        self.value.add_all(&mut v, 0, &h2);
        // Options: what the position adds is the same for each.
        let mut base = self.opt.start();
        self.opt.add_all(&mut base, NK + NN + 3 * d.elem, &h2);
        let mut logits = Vec::with_capacity(e.opts.len());
        let mut set = vec![0.0f32; d.elem];
        for o in &e.opts {
            let mut x = base.clone();
            self.opt.add(&mut x, usize::from(o.kind).min(NK - 1), 1.0);
            for (j, n) in o.nums.iter().enumerate() {
                self.opt.add(&mut x, NK + j, f32::from(*n) * scale);
            }
            if o.src != NONE {
                self.opt.add_all(&mut x, NK + NN, of(o.src));
            }
            for (k, ids) in [&o.a, &o.b].into_iter().enumerate() {
                if ids.is_empty() {
                    continue;
                }
                set.fill(0.0);
                for i in ids {
                    for (s, x) in set.iter_mut().zip(of(*i)) {
                        *s += x;
                    }
                }
                self.opt.add_all(&mut x, NK + NN + (1 + k) * d.elem, &set);
            }
            relu(&mut x);
            let mut y = self.opt2.start();
            self.opt2.add_all(&mut y, 0, &x);
            relu(&mut y);
            let mut l = self.logit.start();
            self.logit.add_all(&mut l, 0, &y);
            logits.push(l[0]);
        }
        Scores { logits, value: v[0].tanh() }
    }
}

fn models() -> &'static Mutex<Vec<(String, Arc<Model>)>> {
    static MODELS: OnceLock<Mutex<Vec<(String, Arc<Model>)>>> = OnceLock::new();
    MODELS.get_or_init(|| Mutex::new(Vec::new()))
}

/// A weights file already read by `model`.
fn cached(path: &str) -> Option<Arc<Model>> {
    models().lock().ok()?.iter().find(|(p, _)| p == path).map(|(_, m)| m.clone())
}

/// A weights file, read once a process.
pub fn model(path: &str, pool: &CardPool) -> Result<Arc<Model>, String> {
    if let Some(m) = cached(path) {
        return Ok(m);
    }
    let m = Arc::new(Model::read(path, pool)?);
    let mut models = models().lock().map_err(|_| "weights cache poisoned".to_string())?;
    models.push((path.to_string(), m.clone()));
    Ok(m)
}

/// How a network pilot picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The option scored highest.
    Best,
    /// An option drawn by the scores.
    Sample,
    /// The option that does best in a short lookahead (`NetAgent::look`).
    Look(Look),
}

/// The size of a lookahead. `net-look:FILE` is the default; a name can set
/// any of them, as in `net-look@deals=6,turns=2:FILE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// Options weighed: those the network gives at least `chance` percent,
    /// at most this many.
    pub options: u32,
    /// Deals of the hidden cards each option is played on.
    pub deals: u32,
    /// How far an imagined game runs: to the start of this seat's next
    /// turn (1), the one after (2), and so on.
    pub turns: u32,
    pub chance: u32,
    /// No lookahead where the network gives one option this percent or more.
    pub sure: u32,
    /// Lookaheads a game; past that the network plays alone. A game on the
    /// training decks takes about 40 at the default size; one that does
    /// not end (seen with decks it never trained on) would otherwise look
    /// ahead at tens of thousands of decisions.
    pub budget: u32,
}

impl Default for Look {
    fn default() -> Self {
        Look { options: 3, deals: 3, turns: 1, chance: 8, sure: 92, budget: 300 }
    }
}

impl Look {
    /// `deals=6,turns=2`: the default with those changed. `None` for a
    /// name it does not know or a size of zero.
    fn parse(text: &str) -> Option<Look> {
        let mut look = Look::default();
        for part in text.split(',') {
            let (key, value) = part.split_once('=')?;
            let value: u32 = value.parse().ok()?;
            let slot = match key {
                "options" => &mut look.options,
                "deals" => &mut look.deals,
                "turns" => &mut look.turns,
                "chance" => &mut look.chance,
                "sure" => &mut look.sure,
                "budget" => &mut look.budget,
                _ => return None,
            };
            *slot = value;
        }
        (look.options >= 2 && look.deals >= 1 && look.turns >= 1 && look.sure <= 100).then_some(look)
    }
}

/// `net:FILE`, `net-sample:FILE` and `net-look:FILE`: the file and how
/// the pilot picks.
pub fn parse(name: &str) -> Option<(&str, Mode)> {
    let (path, mode) = if let Some(path) = name.strip_prefix("net:") {
        (path, Mode::Best)
    } else if let Some(path) = name.strip_prefix("net-sample:") {
        (path, Mode::Sample)
    } else if let Some(path) = name.strip_prefix("net-look:") {
        (path, Mode::Look(Look::default()))
    } else {
        let (size, path) = name.strip_prefix("net-look@")?.split_once(':')?;
        (path, Mode::Look(Look::parse(size)?))
    };
    (!path.is_empty()).then_some((path, mode))
}

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// What the network did at a decision.
pub struct Act {
    pub choice: ChoiceId,
    /// Log of the chance it gave the option it took.
    pub logp: f32,
    pub value: f32,
}

pub struct NetAgent {
    model: Arc<Model>,
    mode: Mode,
    rng: u64,
    /// Stops a free ability from being repeated without end, as for the
    /// stock agents: with cards it never trained on, the network can
    /// score "activate" highest every time it is asked.
    guard: ActivationGuard,
    /// Lookaheads made this game.
    looks: u32,
}

/// Decisions, for each turn of its horizon, after which an imagined game
/// is scored where it stands.
const LOOK_CAP: u32 = 400;

impl NetAgent {
    pub fn new(model: Arc<Model>, mode: Mode, seed: u64) -> Self {
        NetAgent { model, mode, rng: mix(seed ^ 0x6e65_74), guard: ActivationGuard::default(), looks: 0 }
    }

    /// A pilot by name, once `check` has read the file. `None` for a name
    /// that is not a network's or a file that does not read.
    pub fn by_name(name: &str, seed: u64) -> Option<NetAgent> {
        let (path, mode) = parse(name)?;
        cached(path).map(|m| NetAgent::new(m, mode, seed))
    }

    pub fn act(&mut self, e: &Enc) -> Act {
        let s = self.model.forward(e);
        let max = s.logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let exp: Vec<f32> = s.logits.iter().map(|l| (l - max).exp()).collect();
        let total: f32 = exp.iter().sum();
        let pick = if self.mode == Mode::Sample {
            self.rng = mix(self.rng);
            let mut r = (self.rng >> 40) as f32 / (1u64 << 24) as f32 * total;
            // Rounding can leave `r` past the last option: then the
            // likeliest one, never one with no chance.
            let mut pick = exp.iter().enumerate().fold((0, f32::MIN), |best, (i, x)| if *x > best.1 { (i, *x) } else { best }).0;
            for (i, x) in exp.iter().enumerate() {
                if r < *x {
                    pick = i;
                    break;
                }
                r -= x;
            }
            pick
        } else {
            exp.iter().enumerate().fold((0, f32::MIN), |best, (i, x)| if *x > best.1 { (i, *x) } else { best }).0
        };
        Act { choice: pick as ChoiceId, logp: (exp[pick] / total).ln().max(-30.0), value: s.value }
    }
}

impl NetAgent {
    /// The network's own lookahead. Each option it gives a real chance is
    /// tried in copies of the game with the hidden cards dealt afresh
    /// (`Engine::determinize`, so nothing hidden is read): the network
    /// plays both seats, taking its best-scored option, until this seat's
    /// next turn begins, and its value for that position is the option's
    /// score. Every option meets the same deals. `None` where it does not
    /// look: a decision in the middle of an event, which can't be dealt
    /// afresh, or one the network is sure of.
    fn look(&mut self, size: Look, engine: &Engine, d: &Decision) -> Option<ChoiceId> {
        if engine.mid_decision() || self.looks >= size.budget {
            return None;
        }
        let me = d.player;
        let state = engine.state();
        let s = self.model.forward(&encode(state, d));
        let max = s.logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let exp: Vec<f32> = s.logits.iter().map(|l| (l - max).exp()).collect();
        let total: f32 = exp.iter().sum();
        let mut cands: Vec<(usize, f32)> = exp.iter().enumerate().map(|(i, x)| (i, x / total)).filter(|(_, p)| *p * 100.0 >= size.chance as f32).collect();
        cands.sort_by(|a, b| b.1.total_cmp(&a.1));
        cands.truncate(size.options as usize);
        if cands.len() < 2 || cands[0].1 * 100.0 >= size.sure as f32 {
            return None;
        }
        let stop_turn = state.turn_number + if state.active_player == me { 2 } else { 1 } + 2 * (size.turns - 1);
        // An option the guard would refuse is not worth a look.
        cands.retain(|(i, _)| self.guard.allows(state, &d.options[*i]));
        if cands.len() < 2 {
            return None;
        }
        self.looks += 1;
        let mut sums = vec![0.0f32; cands.len()];
        let mut deals = 0u32;
        for _ in 0..size.deals {
            self.rng = mix(self.rng);
            let mut base = engine.clone();
            base.determinize(me, self.rng);
            let StepResult::Decision(root) = base.current() else { continue };
            if root.player != me || std::mem::discriminant(&root.kind) != std::mem::discriminant(&d.kind) {
                continue;
            }
            let root = root.clone();
            // A deal counts only when every option can be played in it, so
            // that all of them are scored on the same deals. An option can
            // go missing when it names a card this seat knows but the deal
            // moved (the top of a library it may look at).
            let mut values = Vec::with_capacity(cands.len());
            for (i, _) in &cands {
                let Some(c) = root.options.iter().position(|c| *c == d.options[*i]) else { break };
                let mut sim = base.clone();
                if sim.step(c as ChoiceId).is_err() {
                    break;
                }
                values.push(self.imagine(sim, me, stop_turn, LOOK_CAP * size.turns));
            }
            if values.len() == cands.len() {
                for (k, v) in values.into_iter().enumerate() {
                    sums[k] += v;
                }
                deals += 1;
            }
        }
        if deals == 0 {
            return None;
        }
        let mut best: Option<(usize, f32)> = None;
        for (k, (i, _)) in cands.iter().enumerate() {
            let v = sums[k] / deals as f32;
            // First come the options the network likes more: a near tie stays with them.
            if best.is_none_or(|(_, top)| v > top + 0.02) {
                best = Some((*i, v));
            }
        }
        best.map(|(i, _)| i as ChoiceId)
    }

    /// Play `sim` on with the network in both seats until `stop_turn`
    /// begins or the game ends; the result for `me`, from -1 to 1.
    fn imagine(&self, mut sim: Engine, me: PlayerId, stop_turn: u32, cap: u32) -> f32 {
        let mut guard = ActivationGuard::default();
        for _ in 0..cap {
            let d = match sim.current() {
                StepResult::Over(GameResult::Win { winner }) => return if *winner == me { 1.0 } else { -1.0 },
                StepResult::Over(GameResult::Draw) => return 0.0,
                StepResult::Decision(d) => d,
            };
            let at_stop = sim.state().turn_number >= stop_turn;
            let c = if d.options.len() < 2 && !at_stop {
                0
            } else {
                let s = self.model.forward(&encode(sim.state(), d));
                if at_stop {
                    return if d.player == me { s.value } else { -s.value };
                }
                let state = sim.state();
                let c = s.logits.iter().enumerate().filter(|(i, _)| guard.allows(state, &d.options[*i])).fold((0, f32::MIN), |best, (i, x)| if *x > best.1 { (i, *x) } else { best }).0;
                guard.note(&d.options[c]);
                c as ChoiceId
            };
            if sim.step(c).is_err() {
                return 0.0;
            }
        }
        match sim.current() {
            StepResult::Decision(d) => {
                let s = self.model.forward(&encode(sim.state(), d));
                if d.player == me { s.value } else { -s.value }
            }
            StepResult::Over(_) => 0.0,
        }
    }
}

impl Agent for NetAgent {
    fn choose(&mut self, state: &GameState, d: &Decision) -> ChoiceId {
        if d.options.len() < 2 {
            return 0;
        }
        self.act(&encode(state, d)).choice
    }

    fn choose_in(&mut self, engine: &Engine, d: &Decision) -> ChoiceId {
        if d.options.len() < 2 {
            return 0;
        }
        let state = engine.state();
        let looked = if let Mode::Look(size) = self.mode { self.look(size, engine, d) } else { None };
        let mut c = looked.unwrap_or_else(|| self.act(&encode(state, d)).choice);
        if !self.guard.allows(state, &d.options[c as usize]) {
            // The best-scored option that is still allowed.
            let s = self.model.forward(&encode(state, d));
            let guard = &mut self.guard;
            c = s.logits.iter().enumerate().filter(|(i, _)| guard.allows(state, &d.options[*i])).fold((0, f32::MIN), |best, (i, x)| if *x > best.1 { (i, *x) } else { best }).0 as ChoiceId;
        }
        self.guard.note(&d.options[c as usize]);
        c
    }
}

/// Read the weights a pilot name asks for. `by_name` has no card pool to
/// hand and a weights file names cards, so it plays only files read here
/// first: every command checks its pilots before any game.
pub fn check(name: &str, pool: &CardPool) -> Result<(), String> {
    let (path, _) = parse(name).ok_or_else(|| format!("{name} is not a network pilot"))?;
    model(path, pool).map(|_| ())
}

/// The hash of the weights a pilot name plays with.
pub fn file_hash(name: &str, pool: &CardPool) -> Option<String> {
    let (path, _) = parse(name)?;
    model(path, pool).ok().map(|m| m.hash.clone())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use antikythera_core::engine::GameConfig;

    pub const DECKS: [&str; 2] = ["../harness/decks/meta-2026-12-14/mono-green-landfall.txt", "../harness/decks/meta-2026-12-14/dimir-midrange.txt"];

    /// A weights file with small made-up weights, for tests: every layer
    /// filled from a counter, so the scores differ from option to option.
    pub fn made_up_weights(tag: &str) -> String {
        let d = Dims { emb: 4, elem: 8, hidden: 16, opt: 12, opt2: 6 };
        let vocab = vec!["Forest".to_string(), "Island".to_string()];
        let head = serde_json::json!({"dims": d, "vocab": vocab, "ng": NG, "ns": NS, "ni": NI, "nk": NK, "nn": NN, "groups": GROUPS});
        let mut bytes = serde_json::to_vec(&head).unwrap();
        bytes.push(b'\n');
        let mut z = 7u64;
        let layers = [(3, d.emb), (NS + NI + d.emb, d.elem), (NG + (GROUPS + 1) * d.elem, d.hidden), (d.hidden, d.hidden), (d.hidden, 1), (NK + NN + 3 * d.elem + d.hidden, d.opt), (d.opt, d.opt2), (d.opt2, 1)];
        for (ins, outs) in layers {
            for _ in 0..ins * outs + outs {
                z = mix(z);
                let w = ((z >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.2;
                bytes.extend(w.to_le_bytes());
            }
        }
        let path = std::env::temp_dir().join(format!("hillsim-net-{}-{tag}.bin", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path.display().to_string()
    }

    /// The network must not be shown what its seat can't see. Dealing the
    /// hidden cards afresh (the other hand, both libraries' order) at any
    /// decision of a game leaves what it is shown exactly as it was.
    #[test]
    fn what_the_network_is_shown_does_not_depend_on_hidden_cards() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let decks: Vec<_> = DECKS.iter().map(|p| crate::study::load_deck(&pool, std::path::Path::new(p)).unwrap()).collect();
        let mut checked = 0;
        for seed in 0..6u64 {
            let config = GameConfig { decks: vec![decks[(seed % 2) as usize].md.main.clone(), decks[1].md.main.clone()], starting_life: 20, seed, logging: false, ..GameConfig::default() };
            let mut engine = Engine::new(pool.clone(), &config);
            let mut pilots = [crate::pilot::by_name("skilled-fast", 1).unwrap(), crate::pilot::by_name("skilled-fast", 2).unwrap()];
            for step in 0..4000u64 {
                let d = match engine.current() {
                    StepResult::Decision(d) => d.clone(),
                    StepResult::Over(_) => break,
                };
                if d.options.len() >= 2 {
                    let shown = encode(engine.state(), &d);
                    assert_eq!(shown.opts.len(), d.options.len());
                    let mut other = engine.clone();
                    other.determinize(d.player, mix(seed * 7919 + step));
                    // The deal has to have changed something for the check to mean anything.
                    let opp = engine.state().opponent(d.player);
                    let cards = |e: &Engine| e.state().player(opp).hand.iter().map(|id| e.state().objects[*id].card).collect::<Vec<_>>();
                    if cards(&engine) != cards(&other) {
                        checked += 1;
                    }
                    assert_eq!(shown, encode(other.state(), &d), "seed {seed} decision {step} ({:?})", d.kind);
                }
                let c = pilots[d.player.index()].choose_in(&engine, &d);
                engine.step(c).unwrap();
            }
        }
        assert!(checked > 200, "only {checked} decisions with another hand dealt");
    }

    /// With any weights the pilot answers every decision of whole games
    /// with one of the options it was given, the same way from the same
    /// seed, and a file written for another encoding is refused.
    #[test]
    fn a_lookahead_name_sets_its_size_or_is_refused() {
        assert_eq!(parse("net-look:w.bin"), Some(("w.bin", Mode::Look(Look::default()))));
        let sized = Look { deals: 6, turns: 2, ..Look::default() };
        assert_eq!(parse("net-look@deals=6,turns=2:w.bin"), Some(("w.bin", Mode::Look(sized))));
        for bad in ["net-look@deals=0:w.bin", "net-look@depth=2:w.bin", "net-look@deals:w.bin", "net-look@deals=2", "net-look@options=1:w.bin", "net-look@:w.bin"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_network_pilot_plays_whole_games() {
        let pool = Arc::new(antikythera_dsl::builtin_pool());
        let path = made_up_weights("plays");
        for name in [format!("net:{path}"), format!("net-sample:{path}"), format!("net-look:{path}"), format!("net-look@deals=2,turns=2,options=4:{path}")] {
            crate::pilot::check(&name, &pool).unwrap();
            assert!(crate::pilot::identity(&name, &pool).contains(" weights "));
            let decks: Vec<_> = DECKS.iter().map(|p| crate::study::load_deck(&pool, std::path::Path::new(p)).unwrap()).collect();
            let play = |seed: u64| {
                let config = GameConfig { decks: vec![decks[0].md.main.clone(), decks[1].md.main.clone()], starting_life: 20, seed, logging: false, ..GameConfig::default() };
                let mut engine = Engine::new(pool.clone(), &config);
                let mut pilots = [crate::pilot::by_name(&name, 1).unwrap(), crate::pilot::by_name("skilled-fast", 2).unwrap()];
                for _ in 0..6000 {
                    let d = match engine.current() {
                        StepResult::Decision(d) => d.clone(),
                        StepResult::Over(_) => break,
                    };
                    let c = pilots[d.player.index()].choose_in(&engine, &d);
                    assert!((c as usize) < d.options.len());
                    engine.step(c).unwrap();
                }
                engine.history().to_vec()
            };
            for seed in 0..4 {
                assert_eq!(play(seed), play(seed));
            }
        }
        std::fs::remove_file(&path).unwrap();
        assert!(crate::pilot::check("net:/no/such/weights.bin", &pool).is_err());
        let other = std::env::temp_dir().join(format!("hillsim-net-{}-other.bin", std::process::id()));
        std::fs::write(&other, "{\"dims\":{\"emb\":4,\"elem\":8,\"hidden\":16,\"opt\":12,\"opt2\":6},\"vocab\":[],\"ng\":1,\"ns\":1,\"ni\":1,\"nk\":1,\"nn\":1,\"groups\":1}\n").unwrap();
        let refused = crate::pilot::check(&format!("net:{}", other.display()), &pool).unwrap_err();
        std::fs::remove_file(&other).unwrap();
        assert!(refused.contains("another encoding"), "{refused}");
    }
}
