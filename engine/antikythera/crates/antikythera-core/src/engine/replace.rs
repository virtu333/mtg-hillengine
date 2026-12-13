//! Replacement and prevention effects (CR 614–616): stage 1 of the event
//! pipeline (design §4.5). An event that is about to happen is a
//! [`Proposed`]; before it is performed, every applicable replacement or
//! prevention effect gets one chance to modify it (CR 614.5), the affected
//! player choosing the order when several apply (CR 616.1). The result is
//! zero or more events that happen instead (CR 614.6), each of which goes
//! through the same process for effects that have not yet applied
//! (CR 616.2).
//!
//! Effects come from three places: static abilities of permanents on the
//! battlefield, read from current characteristics (so Humility removes
//! Phantom Tiger's shield); the "enters with" abilities of the permanent
//! that is entering (CR 614.1c); and effects stored by resolved spells
//! (`GameState::replacements`: Fog, damage shields).
//!
//! Replacement and performance interleave: when one event becomes several
//! (draw two instead of one), each happens, with its own replacement
//! check, before the next is considered (CR 614.11a).
//!
//! The choice of CR 616.1 happens in the middle of applying an event, where
//! the engine cannot pause. `choose_mid` records the question and lets a
//! default stand; the `Engine` then rolls the action back and replays it
//! with the player's answer (see `Engine::advance`). If no snapshot was
//! taken because no choice looked possible, the default stands for good.

use smallvec::{SmallVec, smallvec};

use super::casting::EffectCtx;
use crate::card::{
    AbilityDef, AbilityId, Affects, CardRef, CounterKind, Keyword, ObjFilter, RedirectTo,
    Replacement, ReplacementAbility, Replaces, RuleKind, Who,
};
use crate::decision::{Choice, Decision, DecisionKind};
use crate::event::Event;
use crate::ids::{ObjId, PlayerId};
use crate::state::{Chosen, GameState, LossReason, Target, Zone};

/// How a permanent enters the battlefield, as modified by replacement
/// effects (CR 614.1c, 614.12).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // independent ways of entering
pub(crate) struct Enter {
    pub tapped: bool,
    pub counters: Option<(CounterKind, u32)>,
    /// Counters of a second kind ("two +1/+1 counters and a trample
    /// counter", Voidpouncer).
    pub more: Option<(CounterKind, u32)>,
    /// Riot's haste was chosen (CR 702.136a).
    pub haste: bool,
    /// "This creature enters prepared." (CR 722.3a).
    pub prepared: bool,
    /// "instead it enters tapped and attacking" (Kira Nerys, Firebrand;
    /// CR 506.3a).
    pub attacking: bool,
    /// Ninjutsu's "tapped and attacking" (CR 702.49c): attacking this,
    /// already as it enters, so an intervening "if it's attacking" of its
    /// enters trigger holds (Thousand-Faced Shadow).
    pub attacking_at: Option<Target>,
    /// The counters it enters with by its own rules (a planeswalker's
    /// loyalty, a Saga's lore counter, modular's +1/+1 counters, ...),
    /// doubled this many times and then `plus` added to each kind, by
    /// replacements of counters of any kind (Doubling Season, CR 122.6).
    pub intrinsic_doubled: u8,
    pub intrinsic_plus: u8,
    /// Then halved, rounded down, this many times (Vorinclex, Monstrous
    /// Raider: an opponent's planeswalker's loyalty).
    pub intrinsic_halved: u8,
}

impl Enter {
    /// `n` more counters of `kind`: with those of the same kind already,
    /// else in the first free slot (a third kind is not kept).
    pub(crate) fn add_counters(self, kind: CounterKind, n: u32) -> Self {
        match (self.counters, self.more) {
            (None, _) => Enter {
                counters: Some((kind, n)),
                ..self
            },
            (Some((k, m)), _) if k == kind => Enter {
                counters: Some((k, m + n)),
                ..self
            },
            (_, None) => Enter {
                more: Some((kind, n)),
                ..self
            },
            (_, Some((k, m))) if k == kind => Enter {
                more: Some((k, m + n)),
                ..self
            },
            _ => self,
        }
    }
}

/// An event that is about to happen and may still be replaced.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Proposed {
    Damage {
        source: ObjId,
        target: Target,
        amount: u32,
        combat: bool,
    },
    GainLife {
        player: PlayerId,
        amount: u32,
    },
    /// A player would lose life (not by paying it).
    LoseLife {
        player: PlayerId,
        amount: u32,
    },
    Draw {
        player: PlayerId,
    },
    ZoneChange {
        obj: ObjId,
        to: Zone,
        to_top: bool,
        /// Controller once on the battlefield (the owner elsewhere).
        controller: PlayerId,
        enter: Enter,
    },
    AddCounters {
        obj: ObjId,
        kind: CounterKind,
        n: u32,
    },
    /// `obj` would be destroyed (CR 701.7); `regenerate` is false for "it
    /// can't be regenerated".
    Destroy {
        obj: ObjId,
        regenerate: bool,
        /// Destroyed by a state-based action (lethal damage, deathtouch),
        /// not as the result of an effect: shield counters don't apply
        /// (CR 122.1c).
        by_rule: bool,
    },
}

impl Proposed {
    /// An event of nothing does not happen at all (CR 120.8, 614.7a).
    fn is_nothing(&self) -> bool {
        matches!(
            self,
            Proposed::Damage { amount: 0, .. }
                | Proposed::GainLife { amount: 0, .. }
                | Proposed::LoseLife { amount: 0, .. }
                | Proposed::AddCounters { n: 0, .. }
        )
    }

    /// The player who chooses among several applicable effects (CR 616.1):
    /// the affected player, or the affected object's controller.
    fn affected_player(&self, state: &GameState) -> PlayerId {
        let controller_of = |id: ObjId| {
            state
                .objects
                .get(id)
                .map_or(state.active_player, |o| o.controller)
        };
        match self {
            Proposed::Damage {
                target: Target::Player(p),
                ..
            }
            | Proposed::GainLife { player: p, .. }
            | Proposed::LoseLife { player: p, .. }
            | Proposed::Draw { player: p } => *p,
            Proposed::Damage {
                target: Target::Object(id),
                ..
            }
            | Proposed::AddCounters { obj: id, .. }
            | Proposed::Destroy { obj: id, .. } => controller_of(*id),
            Proposed::ZoneChange {
                obj, controller, ..
            } => {
                if state
                    .objects
                    .get(*obj)
                    .is_some_and(|o| o.zone == Zone::Battlefield)
                {
                    controller_of(*obj)
                } else {
                    *controller
                }
            }
        }
    }
}

/// Identity of a replacement effect, so that each applies once per event
/// (CR 614.5).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Key {
    Ability {
        source: ObjId,
        ability: AbilityId,
    },
    Stored(usize),
    /// The shield counters on a permanent (CR 122.1c): one replacement of
    /// its destruction and one prevention of damage dealt to it.
    Shield(ObjId),
}

/// What a stored effect was locked to as it was created: the spell's
/// target (CR 611.2c) and the damage source its controller chose
/// (CR 609.7a). Static abilities have neither.
#[derive(Copy, Clone, Default)]
struct Lock {
    target: Option<Target>,
    chosen: Option<ObjId>,
}

/// A replacement effect that applies to the event under consideration.
struct Candidate {
    key: Key,
    def: CardRef,
    source: ObjId,
    controller: PlayerId,
    ability: ReplacementAbility,
}

/// What an applied effect made of the event.
enum Outcome {
    /// The event, modified; other effects may still apply.
    Event(Proposed),
    /// Several events instead (CR 614.6).
    Events(SmallVec<[Proposed; 2]>),
    /// The event does not happen.
    Nothing,
    /// The event, then its player shuffles their library (a card shuffled
    /// into its owner's library instead, CR 701.20a).
    ThenShuffle(Proposed, PlayerId),
}

type Applied = SmallVec<[Key; 4]>;

impl GameState {
    // ----- the pipeline --------------------------------------------------------------

    /// Propose an event: replacement and prevention effects apply (stage 1),
    /// then whatever remains happens (stage 2, `perform`) and triggers are
    /// detected as each resulting event is emitted (stage 3). For zone
    /// changes, the new object's id.
    #[inline]
    pub(super) fn propose(&mut self, ev: Proposed) -> Option<ObjId> {
        if !self.replaceable(&ev) {
            return self.perform(ev);
        }
        self.propose_replaceable(ev)
    }

    #[inline(never)]
    fn propose_replaceable(&mut self, ev: Proposed) -> Option<ObjId> {
        let mut applied = Applied::new();
        self.propose_with(ev, &mut applied)
    }

    /// Cheap gate: could anything replace `ev`?
    #[inline]
    fn replaceable(&self, ev: &Proposed) -> bool {
        if self.replacement_sources > 0 || !self.replacements.is_empty() {
            return true;
        }
        match ev {
            Proposed::ZoneChange {
                obj,
                to: Zone::Battlefield,
                ..
            } => self.objects.get(*obj).is_some_and(|o| {
                self.flags_of(o)
                    .has(crate::card::DefFlags::MODIFIES_ENTERING_FLAG)
            }),
            // "If this card would be put into a graveyard from anywhere"
            // functions in every zone (CR 113.6b).
            Proposed::ZoneChange {
                obj,
                to: Zone::Graveyard,
                ..
            } => self
                .objects
                .get(*obj)
                .is_some_and(|o| self.flags_of(o).has_replacements()),
            // CR 122.1c: a shield counter on the damaged or destroyed
            // permanent.
            Proposed::Damage { .. } | Proposed::Destroy { .. } => Self::shield_object(ev)
                .and_then(|id| self.objects.get(id))
                .is_some_and(|o| o.counters(CounterKind::Shield) > 0),
            _ => false,
        }
    }

    fn propose_with(&mut self, mut ev: Proposed, applied: &mut Applied) -> Option<ObjId> {
        // CR 607.2a: a card a static "instead exile it" exiles is linked to
        // the permanent whose card refers to "cards exiled with" it (The
        // Darkness Crystal).
        let mut link: Option<ObjId> = None;
        loop {
            if ev.is_nothing() {
                return None;
            }
            let candidates = self.candidates(&ev, applied);
            if candidates.is_empty() {
                let new = self.perform(ev);
                if let (Some(src), Some(new)) = (link, new)
                    && self.objects.get(new).is_some_and(|o| o.zone == Zone::Exile)
                {
                    self.link_exile(src, new, false);
                }
                return new;
            }
            // CR 616.1: the affected player chooses which applies next;
            // a permanent's own "enters tapped" and "enters with counters"
            // give the same result in either order ("This land enters
            // tapped with two depletion counters on it").
            let i = if candidates.len() == 1 || Self::commute(&candidates) {
                0
            } else {
                let player = ev.affected_player(self);
                self.choose_replacement(player, &candidates)
            };
            let chosen = &candidates[i];
            applied.push(chosen.key);
            // "you may ... instead": declined, the effect doesn't apply to
            // this event (it has had its chance, CR 614.5).
            if chosen.ability.may
                && self.choose_mid(
                    chosen.controller,
                    DecisionKind::YouMay { def: chosen.def },
                    vec![Choice::Accept, Choice::Decline],
                ) != 0
            {
                continue;
            }
            // "The next time ... enter this turn": used by this event (and
            // the others before priority, `ReplacementEffect::next_batch`).
            if let Key::Stored(k) = chosen.key
                && let Some(e) = self.replacements.get_mut(k)
                && e.next_batch
            {
                e.remaining = 0;
            }
            if chosen.ability.replacement == Replacement::Instead(Zone::Exile)
                && matches!(chosen.key, Key::Ability { .. })
                && self
                    .objects
                    .get(chosen.source)
                    .is_some_and(|o| self.pool.get(o.def).links_exile)
            {
                link = Some(chosen.source);
            }
            match self.apply_replacement(chosen, ev) {
                Outcome::Event(e) => ev = e,
                Outcome::Events(events) => {
                    // Each happens in turn (CR 614.11a). Effects already
                    // applied get no second chance at the events that replace
                    // this one (CR 614.5); others may now apply (CR 616.2).
                    let mut last = None;
                    for e in events {
                        let mut a = applied.clone();
                        last = self.propose_with(e, &mut a).or(last);
                    }
                    return last;
                }
                Outcome::Nothing => return None,
                Outcome::ThenShuffle(e, p) => {
                    let mut a = applied.clone();
                    let new = self.propose_with(e, &mut a);
                    self.shuffle_library(p);
                    return new;
                }
            }
        }
    }
}

/// A token-creation replacement found: (source definition, replacement,
/// creature tokens only, artifact tokens only, the source object).
type FoundTokenReplacement = (CardRef, Replacement, bool, (bool, bool), ObjId);

impl GameState {
    /// The tokens to create when `n` tokens of `def` would be created under
    /// `p`'s control (CR 111.1, 614.1a): "twice that many of those tokens"
    /// (Parallel Lives), "those tokens plus a 1/1 green Frog creature
    /// token" (Quina). One event per effect: each applicable static
    /// ability of a permanent `p` controls applies once. Of the orders the
    /// player may choose (CR 616.1), the added tokens come first, so a
    /// doubling effect doubles them too.
    /// Count a coin-flipping instruction of `p`'s (`TurnEvent::CoinFlips`)
    /// and say whether its coins come up heads and are won: "The first
    /// time you flip one or more coins each turn, those coins come up
    /// heads and you win those flips." (Edgar, King of Figaro; CR 705,
    /// 614.1a), only `p`'s first such instruction of the turn, even one
    /// before the replacement's source arrived.
    pub(super) fn first_flips_won(&mut self, p: PlayerId) -> bool {
        let first =
            self.turn_log.tally[crate::card::TurnEvent::CoinFlips as usize][p.index().min(3)] == 0;
        self.log_event(crate::card::TurnEvent::CoinFlips, p, 1);
        if !first || self.replacement_sources == 0 {
            return false;
        }
        let granted = self.grant_sources > 0;
        self.battlefield.iter().any(|id| {
            let o = &self.objects[*id];
            o.controller == p
                && (granted || self.flags_of(o).has_replacements())
                && self.characteristics(*id).is_some_and(|c| {
                    c.abilities.iter().any(|a| {
                        matches!(
                            self.pool.ability(*a),
                            AbilityDef::Replacement(ReplacementAbility {
                                replaces: Replaces::FlipCoins,
                                replacement: Replacement::WinFirstFlips,
                                ..
                            })
                        )
                    })
                })
        })
    }

    /// Whether extra turns are skipped instead of begun ("If a player
    /// would begin an extra turn, that player skips that turn instead.",
    /// Ugin's Nexus).
    pub(super) fn extra_turns_skipped(&self) -> bool {
        if self.replacement_sources == 0 {
            return false;
        }
        let granted = self.grant_sources > 0;
        self.battlefield.iter().any(|id| {
            let o = &self.objects[*id];
            (granted || self.flags_of(o).has_replacements())
                && self.characteristics(*id).is_some_and(|c| {
                    c.abilities.iter().any(|a| {
                        matches!(
                            self.pool.ability(*a),
                            AbilityDef::Replacement(ReplacementAbility {
                                replaces: Replaces::BeginExtraTurn,
                                ..
                            })
                        )
                    })
                })
        })
    }

    /// How many times each proliferation of `p`'s happens (CR 701.27,
    /// 614.1a): twice for each "If you would proliferate, proliferate
    /// twice instead." (Tekuthal, Inquiry Dominus) `p` controls.
    pub(super) fn proliferate_factor(&self, p: PlayerId) -> u32 {
        if self.replacement_sources == 0 {
            return 1;
        }
        let granted = self.grant_sources > 0;
        let mut factor = 1u32;
        for id in &self.battlefield {
            let o = &self.objects[*id];
            if o.controller != p || (!granted && !self.flags_of(o).has_replacements()) {
                continue;
            }
            let Some(c) = self.characteristics(*id) else {
                continue;
            };
            for a in &c.abilities {
                if matches!(
                    self.pool.ability(*a),
                    AbilityDef::Replacement(ReplacementAbility {
                        replaces: Replaces::Proliferate,
                        replacement: Replacement::Double,
                        ..
                    })
                ) {
                    factor = factor.saturating_mul(2).min(1 << 10);
                }
            }
        }
        factor
    }

    /// One coin `p` flips (CR 705): heads (or a won call) half the time.
    /// "If you would flip a coin, instead flip two coins and ignore one."
    /// (Krark's Thumb): each such ability `p` controls doubles the coins
    /// flipped, and `p` chooses which to keep when they differ (CR 705.3:
    /// `YouMay` naming the Thumb, `Accept` keeping heads or the won flip,
    /// `Decline` tails or the lost one).
    pub(super) fn flip_one_coin(&mut self, p: PlayerId) -> bool {
        let thumbs = if self.replacement_sources == 0 {
            0
        } else {
            let granted = self.grant_sources > 0;
            self.battlefield
                .iter()
                .filter(|id| {
                    let o = &self.objects[**id];
                    o.controller == p && (granted || self.flags_of(o).has_replacements())
                })
                .map(|id| {
                    self.characteristics(*id).map_or(0, |c| {
                        c.abilities
                            .iter()
                            .filter(|a| {
                                matches!(
                                    self.pool.ability(**a),
                                    AbilityDef::Replacement(ReplacementAbility {
                                        replaces: Replaces::FlipCoins,
                                        replacement: Replacement::FlipTwoIgnoreOne,
                                        ..
                                    })
                                )
                            })
                            .count()
                    })
                })
                .sum::<usize>()
        };
        let coins = 1u32 << thumbs.min(10);
        let (mut heads, mut tails) = (false, false);
        for _ in 0..coins {
            if rand::Rng::random_bool(&mut self.rng, 0.5) {
                heads = true;
            } else {
                tails = true;
            }
        }
        if heads && tails {
            let def = self
                .battlefield
                .iter()
                .find(|id| {
                    self.objects[**id].controller == p
                        && self.characteristics(**id).is_some_and(|c| {
                            c.abilities.iter().any(|a| {
                                matches!(
                                    self.pool.ability(*a),
                                    AbilityDef::Replacement(ReplacementAbility {
                                        replacement: Replacement::FlipTwoIgnoreOne,
                                        ..
                                    })
                                )
                            })
                        })
                })
                .map(|id| self.objects[*id].def);
            if let Some(def) = def {
                let options = vec![Choice::Accept, Choice::Decline];
                return options.get(self.choose_mid(
                    p,
                    DecisionKind::YouMay { def },
                    options.clone(),
                )) == Some(&Choice::Accept);
            }
        }
        heads
    }

    #[allow(clippy::too_many_lines)] // one arm per kind of replacement
    pub(super) fn tokens_to_create(
        &mut self,
        p: PlayerId,
        def: CardRef,
        n: u32,
    ) -> SmallVec<[(CardRef, u32); 2]> {
        let mut out: SmallVec<[(CardRef, u32); 2]> = smallvec![(def, n)];
        if n == 0 {
            return out;
        }
        // "The first time you would create one or more tokens each turn"
        // (`Replacement::CopiesOfAttached`).
        let first = self.turn_log.tally[crate::card::TurnEvent::TokenEvents as usize]
            [p.index().min(3)]
            == 0;
        self.log_event(crate::card::TurnEvent::TokenEvents, p, 1);
        if self.replacement_sources == 0 && self.replacements.is_empty() {
            return out;
        }
        // (source, replacement, creature tokens only, artifact tokens only,
        // the source object)
        let mut found: SmallVec<[FoundTokenReplacement; 2]> = SmallVec::new();
        let granted = self.grant_sources > 0;
        if self.replacement_sources > 0 {
            for id in &self.battlefield {
                let o = &self.objects[*id];
                if o.controller != p || (!granted && !self.flags_of(o).has_replacements()) {
                    continue;
                }
                let Some(c) = self.characteristics(*id) else {
                    continue;
                };
                for ability in c.abilities.iter().copied() {
                    if let AbilityDef::Replacement(ReplacementAbility {
                        replaces:
                            Replaces::CreateTokens {
                                creature,
                                artifact,
                                treasure,
                                ..
                            },
                        replacement,
                        ..
                    }) = self.pool.ability(ability)
                    {
                        found.push((o.def, *replacement, *creature, (*artifact, *treasure), *id));
                    }
                }
            }
        }
        // "Until end of turn, if one or more tokens would be created under
        // your control, twice that many of those tokens are created
        // instead." (Kaya, Geist Hunter): an effect a resolved spell or
        // ability created (CR 614.3), its controller's.
        for e in &self.replacements {
            if e.controller != p {
                continue;
            }
            if let Replaces::CreateTokens {
                creature,
                artifact,
                treasure,
                ..
            } = e.ability.replaces
                && !matches!(e.ability.replacement, Replacement::CopiesOfAttached { .. })
                && let Some(source) = e.source
            {
                found.push((
                    e.def,
                    e.ability.replacement,
                    creature,
                    (artifact, treasure),
                    source,
                ));
            }
        }
        if found.is_empty() {
            return out;
        }
        let covers = |state: &GameState, d: CardRef, creature: bool, kind: (bool, bool)| {
            let (artifact, treasure) = kind;
            let def = state.pool.get(d);
            (!creature || def.types.contains(crate::card::CardType::Creature))
                && (!artifact || def.types.contains(crate::card::CardType::Artifact))
                && (!treasure || def.subtypes.iter().any(|s| &**s == "Treasure"))
        };
        if !found
            .iter()
            .any(|(_, _, c, a, _)| covers(self, def, *c, *a))
        {
            return out;
        }
        // Tokens instead of others first, then added tokens, then doubling
        // (the player's order, CR 616.1, is fixed here).
        found.sort_by_key(|(_, r, _, _, _)| match r {
            Replacement::TokensInstead { .. } | Replacement::CopiesOfAttached { .. } => 0,
            Replacement::Double | Replacement::Triple => 2,
            _ => 1,
        });
        for (by, r, creature, artifact, source) in found {
            let total: u32 = out
                .iter()
                .filter(|(d, _)| covers(self, *d, creature, artifact))
                .map(|(_, k)| *k)
                .sum();
            if total == 0 {
                continue;
            }
            match r {
                Replacement::Double | Replacement::Triple => {
                    let by = if r == Replacement::Triple { 3 } else { 2 };
                    for (d, k) in &mut out {
                        if covers(self, *d, creature, artifact) {
                            *k = k.saturating_mul(by);
                        }
                    }
                }
                Replacement::PlusToken { token, that_many } => {
                    out.push((token, if that_many { total } else { 1 }));
                }
                Replacement::TokensInstead { token } => {
                    for (d, _) in &mut out {
                        if covers(self, *d, creature, artifact) {
                            *d = token;
                        }
                    }
                }
                // "you may instead create that many tokens that are copies
                // of enchanted permanent": the copies are of its copiable
                // values' definition (CR 707.2; a copy exception it has is
                // not carried over).
                Replacement::CopiesOfAttached { creature: needs } => {
                    let Some(host) = self.objects[source]
                        .attached_to
                        .filter(|h| {
                            self.objects
                                .get(*h)
                                .is_some_and(|o| o.zone == Zone::Battlefield)
                        })
                        .filter(|h| {
                            !needs || self.characteristics(*h).is_some_and(|c| c.is_creature())
                        })
                    else {
                        continue;
                    };
                    if !first
                        || self.choose_mid(
                            p,
                            DecisionKind::YouMay { def: by },
                            vec![Choice::Accept, Choice::Decline],
                        ) != 0
                    {
                        continue;
                    }
                    let copy = self.objects[host].def;
                    for (d, _) in &mut out {
                        *d = copy;
                    }
                }
                _ => continue,
            }
            self.emit(Event::Replaced { by });
        }
        out
    }

    /// Every replacement or prevention effect that applies to `ev` and has
    /// not yet applied, in a stable order: battlefield statics, the
    /// entering permanent's own, then stored effects.
    #[allow(clippy::too_many_lines)] // one block per place effects come from
    fn candidates(&self, ev: &Proposed, applied: &Applied) -> Vec<Candidate> {
        let mut out = Vec::new();
        if self.replacement_sources > 0 {
            // A permanent may have a replacement ability granted to it
            // (absorb from Lymph Sliver).
            let granted = self.grant_sources > 0;
            for id in &self.battlefield {
                let o = &self.objects[*id];
                if !granted && !self.flags_of(o).has_replacements() {
                    continue;
                }
                let Some(c) = self.characteristics(*id) else {
                    continue;
                };
                for ability in c.abilities.iter().copied() {
                    let AbilityDef::Replacement(r) = self.pool.ability(ability) else {
                        continue;
                    };
                    let key = Key::Ability {
                        source: *id,
                        ability,
                    };
                    if applied.contains(&key)
                        || (!self.replacing_draw.is_empty()
                            && matches!(ev, Proposed::Draw { .. })
                            && self.replacing_draw.contains(&(*id, ability)))
                    {
                        continue;
                    }
                    if self.applies(r, ev, *id, o.controller, Lock::default()) {
                        out.push(Candidate {
                            key,
                            def: o.def,
                            source: *id,
                            controller: o.controller,
                            ability: r.clone(),
                        });
                    }
                }
            }
        }
        // An emblem's replacement abilities (CR 114.4: "You get an emblem
        // with 'If a source would deal damage to you ..., prevent all but
        // 1 of that damage.'", Ajani Steadfast); counted in
        // `replacement_sources` by `create_emblem`.
        if self.replacement_sources > 0 && !self.emblems.is_empty() {
            for id in &self.emblems {
                let o = &self.objects[*id];
                if !self.flags_of(o).has_replacements() {
                    continue;
                }
                for ability in self.pool.get(o.def).ability_ids.iter().copied() {
                    let AbilityDef::Replacement(r) = self.pool.ability(ability) else {
                        continue;
                    };
                    let key = Key::Ability {
                        source: *id,
                        ability,
                    };
                    if !applied.contains(&key)
                        && self.applies(r, ev, *id, o.controller, Lock::default())
                    {
                        out.push(Candidate {
                            key,
                            def: o.def,
                            source: *id,
                            controller: o.controller,
                            ability: r.clone(),
                        });
                    }
                }
            }
        }
        // CR 614.1c: how the permanent itself enters, judged as it would
        // exist on the battlefield (CR 614.12): under Humility a Phantom
        // Tiger has no "enters with" ability, under Blood Moon a Guildgate
        // does not enter tapped. The printed flag gates the look-ahead.
        if let Proposed::ZoneChange {
            obj,
            to: Zone::Battlefield,
            controller,
            ..
        } = ev
            && let Some(o) = self.objects.get(*obj)
        {
            // A copy exception's "enters with" too (Altered Ego: "except
            // it enters with X additional +1/+1 counters on it").
            if self
                .flags_of(o)
                .has(crate::card::DefFlags::MODIFIES_ENTERING_FLAG)
            {
                let c = crate::layers::compute_entering(self, *obj, *controller);
                for ability in c.abilities.iter().copied() {
                    let AbilityDef::Replacement(r) = self.pool.ability(ability) else {
                        continue;
                    };
                    if !matches!(r.replaces, Replaces::Enters) {
                        continue;
                    }
                    // "If this creature was kicked, it enters with ..."
                    // (Myriad Construct): the condition, judged for the
                    // entering object.
                    if let Some(k) = r.condition
                        && !self.condition_now(self.pool.condition(k), *controller, *obj)
                    {
                        continue;
                    }
                    let key = Key::Ability {
                        source: *obj,
                        ability,
                    };
                    if !applied.contains(&key) {
                        out.push(Candidate {
                            key,
                            def: o.def,
                            source: *obj,
                            controller: *controller,
                            ability: r.clone(),
                        });
                    }
                }
            }
        }
        // CR 113.6b: "if this card would be put into a graveyard from
        // anywhere" works off the battlefield too (on it, it was found
        // above).
        if let Proposed::ZoneChange {
            obj,
            to: Zone::Graveyard,
            ..
        } = ev
            && let Some(o) = self.objects.get(*obj)
            && o.zone != Zone::Battlefield
            && self.flags_of(o).has_replacements()
            && let Some(c) = self.characteristics(*obj)
        {
            for ability in c.abilities.iter().copied() {
                let AbilityDef::Replacement(r) = self.pool.ability(ability) else {
                    continue;
                };
                let key = Key::Ability {
                    source: *obj,
                    ability,
                };
                if matches!(r.replaces, Replaces::ThisToGraveyard) && !applied.contains(&key) {
                    out.push(Candidate {
                        key,
                        def: o.def,
                        source: *obj,
                        controller: o.owner,
                        ability: r.clone(),
                    });
                }
            }
        }
        for (i, e) in self.replacements.iter().enumerate() {
            let key = Key::Stored(i);
            if applied.contains(&key) {
                continue;
            }
            // An exhausted shield prevents nothing more (CR 615.7); a used
            // regeneration shield is gone (CR 701.15a); so is a redirection
            // of the next N damage once N have been redirected.
            if matches!(
                e.ability.replacement,
                Replacement::PreventNext(_)
                    | Replacement::PreventNextTime
                    | Replacement::DestroyNextTime
                    | Replacement::Regenerate
                    | Replacement::Redirect { next: Some(_), .. }
            ) && e.remaining == 0
            {
                continue;
            }
            let source = e.source.unwrap_or_default();
            let lock = Lock {
                target: e.target,
                chosen: e.chosen,
            };
            if self.applies(&e.ability, ev, source, e.controller, lock) {
                out.push(Candidate {
                    key,
                    def: e.def,
                    source,
                    controller: e.controller,
                    ability: e.ability.clone(),
                });
            }
        }
        // CR 122.1c: shield counters protect the permanent they're on.
        if let Some(obj) = Self::shield_object(ev)
            && !applied.contains(&Key::Shield(obj))
            && let Some(o) = self.objects.get(obj)
            && o.zone == Zone::Battlefield
            && o.counters(CounterKind::Shield) > 0
        {
            out.push(Candidate {
                key: Key::Shield(obj),
                def: o.def,
                source: obj,
                controller: o.controller,
                ability: ReplacementAbility {
                    replaces: Replaces::Destroy { to: Affects::This },
                    replacement: Replacement::Prevent,
                    then: Vec::new(),
                    condition: None,
                    joined: false,
                    may: false,
                },
            });
        }
        out
    }

    /// The permanent a shield counter would protect from `ev`: one dealt
    /// damage, or destroyed as the result of an effect (CR 122.1c).
    fn shield_object(ev: &Proposed) -> Option<ObjId> {
        match ev {
            Proposed::Damage {
                target: Target::Object(id),
                ..
            }
            | Proposed::Destroy {
                obj: id,
                by_rule: false,
                ..
            } => Some(*id),
            _ => None,
        }
    }

    /// Whether effect `r` of `source` (controlled by `controller`, locked to
    /// `lock` if stored by a spell or ability) applies to `ev`.
    #[allow(clippy::too_many_lines)] // one arm per replaced event
    fn applies(
        &self,
        r: &ReplacementAbility,
        ev: &Proposed,
        source: ObjId,
        controller: PlayerId,
        lock: Lock,
    ) -> bool {
        let whose_ok = |w: Who, p: PlayerId| match w {
            Who::Any => true,
            Who::You => p == controller,
            Who::Opponents => p != controller,
        };
        if let Some(c) = r.condition
            && !self.condition_now(self.pool.condition(c), controller, source)
        {
            return false;
        }
        // Applied where their events happen (`enters_untapped` in
        // `perform`), not in the pipeline.
        if r.replacement == Replacement::EnterUntapped {
            return false;
        }
        match (&r.replaces, ev) {
            (
                Replaces::Damage { from, to, combat },
                Proposed::Damage {
                    source: src,
                    target,
                    combat: c,
                    amount,
                },
            ) => {
                combat.is_none_or(|k| k == *c)
                    && from
                        .as_ref()
                        .is_none_or(|f| self.source_is(f, *src, source, controller, lock))
                    && self.affects(to, *target, source, controller, lock)
                    // "an amount of noncombat damage less than Ojer
                    // Axonil's power" (CR 614.1a): no greater amount.
                    && match r.replacement {
                        Replacement::RaiseTo(n) => *amount < self.eval_num_of(n, source, controller),
                        _ => true,
                    }
            }
            (
                Replaces::DamageToAndBy { what, combat },
                Proposed::Damage {
                    source: src,
                    target,
                    combat: c,
                    ..
                },
            ) => {
                combat.is_none_or(|k| k == *c)
                    && (self.affects(what, *target, source, controller, lock)
                        || self.source_is(what, *src, source, controller, lock))
            }
            (Replaces::GainLifeByOwn, Proposed::GainLife { player, .. }) => {
                self.effect_controller == Some(*player)
            }
            (Replaces::GainLife { whose }, Proposed::GainLife { player, .. })
            | (Replaces::LoseLife { whose }, Proposed::LoseLife { player, .. }) => {
                whose_ok(*whose, *player)
            }
            (
                Replaces::Draw {
                    whose,
                    library_empty,
                    except_first,
                    target,
                },
                Proposed::Draw { player },
            ) => {
                whose_ok(*whose, *player)
                    && (target.is_none() || lock.target == Some(Target::Player(*player)))
                    && (!*library_empty || self.player(*player).library.is_empty())
                    // "except the first one you draw in each of your draw
                    // steps" (Bard, King of Dale).
                    && !(*except_first
                        && self.step == crate::turn::Step::Draw
                        && *player == self.active_player
                        && self.tallied(crate::card::TurnEvent::Drew, *player)
                            == self.drawn_before_draw_step)
            }
            (
                Replaces::ToGraveyard {
                    whose,
                    from_battlefield,
                    tokens,
                    not_yours,
                    enchanted,
                },
                Proposed::ZoneChange {
                    obj,
                    to: Zone::Graveyard,
                    ..
                },
            ) => self.objects.get(*obj).is_some_and(|o| {
                whose_ok(*whose, o.owner)
                    && (!*enchanted || self.attached_player_of(source) == Some(o.owner))
                    && (!*from_battlefield || o.zone == Zone::Battlefield)
                    && !(*not_yours && o.controller == controller)
                    // "If a card would be put into your graveyard": a token
                    // isn't a card (CR 108.2).
                    && (*tokens
                        || *whose == crate::card::Who::Any
                        || o.kind == crate::state::ObjKind::Card)
            }),
            (
                Replaces::ThisToGraveyard,
                Proposed::ZoneChange {
                    obj,
                    to: Zone::Graveyard,
                    ..
                },
            ) => *obj == source,
            (
                Replaces::FilteredToGraveyard { filter },
                Proposed::ZoneChange {
                    obj,
                    to: Zone::Graveyard,
                    ..
                },
            ) => self.objects.get(*obj).is_some_and(|o| {
                // A token isn't a card (CR 108.2).
                o.kind == crate::state::ObjKind::Card
                    && filter.matches(
                        *obj,
                        o.controller,
                        &self.base_characteristics(o),
                        Some(source),
                        Some(controller),
                    )
            }),
            (
                Replaces::PlusCounters { on, you },
                Proposed::AddCounters {
                    obj,
                    kind: CounterKind::PlusOnePlusOne,
                    n,
                },
            ) => {
                *n > 0
                    && (!*you
                        || self
                            .effect_controller
                            .or_else(|| self.objects.get(*obj).map(|o| o.controller))
                            == Some(controller))
                    && self.filter_matches(on, *obj, source, controller)
            }
            // "If one or more counters would be put on a permanent you
            // control" (Doubling Season, Loading Zone): any kind.
            (
                Replaces::AnyCounters { on, by, kind },
                Proposed::AddCounters {
                    obj, n, kind: k, ..
                },
            ) => {
                *n > 0
                    && kind.is_none_or(|kind| kind == *k)
                    && match by {
                        crate::card::CountersBy::Any => true,
                        crate::card::CountersBy::Effect => self.effect_controller.is_some(),
                        crate::card::CountersBy::You | crate::card::CountersBy::YouOrPlayers => {
                            self.effect_controller
                                .or_else(|| self.objects.get(*obj).map(|o| o.controller))
                                == Some(controller)
                        }
                        crate::card::CountersBy::OpponentsOrPlayers => self
                            .effect_controller
                            .or_else(|| self.objects.get(*obj).map(|o| o.controller))
                            .is_some_and(|p| p != controller),
                    }
                    && self.filter_matches(on, *obj, source, controller)
            }
            (
                Replaces::AnyCounters { on, by, kind },
                Proposed::ZoneChange {
                    obj,
                    to: Zone::Battlefield,
                    controller: ctl,
                    enter,
                    ..
                },
            ) => {
                // CR 122.6: counters it enters with count as being put on
                // it, by the replacement effect that has it enter so (or
                // by its own rules: a planeswalker's loyalty).
                (match kind {
                    // One kind only (Lt. Cmdr. Geordi La Forge): the
                    // counters a replacement has it enter with.
                    Some(k) => [enter.counters, enter.more]
                        .into_iter()
                        .flatten()
                        .any(|(c, n)| c == *k && n > 0),
                    None => {
                        enter.counters.is_some_and(|(_, n)| n > 0)
                            || self
                                .objects
                                .get(*obj)
                                .is_some_and(|o| self.enters_with_own_counters(o.def))
                    }
                }) && (!matches!(
                    by,
                    crate::card::CountersBy::You | crate::card::CountersBy::YouOrPlayers
                ) || self.effect_controller.unwrap_or(*ctl) == controller)
                    && (*by != crate::card::CountersBy::OpponentsOrPlayers
                        || self.effect_controller.unwrap_or(*ctl) != controller)
                    && self.objects.contains_key(*obj)
                    && on.matches(
                        *obj,
                        *ctl,
                        &self.entering_characteristics(*obj, *ctl),
                        Some(source),
                        Some(controller),
                    )
            }
            // "Each Dragon you control enters with an additional +1/+1
            // counter on it" (CR 614.1c).
            (
                Replaces::OthersEnter { what },
                Proposed::ZoneChange {
                    obj,
                    to: Zone::Battlefield,
                    controller: ctl,
                    ..
                },
            ) => {
                // "Each other creature you control of the chosen type
                // enters with an additional +1/+1 counter on it" (Metallic
                // Mimic): the type the source chose as it entered.
                let chosen = self.with_source_chosen(what, source);
                // "Creatures enchanted player controls enter tapped."
                // (Radiant Restraints): the player the Aura enchants.
                let filled;
                let what: &crate::card::ObjFilter = if chosen.enchanted_player {
                    filled = chosen.with_enchanted_player(self.attached_player_of(source));
                    &filled
                } else {
                    &chosen
                };
                *obj != source
                    && self.objects.get(*obj).is_some_and(|o| {
                        if o.zone == Zone::Battlefield {
                            return false;
                        }
                        // A mana value ("if its mana value is 4 or less",
                        // Thunderous Velocipede) isn't a characteristic
                        // `matches` reads: each side checks its own, by
                        // the card's mana cost. The rest: the permanent it
                        // would be (CR 614.12; Leyline of Transformation's
                        // ruling, a Warrior entering beside Bramblewood
                        // Paragon; Xenograft's type).
                        let c = self.entering_characteristics(*obj, *ctl);
                        let mv = self.mana_value(o);
                        let mut side = Some(what);
                        while let Some(g) = side {
                            let mut one = g.clone();
                            one.or = None;
                            if one.matches(*obj, *ctl, &c, Some(source), Some(controller))
                                && one
                                    .mana_value
                                    .is_none_or(|(cmp, n)| cmp.holds(mv, u32::from(n)))
                                // "Each creature you control that has an
                                // Adventure" (Mysterious Pathlighter, CR
                                // 715.2a): the card's own qualifiers.
                                && (!one.status.adventure
                                    || crate::state::GameState::card_quals_ok(
                                        &one.status,
                                        self.pool.get(o.def),
                                    ))
                            {
                                return true;
                            }
                            side = g.or.as_deref();
                        }
                        false
                    })
            }
            // "If a nontoken creature would enter and it wasn't cast"
            // (Containment Priest): not a permanent spell resolving (CR
            // 608.3); a copy of a spell (a token) wasn't cast either.
            (
                Replaces::EntersUncast { what },
                Proposed::ZoneChange {
                    obj,
                    to: Zone::Battlefield,
                    controller: ctl,
                    ..
                },
            ) => self.objects.get(*obj).is_some_and(|o| {
                o.zone != Zone::Battlefield
                    && !(o.zone == Zone::Stack && o.kind == crate::state::ObjKind::Card)
                    // "nontoken" (a status, not a characteristic).
                    && what
                        .status
                        .token
                        .is_none_or(|t| (o.kind == crate::state::ObjKind::Token) == t)
                    && what.matches(
                        *obj,
                        *ctl,
                        &self.entering_characteristics(*obj, *ctl),
                        Some(source),
                        Some(controller),
                    )
            }),
            (
                Replaces::PlusCounters { on, you },
                Proposed::ZoneChange {
                    obj,
                    to: Zone::Battlefield,
                    controller: ctl,
                    enter:
                        Enter {
                            counters: Some((CounterKind::PlusOnePlusOne, n)),
                            ..
                        },
                    ..
                },
            ) => {
                // CR 122.6: counters it enters with count as being put on it.
                *n > 0
                    && (!*you || self.effect_controller.unwrap_or(*ctl) == controller)
                    && self.objects.contains_key(*obj)
                    && on.matches(
                        *obj,
                        *ctl,
                        &self.entering_characteristics(*obj, *ctl),
                        Some(source),
                        Some(controller),
                    )
            }
            // Umbra armor (CR 702.89a) isn't regeneration: it applies to a
            // permanent that can't be regenerated, but not to one that is
            // indestructible (it wouldn't be destroyed).
            (Replaces::Destroy { to }, Proposed::Destroy { obj, .. })
                if matches!(
                    r.replacement,
                    Replacement::UmbraArmor | Replacement::ShedCountersHeal
                ) =>
            {
                self.characteristics(*obj)
                    .is_some_and(|c| !c.has(Keyword::Indestructible))
                    && self.affects(to, Target::Object(*obj), source, controller, lock)
            }
            // A regeneration shield (or another "would be destroyed"
            // replacement) isn't used by an indestructible permanent: it
            // isn't destroyed (CR 702.12b, 701.15a).
            (
                Replaces::Destroy { to },
                Proposed::Destroy {
                    obj,
                    regenerate: true,
                    ..
                },
            ) => {
                self.characteristics(*obj)
                    .is_some_and(|c| !c.has(Keyword::Indestructible))
                    && self.affects(to, Target::Object(*obj), source, controller, lock)
            }
            (
                Replaces::Dies { to },
                Proposed::ZoneChange {
                    obj,
                    to: Zone::Graveyard,
                    ..
                },
            ) => {
                self.objects
                    .get(*obj)
                    .is_some_and(|o| o.zone == Zone::Battlefield)
                    // CR 700.4: a planeswalker dies too; a targeted one
                    // ("If that creature or planeswalker would die") counts.
                    && self.characteristics(*obj).is_some_and(|c| {
                        c.is_creature()
                            || (c.is_planeswalker()
                                && matches!(
                                    to,
                                    Affects::Target(_) | Affects::PermanentsDamagedThisWay
                                ))
                            // "If Ugin's Nexus would be put into a graveyard
                            // from the battlefield": a noncreature card's
                            // own (printed "dies" only for a creature).
                            || (matches!(to, Affects::This)
                                && !self.pool.get(self.objects[*obj].card).is_creature())
                    })
                    && self.affects(to, Target::Object(*obj), source, controller, lock)
            }
            // `Enters` effects apply only from the entering permanent itself
            // (handled in `candidates`), never from the battlefield.
            _ => false,
        }
    }

    /// Whether `target` is among what `to` covers.
    fn affects(
        &self,
        to: &Affects,
        target: Target,
        source: ObjId,
        controller: PlayerId,
        lock: Lock,
    ) -> bool {
        let locked = lock.target;
        let whose_ok = |w: Who, p: PlayerId| match w {
            Who::Any => true,
            Who::You => p == controller,
            Who::Opponents => p != controller,
        };
        match to {
            Affects::Any => true,
            Affects::This => target == Target::Object(source),
            Affects::You => target == Target::Player(controller),
            Affects::Players(w) => matches!(target, Target::Player(p) if whose_ok(*w, p)),
            // "If a source would deal damage to enchanted player" (Curse of
            // Bloodletting, CR 303.4): an Aura with enchant player.
            Affects::Objects(f) if f.enchanted && matches!(target, Target::Player(_)) => {
                matches!(target, Target::Player(p) if self.attached_player_of(source) == Some(p))
            }
            // A shield locked to each permanent (and player) as it was
            // created (`create_replacement`, CR 615.7).
            Affects::Objects(_) if locked.is_some() => locked == Some(target),
            Affects::Objects(f) => {
                matches!(target, Target::Object(id) if self.filter_matches(f, id, source, controller))
            }
            Affects::YouAnd(f) => {
                target == Target::Player(controller)
                    || matches!(target, Target::Object(id) if self.filter_matches(f, id, source, controller))
            }
            Affects::OpponentsAnd(f) => match target {
                Target::Player(p) => p != controller,
                Target::Object(id) => self.filter_matches(f, id, source, controller),
            },
            Affects::Target(_)
            | Affects::Targets(..)
            | Affects::DamagedThisWay
            | Affects::PermanentsDamagedThisWay => locked == Some(target),
            Affects::TriggerPlayerAnd => {
                locked == Some(target)
                    || matches!(target, Target::Object(id)
                        if self.objects.get(id).is_some_and(|o| locked == Some(Target::Player(o.controller))))
            }
            Affects::OtherThanTarget(f, _) => {
                locked != Some(target)
                    && matches!(target, Target::Object(id) if self.filter_matches(f, id, source, controller))
            }
            // A chosen source is never a recipient.
            Affects::Chosen(_) => false,
            Affects::Except(f) => {
                !matches!(target, Target::Object(id) if self.filter_matches(f, id, source, controller))
            }
        }
    }

    /// Whether `src`, the source of damage, is among what `from` covers
    /// (CR 609.7). Players never deal damage.
    fn source_is(
        &self,
        from: &Affects,
        src: ObjId,
        source: ObjId,
        controller: PlayerId,
        lock: Lock,
    ) -> bool {
        let locked = lock.target;
        match from {
            Affects::Any => true,
            Affects::This => src == source,
            Affects::You | Affects::Players(_) | Affects::TriggerPlayerAnd => false,
            Affects::Objects(f) | Affects::YouAnd(f) | Affects::OpponentsAnd(f) => {
                self.source_matches(f, src, source, controller)
            }
            Affects::Target(_)
            | Affects::Targets(..)
            | Affects::DamagedThisWay
            | Affects::PermanentsDamagedThisWay => locked == Some(Target::Object(src)),
            Affects::OtherThanTarget(f, _) => {
                locked != Some(Target::Object(src))
                    && self.source_matches(f, src, source, controller)
            }
            // CR 609.7a: the source chosen as the effect was created.
            Affects::Chosen(_) => lock.chosen == Some(src),
            Affects::Except(f) => !self.source_matches(f, src, source, controller),
        }
    }

    /// Whether battlefield object `id` matches `f`, judged for `source`.
    /// What counters `by` gives a player are multiplied by: twice for each
    /// "If you would put one or more counters on a permanent or player,
    /// put twice that many ..." (Innkeeper's Talent) `by` controls. Poison
    /// and energy counters are kept as numbers, not proposed events, so
    /// they are scaled here as they are given.
    /// How many of `n` counters `by` puts on a player arrive: doubled for
    /// each "If you would put one or more counters on a permanent or
    /// player, put twice that many ..." `by` controls (Innkeeper's
    /// Talent), then halved, rounded down, for each "If an opponent would
    /// put one or more counters on a permanent or player, they put half
    /// that many ..." an opponent of `by` controls (Vorinclex, Monstrous
    /// Raider).
    pub(super) fn player_counters(&self, by: PlayerId, n: u32) -> u32 {
        let mut n = n.saturating_mul(self.player_counter_factor(by));
        let granted = self.grant_sources > 0;
        for id in &self.battlefield {
            let o = &self.objects[*id];
            if o.controller == by || (!granted && !self.flags_of(o).has_replacements()) {
                continue;
            }
            let Some(c) = self.characteristics(*id) else {
                continue;
            };
            for ability in c.abilities.iter().copied() {
                if let AbilityDef::Replacement(r) = self.pool.ability(ability)
                    && matches!(
                        r.replaces,
                        Replaces::AnyCounters {
                            by: crate::card::CountersBy::OpponentsOrPlayers,
                            ..
                        }
                    )
                    && matches!(r.replacement, Replacement::HalfDown)
                {
                    n /= 2;
                }
            }
        }
        n
    }

    pub(super) fn player_counter_factor(&self, by: PlayerId) -> u32 {
        if self.replacement_sources == 0 {
            return 1;
        }
        let granted = self.grant_sources > 0;
        let mut factor = 1u32;
        for id in &self.battlefield {
            let o = &self.objects[*id];
            if o.controller != by || (!granted && !self.flags_of(o).has_replacements()) {
                continue;
            }
            let Some(c) = self.characteristics(*id) else {
                continue;
            };
            for ability in c.abilities.iter().copied() {
                if let AbilityDef::Replacement(r) = self.pool.ability(ability)
                    && matches!(
                        r.replaces,
                        Replaces::AnyCounters {
                            by: crate::card::CountersBy::YouOrPlayers,
                            ..
                        }
                    )
                    && matches!(r.replacement, Replacement::Double)
                {
                    factor = factor.saturating_mul(2);
                }
            }
        }
        factor
    }

    pub(super) fn filter_matches(
        &self,
        f: &ObjFilter,
        id: ObjId,
        source: ObjId,
        controller: PlayerId,
    ) -> bool {
        let Some(o) = self.objects.get(id) else {
            return false;
        };
        if o.zone != Zone::Battlefield || (f.enchanted && !self.enchants(source, id)) {
            return false;
        }
        let f = &*self.with_source_chosen(f, source);
        self.characteristics(id)
            .is_some_and(|c| f.matches(id, o.controller, &c, Some(source), Some(controller)))
            && self.status_ok(f, id)
            // "a creature dealt damage by this creature this turn"
            // (Frostwielder): the source dealt it damage this turn.
            && (!f.status.damaged_by_source || self.damaged_by_this_turn.contains(&(source, id)))
            // "a creature dealt damage by enchanted creature this turn"
            // (Kumano's Blessing).
            && (!f.status.damaged_by_attached
                || self
                    .objects
                    .get(source)
                    .and_then(|s| s.attached_to)
                    .is_some_and(|a| self.damaged_by_this_turn.contains(&(a, id))))
    }

    /// `f` with "of the chosen color" filled in from what `source` chose as
    /// it entered (CR 607.2a: Prismatic Ward).
    pub(super) fn with_source_chosen<'f>(
        &self,
        f: &'f ObjFilter,
        source: ObjId,
    ) -> std::borrow::Cow<'f, ObjFilter> {
        // "Whenever an opponent casts a spell with the same name as a card
        // exiled with this enchantment" (CR 607.2a).
        if f.same
            .is_some_and(|s| matches!(s.of, crate::card::SameOf::Exiled(_)))
        {
            let g = self.with_same_of(f, Some(source));
            if !g.chosen {
                return std::borrow::Cow::Owned(g);
            }
            return std::borrow::Cow::Owned(self.with_source_chosen(&g, source).into_owned());
        }
        if !f.chosen {
            return std::borrow::Cow::Borrowed(f);
        }
        let chosen = self
            .objects
            .get(source)
            .map(|o| o.chosen)
            .or_else(|| self.lki.get(&source).map(|l| l.object.chosen))
            .unwrap_or_default();
        // A delayed trigger being matched: what its creator chose as it
        // resolved, when the source chose nothing itself (The Clone Saga).
        let chosen = match self.watch_chosen {
            Some((s, c)) if s == source && chosen == crate::state::Chosen::None => c,
            _ => chosen,
        };
        std::borrow::Cow::Owned(f.with_chosen(chosen))
    }

    /// Whether `source` (or its last known information) is attached to
    /// `id`: "enchanted creature".
    fn enchants(&self, source: ObjId, id: ObjId) -> bool {
        self.objects
            .get(source)
            .map(|a| a.attached_to)
            .or_else(|| self.lki.get(&source).map(|l| l.object.attached_to))
            .flatten()
            == Some(id)
    }

    /// Whether the source of damage matches `f` (CR 609.7b–c), using last
    /// known information for a source that has left the battlefield.
    fn source_matches(
        &self,
        f: &ObjFilter,
        src: ObjId,
        source: ObjId,
        controller: PlayerId,
    ) -> bool {
        let Some(c) = self.characteristics_or_lki(src) else {
            return false;
        };
        let Some(ctl) = self
            .objects
            .get(src)
            .map(|o| o.controller)
            .or_else(|| self.lki.get(&src).map(|l| l.object.controller))
        else {
            return false;
        };
        if f.enchanted && !self.enchants(source, src) {
            return false;
        }
        let f = &*self.with_source_chosen(f, source);
        // State ("attacking", "unblocked") is judged while the source is on
        // the battlefield; one that has left has none.
        let on_battlefield = self
            .objects
            .get(src)
            .is_some_and(|o| o.zone == Zone::Battlefield);
        // "a source you control with an odd mana value" (Obosh, the
        // Preypiercer): a mana value is a spell's too (CR 202.3), judged
        // on the stack as on the battlefield.
        let mana_value_only = f.or.is_none()
            && f.mana_value.is_some()
            && !(ObjFilter {
                mana_value: None,
                ..f.clone()
            })
            .needs_state_own();
        f.matches(src, ctl, &c, Some(source), Some(controller))
            && (!f.needs_state_any()
                || ((on_battlefield || mana_value_only) && self.status_ok(f, src)))
    }

    /// Whether damage (combat damage, with `combat`) dealt now can't be
    /// prevented (CR 615.12): "Damage can't be prevented.", "Combat damage
    /// can't be prevented.", or a resolving spell's "the damage can't be
    /// prevented". Protection's prevention is stopped too (CR 702.16d).
    pub(super) fn damage_unpreventable(&self, combat: bool, source: ObjId) -> bool {
        self.this_way.as_ref().is_some_and(|l| l.unpreventable)
            || self.rule_in_force(RuleKind::DamageCantBePrevented)
            || (combat && self.rule_in_force(RuleKind::CombatDamageCantBePrevented))
            || self.player_static_sources > 0 && self.source_unpreventable(combat, source)
    }

    /// "Damage that would be dealt by this creature can't be prevented."
    /// (Excruciator), "Combat damage that would be dealt by creatures you
    /// control can't be prevented." (Questing Beast).
    #[cold]
    #[inline(never)]
    fn source_unpreventable(&self, combat: bool, source: ObjId) -> bool {
        self.player_statics_of().any(|(who, kind, src)| match kind {
            crate::card::PlayerStaticKind::Unpreventable { from, combat: c } if combat || !c => {
                match from {
                    None => src == source,
                    Some(f) => self.source_matches(self.pool.filter(f), source, src, who),
                }
            }
            _ => false,
        })
    }

    /// Apply one effect to the event (CR 614.6, 615.6), then its additional
    /// effects (CR 615.5).
    #[allow(clippy::too_many_lines)] // one arm per (replacement, event) pair
    fn apply_replacement(&mut self, c: &Candidate, ev: Proposed) -> Outcome {
        let unpreventable = match &ev {
            Proposed::Damage { combat, source, .. } => self.damage_unpreventable(*combat, *source),
            _ => false,
        };
        // "Prevent that damage and each opponent mills that many cards":
        // the replaced event's damage is the follow-up's "that much".
        let that_much = match &ev {
            Proposed::Damage { amount, .. } => *amount,
            _ => 0,
        };
        let ev_target = match &ev {
            Proposed::Damage { target, .. } => Some(*target),
            _ => None,
        };
        // The damaged permanent, "that creature" in what follows ("Put a
        // +1/+1 counter on that creature for each 1 damage prevented this
        // way", Vigor).
        // Damage to a player: the source instead, "that source's
        // controller" in what follows ("When damage is prevented this way,
        // New Way Forward deals that much damage to that source's
        // controller").
        let damaged = match &ev {
            Proposed::Damage {
                target: Target::Object(id),
                ..
            } => Some(*id),
            Proposed::Damage {
                source,
                target: Target::Player(_),
                ..
            } => Some(*source),
            Proposed::Destroy { obj, .. } => Some(*obj),
            _ => None,
        };
        // CR 122.1c: "If this permanent would be destroyed as the result
        // of an effect, instead remove a shield counter from it" and "If
        // damage would be dealt to this permanent, prevent that damage and
        // remove a shield counter from it" (the counter is removed even
        // where the damage can't be prevented, CR 615.12).
        if let Key::Shield(obj) = c.key {
            self.remove_counters(obj, CounterKind::Shield, 1);
            return match ev {
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    ..
                } if !unpreventable => {
                    self.emit(Event::Prevented {
                        source,
                        target,
                        amount,
                        by: c.def,
                    });
                    Outcome::Nothing
                }
                Proposed::Damage { .. } => Outcome::Event(ev),
                _ => {
                    self.emit(Event::Replaced { by: c.def });
                    Outcome::Nothing
                }
            };
        }
        let outcome = match (c.ability.replacement, ev) {
            (
                Replacement::Prevent,
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                },
            ) => {
                // CR 615.12: unpreventable damage is still "applied to", but
                // nothing is prevented.
                if unpreventable {
                    Outcome::Event(Proposed::Damage {
                        source,
                        target,
                        amount,
                        combat,
                    })
                } else {
                    self.emit(Event::Prevented {
                        source,
                        target,
                        amount,
                        by: c.def,
                    });
                    Outcome::Nothing
                }
            }
            (
                Replacement::PreventNext(_),
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                },
            ) => {
                let prevented = match (c.key, c.ability.replacement) {
                    (Key::Stored(i), _) if !unpreventable => {
                        let p = amount.min(self.replacements[i].remaining);
                        self.replacements[i].remaining -= p;
                        p
                    }
                    // A static ability prevents N of each damage event, not
                    // a shield (absorb, CR 702.64a).
                    (Key::Ability { .. }, Replacement::PreventNext(crate::card::Num::N(n)))
                        if !unpreventable =>
                    {
                        amount.min(n)
                    }
                    // "prevent X of that damage, where X is the number of
                    // creatures you control" (Shield of the Avatar): the
                    // source's count, as the damage would be dealt.
                    (Key::Ability { .. }, Replacement::PreventNext(n)) if !unpreventable => {
                        amount.min(self.eval_num_of(n, c.source, c.controller))
                    }
                    _ => 0,
                };
                if prevented > 0 {
                    self.emit(Event::Prevented {
                        source,
                        target,
                        amount: prevented,
                        by: c.def,
                    });
                }
                Outcome::Event(Proposed::Damage {
                    source,
                    target,
                    amount: amount - prevented,
                    combat,
                })
            }
            // "destroy that creature instead": the damage isn't dealt, and
            // the shield is used up (CR 614.1a).
            (
                Replacement::DestroyNextTime,
                Proposed::Damage {
                    target: Target::Object(id),
                    ..
                },
            ) => {
                if let Key::Stored(i) = c.key {
                    self.replacements[i].remaining = 0;
                }
                self.emit(Event::Replaced { by: c.def });
                self.destroy(id);
                Outcome::Nothing
            }
            (
                Replacement::PreventNextTime,
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    ..
                },
            ) => {
                // CR 615.7: the shield applies to one damage event and is
                // used up, even where nothing could be prevented
                // (CR 615.12).
                if let Key::Stored(i) = c.key {
                    self.replacements[i].remaining = 0;
                }
                if unpreventable {
                    Outcome::Event(ev)
                } else {
                    self.emit(Event::Prevented {
                        source,
                        target,
                        amount,
                        by: c.def,
                    });
                    Outcome::Nothing
                }
            }
            (
                Replacement::Redirect { to, next },
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                },
            ) => {
                let dest = match (to, c.key) {
                    (RedirectTo::This, _) => Some(Target::Object(c.source)),
                    (RedirectTo::You, _) => Some(Target::Player(c.controller)),
                    (
                        RedirectTo::Target(_) | RedirectTo::ChosenCreatureOrPlaneswalker,
                        Key::Stored(i),
                    ) => self.replacements[i].redirect,
                    (
                        RedirectTo::Target(_) | RedirectTo::ChosenCreatureOrPlaneswalker,
                        Key::Ability { .. } | Key::Shield(_),
                    ) => None,
                };
                // CR 614.9: the effect does nothing if the new recipient has
                // left the battlefield, is no longer a creature or
                // planeswalker, or is a player who has left the game.
                match dest.filter(|d| self.can_be_redirected_to(*d)) {
                    None => Outcome::Event(ev),
                    Some(d) => {
                        let moved = match (next, c.key) {
                            // "The next time ...": all of this event, and
                            // the effect is used up.
                            (Some(crate::card::REDIRECT_NEXT_TIME), Key::Stored(i)) => {
                                self.replacements[i].remaining = 0;
                                amount
                            }
                            (Some(_), Key::Stored(i)) => {
                                let m = amount.min(self.replacements[i].remaining);
                                self.replacements[i].remaining -= m;
                                m
                            }
                            _ => amount,
                        };
                        self.emit(Event::Redirected {
                            from: target,
                            to: d,
                            amount: moved,
                            by: c.def,
                        });
                        let redirected = Proposed::Damage {
                            source,
                            target: d,
                            amount: moved,
                            combat,
                        };
                        if moved == amount {
                            Outcome::Event(redirected)
                        } else {
                            // The rest is still dealt to the original
                            // recipient.
                            Outcome::Events(smallvec![
                                redirected,
                                Proposed::Damage {
                                    source,
                                    target,
                                    amount: amount - moved,
                                    combat,
                                }
                            ])
                        }
                    }
                }
            }
            // "instead that damage is dealt, but all other damage already
            // dealt to him is healed" (Wolverine, Fierce Fighter).
            (
                Replacement::HealFirst,
                ev @ Proposed::Damage {
                    target: Target::Object(id),
                    ..
                },
            ) => {
                if let Some(o) = self.objects.get_mut(id) {
                    o.damage = 0;
                    o.deathtouch_damage = false;
                }
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(ev)
            }
            (Replacement::UmbraArmor, Proposed::Destroy { obj, .. }) => {
                // CR 702.89a: remove all damage from it and destroy this
                // Aura instead.
                if let Some(o) = self.objects.get_mut(obj) {
                    o.damage = 0;
                    o.deathtouch_damage = false;
                }
                self.sba_touch();
                Outcome::Event(Proposed::Destroy {
                    obj: c.source,
                    regenerate: true,
                    by_rule: false,
                })
            }
            // Dr. McCoy, Surly Surgeon: remove all +1/+1 counters from
            // it and heal it instead (CR 614.8: not regeneration).
            (Replacement::ShedCountersHeal, Proposed::Destroy { obj, .. }) => {
                let n = self
                    .objects
                    .get(obj)
                    .map_or(0, |o| o.counters(CounterKind::PlusOnePlusOne));
                if n > 0 {
                    self.remove_counters(obj, CounterKind::PlusOnePlusOne, n);
                }
                if let Some(o) = self.objects.get_mut(obj) {
                    o.damage = 0;
                    o.deathtouch_damage = false;
                }
                self.sba_touch();
                self.emit(Event::Replaced { by: c.def });
                Outcome::Nothing
            }
            (Replacement::Regenerate, Proposed::Destroy { obj, .. }) => {
                // CR 701.15a: remove all damage, tap, remove from combat.
                if let Key::Stored(i) = c.key {
                    self.replacements[i].remaining = 0;
                }
                if let Some(o) = self.objects.get_mut(obj) {
                    o.damage = 0;
                    o.deathtouch_damage = false;
                }
                self.tap(obj);
                self.remove_from_combat(obj);
                self.sba_touch();
                self.emit(Event::Regenerated { obj, by: c.def });
                Outcome::Nothing
            }
            (
                Replacement::RedirectToAttached,
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                },
            ) => {
                let to = self
                    .objects
                    .get(c.source)
                    .and_then(|aura| aura.attached_to)
                    .filter(|t| {
                        self.objects
                            .get(*t)
                            .is_some_and(|o| o.zone == Zone::Battlefield)
                    });
                match to {
                    Some(t) => {
                        self.emit(Event::Redirected {
                            from: target,
                            to: Target::Object(t),
                            amount,
                            by: c.def,
                        });
                        Outcome::Event(Proposed::Damage {
                            source,
                            target: Target::Object(t),
                            amount,
                            combat,
                        })
                    }
                    None => Outcome::Event(Proposed::Damage {
                        source,
                        target,
                        amount,
                        combat,
                    }),
                }
            }
            // "Skip that draw instead." (Living Conundrum, CR 614.10).
            // "Creatures your opponents control can't have +1/+1 counters
            // put on them." (Blightbeetle). "If you would draw a card,
            // instead reveal ..." (Sages of the Anima): the effects, below.
            // "put that many +1/+1 counters on it instead" (Phytohydra):
            // the damage isn't dealt, the effects in `then` are.
            (Replacement::Prevent, Proposed::GainLife { .. } | Proposed::AddCounters { .. })
            | (Replacement::SkipDraw | Replacement::DrawEffects { .. }, Proposed::Draw { .. })
            // "If enchanted land would be destroyed, instead sacrifice this
            // Aura and that land gains indestructible until end of turn."
            // (Crackling Emergence): the permanent isn't destroyed; the
            // effects in `then` happen, "that land" the permanent.
            | (
                Replacement::DamageInstead,
                Proposed::Damage { .. } | Proposed::Destroy { .. },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Nothing
            }
            (
                r @ (Replacement::Double
                | Replacement::Triple
                | Replacement::TripleToThat
                | Replacement::HalfDown),
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                let amount = match r {
                    Replacement::Double => amount.saturating_mul(2),
                    // CR 614.1a: "half that damage, rounded down" (Ghosts
                    // of the Innocent); none of 1 is no event (CR 120.8).
                    Replacement::HalfDown => amount / 2,
                    _ => amount.saturating_mul(3),
                };
                Outcome::Event(Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                })
            }
            // "prevent half that damage, rounded up" (Gisela, Blade of
            // Goldnight): what is left is the smaller half (CR 615.12:
            // nothing of damage that can't be prevented).
            (
                Replacement::PreventHalfUp,
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                },
            ) => {
                if unpreventable || amount == 0 {
                    Outcome::Event(Proposed::Damage {
                        source,
                        target,
                        amount,
                        combat,
                    })
                } else {
                    let prevented = amount.div_ceil(2);
                    self.emit(Event::Prevented {
                        source,
                        target,
                        amount: prevented,
                        by: c.def,
                    });
                    let left = amount - prevented;
                    if left == 0 {
                        Outcome::Nothing
                    } else {
                        Outcome::Event(Proposed::Damage {
                            source,
                            target,
                            amount: left,
                            combat,
                        })
                    }
                }
            }
            // "prevent all but 1 of that damage" (Temple Altisaur, CR
            // 615.1): a prevention, so it prevents nothing of damage that
            // can't be prevented (CR 615.12).
            (
                Replacement::PreventAllBut(n),
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                },
            ) => {
                if amount > n && !unpreventable {
                    self.emit(Event::Prevented {
                        source,
                        target,
                        amount: amount - n,
                        by: c.def,
                    });
                    Outcome::Event(Proposed::Damage {
                        source,
                        target,
                        amount: n,
                        combat,
                    })
                } else {
                    Outcome::Event(Proposed::Damage {
                        source,
                        target,
                        amount,
                        combat,
                    })
                }
            }
            // "If an opponent would gain life, that player loses that much
            // life instead." (Tainted Remedy).
            (Replacement::LoseInstead, Proposed::GainLife { player, amount }) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::LoseLife { player, amount })
            }
            // "instead that player skips that draw and you draw a card"
            // (Notion Thief): the controller's draw is a new event, which
            // other effects may still replace (CR 616.2).
            (Replacement::StealDraw, Proposed::Draw { .. }) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::Draw {
                    player: c.controller,
                })
            }
            (
                Replacement::PlusN { n, .. },
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::Damage {
                    source,
                    target,
                    amount: amount.saturating_add(n),
                    combat,
                })
            }
            // "that source deals damage equal to Ojer Axonil's power
            // instead": only less damage was proposed (`applies`).
            (
                Replacement::RaiseTo(n),
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                },
            ) => {
                let to = self.eval_num_of(n, c.source, c.controller);
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::Damage {
                    source,
                    target,
                    amount: amount.max(to),
                    combat,
                })
            }
            (
                Replacement::PlusCount(n),
                Proposed::Damage {
                    source,
                    target,
                    amount,
                    combat,
                },
            ) => {
                let more = self.eval_num_of(n, c.source, c.controller);
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::Damage {
                    source,
                    target,
                    amount: amount.saturating_add(more),
                    combat,
                })
            }
            // "they put half that many of each of those kinds of counters
            // on that permanent or player instead, rounded down"
            // (Vorinclex, Monstrous Raider): none of 1.
            (Replacement::HalfDown, Proposed::AddCounters { obj, kind, n }) => {
                self.emit(Event::Replaced { by: c.def });
                if n / 2 == 0 {
                    Outcome::Nothing
                } else {
                    Outcome::Event(Proposed::AddCounters {
                        obj,
                        kind,
                        n: n / 2,
                    })
                }
            }
            (
                Replacement::HalfDown,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                let half = |(k, n): (CounterKind, u32)| (k, n / 2);
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        counters: enter.counters.map(half),
                        more: enter.more.map(half),
                        intrinsic_halved: enter.intrinsic_halved + 1,
                        ..enter
                    },
                })
            }
            // "twice that many +1/+1 counters are put on that creature
            // instead" (Branching Evolution), also as it enters (CR 122.6).
            (Replacement::Double, Proposed::AddCounters { obj, kind, n }) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::AddCounters {
                    obj,
                    kind,
                    n: n.saturating_mul(2),
                })
            }
            (
                Replacement::Double,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                // One kind only (Lt. Cmdr. Geordi La Forge): the others,
                // and its own rules' counters, stay as they are.
                let only = match c.ability.replaces {
                    Replaces::AnyCounters { kind, .. } => kind,
                    _ => None,
                };
                let double = |(k, n): (CounterKind, u32)| {
                    (
                        k,
                        if only.is_none_or(|o| o == k) {
                            n.saturating_mul(2)
                        } else {
                            n
                        },
                    )
                };
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        counters: enter.counters.map(double),
                        more: enter.more.map(double),
                        intrinsic_doubled: enter.intrinsic_doubled
                            + u8::from(matches!(
                                c.ability.replaces,
                                Replaces::AnyCounters { kind: None, .. }
                            )),
                        ..enter
                    },
                })
            }
            // "they lose twice that much life instead".
            (Replacement::Double, Proposed::LoseLife { player, amount }) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::LoseLife {
                    player,
                    amount: amount.saturating_mul(2),
                })
            }
            (Replacement::Double, Proposed::GainLife { player, amount }) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::GainLife {
                    player,
                    amount: amount.saturating_mul(2),
                })
            }
            // "you gain that much life plus 1 instead" (Angel of Vitality).
            (Replacement::PlusOne, Proposed::GainLife { player, amount }) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::GainLife {
                    player,
                    amount: amount.saturating_add(1),
                })
            }
            // "that many -1/-1 counters minus one are put on it instead"
            // (Vizier of Remedies).
            (Replacement::MinusOne, Proposed::AddCounters { obj, kind, n }) => {
                self.emit(Event::Replaced { by: c.def });
                if n <= 1 {
                    Outcome::Nothing
                } else {
                    Outcome::Event(Proposed::AddCounters {
                        obj,
                        kind,
                        n: n - 1,
                    })
                }
            }
            // The same as it enters (CR 122.6): the counters of the
            // replacement's kind it would enter with.
            (
                Replacement::Prevent | Replacement::MinusOne,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) if matches!(
                c.ability.replaces,
                Replaces::PlusCounters { .. } | Replaces::AnyCounters { kind: Some(_), .. }
            ) =>
            {
                self.emit(Event::Replaced { by: c.def });
                let only = match c.ability.replaces {
                    Replaces::AnyCounters { kind: Some(k), .. } => k,
                    _ => CounterKind::PlusOnePlusOne,
                };
                let minus = c.ability.replacement == Replacement::MinusOne;
                let less = |kn: Option<(CounterKind, u32)>| match kn {
                    Some((k, n)) if k == only => {
                        let n = if minus { n.saturating_sub(1) } else { 0 };
                        (n > 0).then_some((k, n))
                    }
                    other => other,
                };
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        counters: less(enter.counters),
                        more: less(enter.more),
                        ..enter
                    },
                })
            }
            (Replacement::PlusOne, Proposed::AddCounters { obj, kind, n }) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::AddCounters {
                    obj,
                    kind,
                    n: n + 1,
                })
            }
            (
                Replacement::PlusOne,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        counters: enter.counters.map(|(k, n)| (k, n + 1)),
                        // "that many plus one of each of those kinds".
                        more: if matches!(c.ability.replaces, Replaces::AnyCounters { .. }) {
                            enter.more.map(|(k, n)| (k, n + 1))
                        } else {
                            enter.more
                        },
                        intrinsic_plus: enter.intrinsic_plus
                            + u8::from(matches!(
                                c.ability.replaces,
                                Replaces::AnyCounters { kind: None, .. }
                            )),
                        ..enter
                    },
                })
            }
            (
                Replacement::Instead(zone),
                Proposed::ZoneChange {
                    obj,
                    to_top,
                    controller,
                    enter,
                    ..
                },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to: zone,
                    to_top,
                    controller,
                    enter,
                })
            }
            // "put it on top of its owner's library instead" (Gravebane
            // Zombie) or "on the bottom" (Nissa's Chosen).
            (
                Replacement::IntoLibrary { top },
                Proposed::ZoneChange {
                    obj,
                    controller,
                    enter,
                    ..
                },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to: Zone::Library,
                    to_top: top,
                    controller,
                    enter,
                })
            }
            // "reveal this card and shuffle it into its owner's library
            // instead" (Darksteel Colossus).
            (
                Replacement::ShuffleIntoLibrary,
                Proposed::ZoneChange {
                    obj,
                    controller,
                    enter,
                    ..
                },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                let owner = self.objects[obj].owner;
                Outcome::ThenShuffle(
                    Proposed::ZoneChange {
                        obj,
                        to: Zone::Library,
                        to_top: true,
                        controller,
                        enter,
                    },
                    owner,
                )
            }
            (Replacement::DrawTwo, Proposed::Draw { player }) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Events(smallvec![
                    Proposed::Draw { player },
                    Proposed::Draw { player }
                ])
            }
            (Replacement::WinGame, Proposed::Draw { player }) => {
                self.emit(Event::Replaced { by: c.def });
                self.win_game(player);
                Outcome::Nothing
            }
            (
                Replacement::EnterWithCountersIf { cond, kind, n },
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                let enter = if self.condition_now(self.pool.condition(cond), controller, obj) {
                    enter.add_counters(kind, n)
                } else {
                    enter
                };
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                })
            }
            (
                Replacement::EnterTappedUnless(cond),
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                let tapped =
                    enter.tapped || !self.condition_now(self.pool.condition(cond), controller, obj);
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter { tapped, ..enter },
                })
            }
            (
                Replacement::EnterTappedUnlessPay(life),
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                // CR 119.4: only a player with that much life can pay it.
                let def = self.objects[obj].def;
                let paid = self.payable_life(controller) >= i32::try_from(life).unwrap_or(i32::MAX)
                    && self.choose_mid(
                        controller,
                        DecisionKind::YouMay { def },
                        vec![Choice::Accept, Choice::Decline],
                    ) == 0;
                if paid {
                    self.pay_life(controller, i32::try_from(life).unwrap_or(i32::MAX));
                }
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        tapped: enter.tapped || !paid,
                        ..enter
                    },
                })
            }
            (
                Replacement::EnterTappedUnlessReveal { filter, or, behold },
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                // CR 701.20a: a matching card in the hand (not the land
                // itself, still there while it is played), judged as
                // printed; the engine picks the first such card.
                let f = self.pool.filter(filter).clone();
                let card = self.player(controller).hand.iter().copied().find(|&id| {
                    id != obj && {
                        let c = self.base_characteristics(&self.objects[id]);
                        f.matches(id, controller, &c, Some(obj), Some(controller))
                    }
                });
                // "you may behold a Jace": a Jace they control will do
                // (chosen, not revealed).
                let permanent = behold && card.is_none() && {
                    let f = &f;
                    self.permanents_of(controller).any(|id| {
                        self.characteristics(id).is_some_and(|c| {
                            f.matches(id, controller, &c, Some(obj), Some(controller))
                        })
                    })
                };
                let def = self.objects[obj].def;
                let revealed = (card.is_some() || permanent)
                    && self.choose_mid(
                        controller,
                        DecisionKind::YouMay { def },
                        vec![Choice::Accept, Choice::Decline],
                    ) == 0;
                if revealed && let Some(id) = card {
                    self.reveal_in_hand(id);
                }
                // "unless you revealed a Dragon card this way or you
                // control a Dragon".
                let untapped = revealed
                    || or.is_some_and(|c| {
                        self.condition_now(self.pool.condition(c), controller, obj)
                    });
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        tapped: enter.tapped || !untapped,
                        ..enter
                    },
                })
            }
            (
                Replacement::EnterPrepared,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => Outcome::Event(Proposed::ZoneChange {
                obj,
                to,
                to_top,
                controller,
                enter: Enter {
                    prepared: true,
                    ..enter
                },
            }),
            (
                Replacement::EnterTapped,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => Outcome::Event(Proposed::ZoneChange {
                obj,
                to,
                to_top,
                controller,
                enter: Enter {
                    tapped: true,
                    ..enter
                },
            }),
            (
                Replacement::EnterTappedAttacking,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        tapped: true,
                        attacking: true,
                        ..enter
                    },
                })
            }
            (
                Replacement::EnterWithCounters { kind, n },
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                // X of the entering spell (Endless One, CR 107.3); a count
                // ("for each other creature you control", converge's "for
                // each color of mana spent to cast it") judged for the
                // entering object as it enters.
                // Another permanent's "Each other Angel you control enters
                // with ... for each Angel you already control" (Giada):
                // counted for that permanent, by its card's counts.
                let other = c.source != obj;
                // CR 614.12: its own "As this enters, choose ..." comes
                // before a count that reads the choice ("for each creature
                // you control of the chosen type", Banner of Kinship).
                if !other
                    && matches!(n, crate::card::Num::Count(_))
                    && self.entering_chosen.is_none_or(|(o, _)| o != obj)
                    && let Some(def) = self.objects.get(obj).map(|o| o.def)
                    && let Some(k) = self.pool.get(def).enters_choice()
                {
                    let ch = self.choose_kind(controller, k, def);
                    self.entering_chosen = Some((obj, ch));
                    // The count reads it from the entering object.
                    if let Some(o) = self.objects.get_mut(obj) {
                        o.chosen = ch;
                    }
                }
                let n = match n {
                    crate::card::Num::Count(_) => {
                        let ctx = EffectCtx {
                            source: if other { c.source } else { obj },
                            controller: if other { c.controller } else { controller },
                            targets: Vec::new(),
                            division: Vec::new(),
                            legal: Vec::new(),
                            // "for each mana from a Treasure spent to cast them" (Kalain,
                            // Reclusive Painter): the entering object.
                            trigger_obj: other.then_some(obj),
                            trigger_player: None,
                            trigger_other: None,
                            trigger_amount: 0,
                            created: None,
                            revealed: Vec::new(),
                            x: self.x_of(obj),
                            did: true,
                            chosen: Chosen::None,
                            couldnt: 0,
                            created_tokens: SmallVec::new(),
                            counts: other.then_some(c.def),
                            source_left: false,
                        };
                        self.eval_num(n, &ctx)
                    }
                    n => n.eval(self.x_of(obj)),
                };
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: enter.add_counters(kind, n),
                })
            }
            // CR 702.98a: "You may have this permanent enter with an
            // additional +1/+1 counter on it."
            // CR 702.136a: riot, "If you don't, it gains haste."
            (
                Replacement::EnterWithCountersMay { kind, n, haste },
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                let def = self.objects[obj].def;
                let take = self.choose_mid(
                    controller,
                    DecisionKind::YouMay { def },
                    vec![Choice::Accept, Choice::Decline],
                ) == 0;
                let haste = enter.haste || (haste && !take);
                let enter = if take {
                    enter.add_counters(kind, n)
                } else {
                    enter
                };
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter { haste, ..enter },
                })
            }
            (
                Replacement::EnterWithCounterChoice { kinds, cond },
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                let applies = cond
                    .is_none_or(|c| self.condition_now(self.pool.condition(c), controller, obj));
                let enter = if applies {
                    let def = self.objects[obj].def;
                    let labels = kinds
                        .iter()
                        .map(|k| format!("enter with a {}", crate::decision::counter_label(*k)))
                        .collect();
                    let i = self.choose_mid_labeled(
                        controller,
                        DecisionKind::ChooseOption { def },
                        vec![Choice::Mode(0), Choice::Mode(1)],
                        labels,
                    );
                    enter.add_counters(kinds[i.min(1)], 1)
                } else {
                    enter
                };
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                })
            }
            // "your choice of two different counters on it from among
            // menace, deathtouch, and lifelink" (Grimdancer).
            (
                Replacement::EnterWithTwoCountersOf { kinds },
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                const PAIRS: [(usize, usize); 3] = [(0, 1), (0, 2), (1, 2)];
                let def = self.objects[obj].def;
                let labels = PAIRS
                    .iter()
                    .map(|(a, b)| {
                        format!(
                            "enter with a {} and a {}",
                            crate::decision::counter_label(kinds[*a]),
                            crate::decision::counter_label(kinds[*b])
                        )
                    })
                    .collect();
                let i = self.choose_mid_labeled(
                    controller,
                    DecisionKind::ChooseOption { def },
                    vec![Choice::Mode(0), Choice::Mode(1), Choice::Mode(2)],
                    labels,
                );
                let (a, b) = PAIRS[i.min(2)];
                let enter = enter.add_counters(kinds[a], 1).add_counters(kinds[b], 1);
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                })
            }
            // CR 702.82a: devour, "you may sacrifice any number of
            // creatures. This permanent enters with N times that many +1/+1
            // counters on it."
            (
                Replacement::EnterDevour { kind, n },
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                let mut cands: Vec<ObjId> = self
                    .battlefield
                    .iter()
                    .copied()
                    .filter(|id| {
                        *id != obj
                            && self.objects[*id].controller == controller
                            && self
                                .characteristics(*id)
                                .is_some_and(|c| c.types.contains(kind))
                    })
                    .collect();
                let eaten = self.choose_some(controller, &mut cands, Choice::Sacrifice);
                for id in &eaten {
                    self.sacrifice(*id);
                    self.enter_notes
                        .push((obj, crate::state::EnterNote::Devoured(*id)));
                }
                let m = n * u32::try_from(eaten.len()).unwrap_or(0);
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        counters: plus_counters(enter.counters, m),
                        ..enter
                    },
                })
            }
            // CR 702.38a: amplify, "reveal any number of cards from your
            // hand that share a creature type with it. This permanent
            // enters with N +1/+1 counters on it for each card revealed
            // this way."
            (
                Replacement::EnterAmplify(n),
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                let me = self.base_characteristics(&self.objects[obj]);
                let mut cands: Vec<ObjId> = self
                    .player(controller)
                    .hand
                    .iter()
                    .copied()
                    .filter(|id| {
                        *id != obj && {
                            let c = self.base_characteristics(&self.objects[*id]);
                            c.subtypes
                                .iter()
                                .any(|t| t.is_creature_type() && me.has_subtype(*t))
                                || me
                                    .subtypes
                                    .iter()
                                    .any(|t| t.is_creature_type() && c.has_subtype(*t))
                        }
                    })
                    .collect();
                let shown = self.choose_some(controller, &mut cands, |card| Choice::Discard {
                    card,
                    def: crate::card::CardRef(0),
                });
                for id in &shown {
                    self.reveal_in_hand(*id);
                }
                let m = n * u32::try_from(shown.len()).unwrap_or(0);
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        counters: plus_counters(enter.counters, m),
                        ..enter
                    },
                })
            }
            // "As Mimeoplasm enters, exile up to X creature cards from your
            // graveyard. It enters with three +1/+1 counters on it for each
            // creature card exiled this way." (CR 614.1c, 607.2a).
            (
                Replacement::EnterExileGraveyard { kind, n },
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                let max = self.x_of(obj) as usize;
                let mut cands: Vec<ObjId> = self
                    .player(controller)
                    .graveyard
                    .iter()
                    .copied()
                    .filter(|id| {
                        *id != obj
                            && self
                                .base_characteristics(&self.objects[*id])
                                .types
                                .contains(kind)
                    })
                    .collect();
                let mut exiled = 0u32;
                while (exiled as usize) < max && !cands.is_empty() {
                    let mut options = vec![Choice::Done];
                    options.extend(cands.iter().map(|id| Choice::Target(Target::Object(*id))));
                    let k = self.choose_mid(controller, DecisionKind::ChooseCard, options.clone());
                    let Choice::Target(Target::Object(id)) = options[k] else {
                        break;
                    };
                    cands.retain(|c| *c != id);
                    let new = self.move_object(id, Zone::Exile, false);
                    // Linked to the entering object, then to the
                    // permanent it becomes (`move_object_now`).
                    self.link_exile(obj, new, false);
                    exiled += 1;
                }
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        counters: plus_counters(enter.counters, n * exiled),
                        ..enter
                    },
                })
            }
            // "As this creature enters, mill four cards.", "As this
            // creature enters, you may return a nonland permanent you
            // control to its owner's hand. If you do, this creature enters
            // with a +1/+1 counter on it." (CR 614.1c, 614.12): the effects
            // happen now, the entering object their source; what
            // `Effect::EntersWith` gave it is taken up here.
            (
                Replacement::EnterDoing,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    mut enter,
                },
            ) => {
                let mut ctx = EffectCtx {
                    source: obj,
                    controller,
                    targets: Vec::new(),
                    division: Vec::new(),
                    legal: Vec::new(),
                    trigger_obj: None,
                    trigger_player: None,
                    trigger_other: None,
                    trigger_amount: 0,
                    created: None,
                    revealed: Vec::new(),
                    x: self.x_of(obj),
                    did: true,
                    chosen: Chosen::None,
                    couldnt: 0,
                    created_tokens: SmallVec::new(),
                    counts: None,
                    source_left: false,
                };
                // "Shimatsu enters with that many +1/+1 counters on it": what
                // these effects did "this way", apart from the resolving
                // spell's record (CR 608.2c).
                let outer = self.this_way.replace(crate::state::ThisWayLog {
                    controller: Some(controller),
                    ..Default::default()
                });
                for effect in &c.ability.then {
                    self.apply_effect(&mut ctx, effect);
                }
                self.this_way = outer;
                if !self.copy_counters.is_empty() {
                    for (_, k, n) in self.copy_counters.iter().filter(|e| e.0 == obj) {
                        enter = enter.add_counters(*k, *n);
                    }
                    self.copy_counters.retain(|e| e.0 != obj);
                }
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                })
            }
            // "Creatures you control enter as a copy of this creature."
            // (Essence of the Wild), "... of enchanted creature" (Infinite
            // Reflection): its copiable values, as a Clone's (CR 707.2).
            (Replacement::EnterAsCopy { .. } | Replacement::EnterAsCopyOfChosen, ev) => {
                let of = match c.ability.replacement {
                    Replacement::EnterAsCopy { attached: true } => {
                        self.objects.get(c.source).and_then(|o| o.attached_to)
                    }
                    // The spell's chosen creature (Mystic Reflection).
                    Replacement::EnterAsCopyOfChosen => match c.key {
                        Key::Stored(k) => match self.replacements.get(k).and_then(|e| e.redirect) {
                            Some(Target::Object(id)) => self.current_object(id),
                            _ => None,
                        },
                        _ => None,
                    },
                    _ => Some(c.source),
                };
                if let Proposed::ZoneChange { obj, .. } = ev
                    && let Some(of) = of
                    && of != obj
                    && let Some(t) = self.objects.get(of)
                    && t.zone == Zone::Battlefield
                {
                    let (def, except, sized) = (t.def, t.except, t.sized);
                    self.emit(Event::Replaced { by: c.def });
                    let s = &mut self.objects[obj];
                    s.def = def;
                    s.except = except;
                    s.sized = sized;
                    self.bump();
                    self.emit(Event::BecameCopy { obj, of: def });
                }
                Outcome::Event(ev)
            }
            // "... it enters under your control instead." (Gather
            // Specimens).
            (
                Replacement::EnterUnderYou,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    enter,
                    ..
                },
            ) => {
                self.emit(Event::Replaced { by: c.def });
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller: c.controller,
                    enter,
                })
            }
            // "This enchantment enters under the control of an opponent of
            // your choice." (Captive Audience).
            (
                Replacement::EnterUnderOpponent,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                let opponents: Vec<PlayerId> = self
                    .players_in_game()
                    .filter(|p| *p != controller)
                    .collect();
                let def = self.objects[obj].def;
                let chosen = match opponents.as_slice() {
                    [] => controller,
                    [one] => *one,
                    many => {
                        let options = many
                            .iter()
                            .map(|p| Choice::Target(crate::state::Target::Player(*p)))
                            .collect();
                        let k = self.choose_mid(
                            controller,
                            DecisionKind::ChooseOption { def },
                            options,
                        );
                        many.get(k).copied().unwrap_or(controller)
                    }
                };
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller: chosen,
                    enter,
                })
            }
            // CR 702.104a: tribute, "As this creature enters, choose an
            // opponent. That player may put an additional N +1/+1 counters
            // on it as it enters."
            (
                Replacement::EnterTribute(n),
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                let opponents: Vec<PlayerId> = self
                    .players_in_game()
                    .filter(|p| *p != controller)
                    .collect();
                let def = self.objects[obj].def;
                let chosen = match opponents.as_slice() {
                    [] => None,
                    [one] => Some(*one),
                    many => {
                        let options = many
                            .iter()
                            .map(|p| Choice::Target(crate::state::Target::Player(*p)))
                            .collect();
                        let k = self.choose_mid(
                            controller,
                            DecisionKind::ChooseOption { def },
                            options,
                        );
                        many.get(k).copied()
                    }
                };
                let paid = chosen.is_some_and(|p| {
                    self.choose_mid(
                        p,
                        DecisionKind::YouMay { def },
                        vec![Choice::Accept, Choice::Decline],
                    ) == 0
                });
                if paid {
                    self.enter_notes
                        .push((obj, crate::state::EnterNote::TributePaid));
                }
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        counters: if paid {
                            plus_counters(enter.counters, n)
                        } else {
                            enter.counters
                        },
                        ..enter
                    },
                })
            }
            // CR 702.155a: read ahead, the chapter to start at.
            (
                Replacement::EnterReadAhead,
                Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter,
                },
            ) => {
                let def = self.objects[obj].def;
                let last = self.pool.get(def).final_chapter;
                let k = if last > 1 {
                    let options = (0..usize::from(last)).map(Choice::Mode).collect();
                    let labels = (1..=last)
                        .map(|n| format!("start at chapter {n}"))
                        .collect();
                    self.choose_mid_labeled(
                        controller,
                        DecisionKind::ChooseOption { def },
                        options,
                        labels,
                    )
                } else {
                    0
                };
                // One more comes with every Saga (CR 714.3a).
                let more = u32::try_from(k).unwrap_or(0);
                Outcome::Event(Proposed::ZoneChange {
                    obj,
                    to,
                    to_top,
                    controller,
                    enter: Enter {
                        counters: match enter.counters {
                            _ if more == 0 => enter.counters,
                            Some((CounterKind::Lore, m)) => Some((CounterKind::Lore, m + more)),
                            Some(other) => Some(other),
                            None => Some((CounterKind::Lore, more)),
                        },
                        ..enter
                    },
                })
            }
            // `applies` only offers matching pairs.
            (_, ev) => Outcome::Event(ev),
        };
        if !c.ability.then.is_empty() && c.ability.replacement != Replacement::EnterDoing {
            // CR 615.5: a prevention effect's additional effects see "the
            // damage prevented this way": what the event lost (a shield
            // prevents only part, CR 615.7; unpreventable damage, none,
            // CR 615.12).
            // "Prevent that damage and <do something> that many": the
            // damage the event would have dealt, prevented or not.
            let that_much = match (c.ability.replacement, &outcome) {
                _ if c.ability.joined => that_much,
                (
                    Replacement::Prevent
                    | Replacement::PreventNext(_)
                    | Replacement::PreventNextTime,
                    Outcome::Event(Proposed::Damage { amount, .. }),
                ) => that_much.saturating_sub(*amount),
                _ => that_much,
            };
            // A spell's prevention locked to its target: "that creature"
            // in what follows is that target (Test of Faith: "For each 1
            // damage prevented this way, put a +1/+1 counter on that
            // creature").
            let targets = match (c.key, &c.ability.replaces) {
                (
                    Key::Stored(i),
                    crate::card::Replaces::Damage {
                        to: Affects::Target(n),
                        ..
                    },
                ) => self.replacements[i]
                    .target
                    .map(|t| vec![t; n + 1])
                    .unwrap_or_default(),
                (Key::Stored(i), _) if !self.replacements[i].then_targets.is_empty() => self
                    .replacements[i]
                    .then_targets
                    .iter()
                    .map(|(t, _)| *t)
                    .collect(),
                _ => Vec::new(),
            };
            let legal = match c.key {
                Key::Stored(i) if !self.replacements[i].then_targets.is_empty() => self
                    .replacements[i]
                    .then_targets
                    .iter()
                    .map(|(_, l)| *l)
                    .collect(),
                _ => vec![true; targets.len()],
            };
            let mut ctx = EffectCtx {
                source: c.source,
                controller: c.controller,
                targets,
                division: Vec::new(),
                legal,
                trigger_obj: damaged,
                // "... and that player mills that many cards" (Szadek,
                // Lord of Secrets): the damaged player.
                trigger_player: match &ev_target {
                    Some(Target::Player(p)) => Some(*p),
                    _ => None,
                },
                trigger_other: None,
                trigger_amount: that_much,
                created: None,
                revealed: Vec::new(),
                x: 0,
                did: true,
                chosen: Chosen::None,
                couldnt: 0,
                created_tokens: SmallVec::new(),
                counts: None,
                source_left: false,
            };
            // A draw the effects make isn't replaced by this ability again
            // (CR 614.5).
            let draw_key = match (c.key, c.ability.replacement) {
                (Key::Ability { source, ability }, Replacement::DrawEffects { .. }) => {
                    Some((source, ability))
                }
                _ => None,
            };
            if let Some(k) = draw_key {
                self.replacing_draw.push(k);
            }
            for effect in &c.ability.then {
                // "... remove that many +1/+1 counters from it. When one or
                // more counters are removed from this creature this way,
                // it deals that much damage to any target." (Magma
                // Pummeler): the reflexive ability triggers only if a counter
                // was removed, and "that much" stays the damage (its
                // ruling: more damage than counters still deals all of it).
                if let crate::card::Effect::RemoveCounters { kind, to, .. } = effect
                    && let Some(id) = self.recipients(&ctx, *to).first().and_then(|t| match t {
                        Target::Object(id) => Some(*id),
                        Target::Player(_) => None,
                    })
                {
                    let before = self.objects.get(id).map_or(0, |o| o.counters(*kind));
                    self.apply_effect(&mut ctx, effect);
                    let after = self.objects.get(id).map_or(0, |o| o.counters(*kind));
                    ctx.did = after < before;
                    continue;
                }
                self.apply_effect(&mut ctx, effect);
            }
            if draw_key.is_some() {
                self.replacing_draw.pop();
            }
            // "instead put that many +1/+1 counters on Szadek" in the middle
            // of combat damage: what the effects changed is read afresh.
            if c.ability.replacement == Replacement::DamageInstead {
                self.cbump();
            }
        }
        outcome
    }

    /// Whether damage can be redirected to `t` (CR 614.9): a creature or
    /// planeswalker on the battlefield, or a player still in the game.
    fn can_be_redirected_to(&self, t: Target) -> bool {
        match t {
            Target::Player(p) => self.player(p).lost.is_none(),
            Target::Object(id) => {
                self.objects
                    .get(id)
                    .is_some_and(|o| o.zone == Zone::Battlefield)
                    && self.characteristics(id).is_some_and(|c| {
                        c.is_creature() || c.types.contains(crate::card::CardType::Planeswalker)
                    })
            }
        }
    }

    /// Whether these candidates are all plain "enters tapped" (also
    /// conditional: the condition reads no other replacement's result)
    /// and "enters with counters" effects, whose order changes nothing.
    fn commute(candidates: &[Candidate]) -> bool {
        candidates.iter().all(|c| {
            c.ability.then.is_empty()
                && matches!(
                    c.ability.replaces,
                    crate::card::Replaces::Enters | crate::card::Replaces::OthersEnter { .. }
                )
                && matches!(
                    c.ability.replacement,
                    crate::card::Replacement::EnterTapped
                        | crate::card::Replacement::EnterTappedAttacking
                        | crate::card::Replacement::EnterTappedUnless(_)
                        | crate::card::Replacement::EnterPrepared
                        | crate::card::Replacement::EnterWithCounters { .. }
                        | crate::card::Replacement::EnterWithCountersIf { .. }
                        | crate::card::Replacement::EnterWithCountersMay { .. }
                )
        })
    }

    // ----- decisions in the middle of an event ------------------------------------

    /// CR 616.1: the affected player chooses which of several applicable
    /// effects applies next.
    fn choose_replacement(&mut self, player: PlayerId, candidates: &[Candidate]) -> usize {
        let options = candidates
            .iter()
            .enumerate()
            .map(|(index, c)| Choice::Replacement { index, def: c.def })
            .collect();
        self.choose_mid(player, DecisionKind::ChooseReplacement, options)
    }

    /// "Any number of" `cands`, chosen one at a time as an event is
    /// applied (devour, amplify): the first option, the default, is to
    /// stop.
    fn choose_some(
        &mut self,
        player: PlayerId,
        cands: &mut Vec<ObjId>,
        option: impl Fn(ObjId) -> Choice,
    ) -> Vec<ObjId> {
        let mut out = Vec::new();
        while !cands.is_empty() {
            let mut options = vec![Choice::Done];
            options.extend(cands.iter().map(|id| match option(*id) {
                Choice::Discard { card, .. } => Choice::Discard {
                    card,
                    def: self.objects[card].def,
                },
                c => c,
            }));
            let k = self.choose_mid(player, DecisionKind::ChooseCard, options.clone());
            let (Choice::Sacrifice(id) | Choice::Discard { card: id, .. }) = options[k] else {
                break;
            };
            cands.retain(|c| *c != id);
            out.push(id);
        }
        out
    }

    /// A decision needed while an event is being applied. On a replay the
    /// recorded answer is used; otherwise the question is recorded, the
    /// first option stands for now, and the `Engine` rolls back and asks.
    pub(super) fn choose_mid(
        &mut self,
        player: PlayerId,
        kind: DecisionKind,
        options: Vec<Choice>,
    ) -> usize {
        self.choose_mid_labeled(player, kind, options, Vec::new())
    }

    /// `choose_mid` with what each option means (`Decision::labels`), for
    /// options that don't say it themselves (`Choice::Mode`).
    pub(super) fn choose_mid_labeled(
        &mut self,
        player: PlayerId,
        kind: DecisionKind,
        options: Vec<Choice>,
        labels: Vec<String>,
    ) -> usize {
        if let Some(a) = self.mid.answers.get(self.mid.next).copied() {
            self.mid.next += 1;
            return (a as usize).min(options.len() - 1);
        }
        if self.mid.pending.is_none() {
            self.mid.pending = Some(Decision {
                player,
                kind,
                options,
                labels,
            });
        }
        0
    }

    /// CR 104.2b: an effect makes `winner` win; every opponent leaves the
    /// game.
    pub(super) fn win_game(&mut self, winner: PlayerId) {
        // "Your opponents can't win the game" (Platinum Angel).
        if self
            .players_in_game()
            .any(|p| p != winner && self.cant_lose(p))
        {
            return;
        }
        let mut losers: Vec<PlayerId> = self.players_in_game().filter(|p| *p != winner).collect();
        // CR 104.2b: each opponent would lose; a replaced loss (Exquisite
        // Archangel) leaves that player in, and the winner wins only as
        // the last player standing.
        if self.player_static_sources > 0 {
            losers.retain(|p| !self.lose_instead(*p));
            if losers.is_empty() {
                return;
            }
        }
        self.emit(Event::PlayerWon { player: winner });
        for p in losers {
            self.player_mut(p).lost = Some(LossReason::OpponentWon);
            self.emit(Event::PlayerLost {
                player: p,
                reason: LossReason::OpponentWon,
            });
        }
        self.cbump();
    }
}

impl GameState {
    /// "If you would lose the game, instead exile this creature and your
    /// life total becomes equal to your starting life total." (Exquisite
    /// Archangel; CR 614.1a): `p` would lose; if a permanent they control
    /// has that ability, it is exiled, their life total becomes the
    /// starting one (CR 119.5: gained or lost), and they don't lose.
    pub(super) fn lose_instead(&mut self, p: PlayerId) -> bool {
        if self.player_static_sources == 0 {
            return false;
        }
        let Some(src) = self
            .player_statics_of()
            .find(|(who, kind, src)| {
                *who == p
                    && *kind == crate::card::PlayerStaticKind::ExileInsteadOfLosing
                    && self
                        .objects
                        .get(*src)
                        .is_some_and(|o| o.zone == Zone::Battlefield)
            })
            .map(|(_, _, src)| src)
        else {
            return false;
        };
        self.move_object(src, Zone::Exile, true);
        let (life, goal) = (self.player(p).life, self.starting_life);
        if life < goal {
            self.gain_life(p, (goal - life).unsigned_abs());
        } else if life > goal {
            self.lose_life(p, (life - goal).unsigned_abs());
        }
        // CR 704.5b: the draw from an empty library has been dealt with.
        self.player_mut(p).drew_from_empty_library = false;
        true
    }

    /// The static replacement abilities of permanents on the battlefield
    /// that `pick` accepts and whose condition holds, as (source,
    /// controller, definition, ability). Nothing to scan without a
    /// replacement source.
    fn event_replacements(
        &self,
        pick: impl Fn(&Self, &ReplacementAbility, ObjId, PlayerId) -> bool,
    ) -> SmallVec<[(ObjId, PlayerId, CardRef, ReplacementAbility); 1]> {
        let mut out = SmallVec::new();
        if self.replacement_sources == 0 {
            return out;
        }
        let granted = self.grant_sources > 0;
        for id in &self.battlefield {
            let o = &self.objects[*id];
            if !granted && !self.flags_of(o).has_replacements() {
                continue;
            }
            let Some(c) = self.characteristics(*id) else {
                continue;
            };
            for ability in c.abilities.iter().copied() {
                let AbilityDef::Replacement(r) = self.pool.ability(ability) else {
                    continue;
                };
                if r.condition
                    .is_some_and(|k| !self.condition_now(self.pool.condition(k), o.controller, *id))
                {
                    continue;
                }
                if pick(self, r, *id, o.controller) {
                    out.push((*id, o.controller, o.def, r.clone()));
                }
            }
        }
        out
    }

    /// Draw `n` cards, one at a time (CR 121.2), after the replacements
    /// of the whole instruction: "if you would draw one or more cards, you
    /// draw that many cards plus one instead" (Quantum Riddler).
    pub(super) fn draw_n(&mut self, p: PlayerId, n: u32) {
        let mut n = n;
        if self.replacement_sources > 0 && n > 0 {
            let found = self.event_replacements(|_, r, _, ctl| {
                matches!(r.replaces, Replaces::DrawMany { whose } if who_ok(whose, ctl, p))
            });
            for (_, _, by, r) in found {
                n = many(r.replacement, n);
                self.emit(Event::Replaced { by });
            }
        }
        for _ in 0..n {
            self.draw(p);
        }
    }

    /// How many cards `p` mills when an instruction would mill `n` (CR
    /// 701.13): "they mill that many cards plus four instead" (The Water
    /// Crystal), "twice that many" (Bruvac). The milling player orders
    /// them (CR 616.1): doubling first, the fewer.
    pub(super) fn mill_count(&mut self, p: PlayerId, n: u32) -> u32 {
        if self.replacement_sources == 0 || n == 0 {
            return n;
        }
        let mut found = self.event_replacements(
            |_, r, _, ctl| matches!(r.replaces, Replaces::Mill { whose } if who_ok(whose, ctl, p)),
        );
        found.sort_by_key(|(_, _, _, r)| r.replacement != Replacement::Double);
        let mut n = n;
        for (_, _, by, r) in found {
            n = many(r.replacement, n);
            self.emit(Event::Replaced { by });
        }
        n
    }

    /// "If a creature you control would connive, instead you draw a card,
    /// then that creature connives." (Leader, Super-Genius), "... would
    /// explore, instead you scry 1, then that creature explores." (Twists
    /// and Turns): each such ability's effects, before `id` connives
    /// (`explore` false) or explores. Each applies once (CR 614.5).
    pub(super) fn before_connive_or_explore(&mut self, id: ObjId, explore: bool) {
        if self.replacement_sources == 0 {
            return;
        }
        let found = self.event_replacements(|s, r, src, ctl| match &r.replaces {
            Replaces::Connive { what } if !explore => s.filter_matches(what, id, src, ctl),
            Replaces::Explore { what } if explore => s.filter_matches(what, id, src, ctl),
            _ => false,
        });
        for (source, controller, by, r) in found {
            self.emit(Event::Replaced { by });
            let mut ctx = EffectCtx {
                source,
                controller,
                targets: Vec::new(),
                division: Vec::new(),
                legal: Vec::new(),
                trigger_obj: Some(id),
                trigger_player: None,
                trigger_other: None,
                trigger_amount: 0,
                created: None,
                revealed: Vec::new(),
                x: 0,
                did: true,
                chosen: Chosen::None,
                couldnt: 0,
                created_tokens: SmallVec::new(),
                counts: None,
                source_left: false,
            };
            for effect in &r.then {
                self.apply_effect(&mut ctx, effect);
            }
        }
    }

    /// Whether a land `controller` controls would enter untapped however
    /// it would enter ("Lands you control enter untapped.", Spelunking).
    pub(super) fn enters_untapped(&self, obj: ObjId, controller: PlayerId) -> bool {
        if !self.objects.contains_key(obj) {
            return false;
        }
        // The land it would be (CR 614.12), worked out once, if asked.
        let chars = std::cell::OnceCell::new();
        !self
            .event_replacements(|_, r, src, ctl| {
                r.replacement == Replacement::EnterUntapped
                    && matches!(&r.replaces, Replaces::OthersEnter { what }
                    if self.with_source_chosen(what, src).matches(
                        obj,
                        controller,
                        chars.get_or_init(|| self.entering_characteristics(obj, controller)),
                        Some(src),
                        Some(ctl),
                    ))
            })
            .is_empty()
    }

    /// CR 614.12: the characteristics `obj` would have on the battlefield
    /// under `controller`, for the replacement effects of other permanents
    /// that modify how it enters ("Each other Warrior creature you control
    /// enters with an additional +1/+1 counter on it" beside Xenograft
    /// naming Warrior): the continuous effects that already exist and
    /// would apply to it there, and its own static abilities, through the
    /// layers (`layers::compute_entering`). A permanent the same
    /// instruction put onto the battlefield isn't there yet
    /// (`GameState::entered_together`). With no type- or color-changing
    /// static on the battlefield or on the card itself (`DefFlags::
    /// TYPE_STATICS`), its printed values and the types it has off the
    /// battlefield, without a layer pass.
    pub(super) fn entering_characteristics(
        &self,
        obj: ObjId,
        controller: PlayerId,
    ) -> crate::state::Characteristics {
        let o = &self.objects[obj];
        if self.type_static_sources == 0 && !self.flags_of(o).has_type_statics() {
            let mut c = self.printed(o.def);
            self.add_zone_types_for(controller, &mut c);
            return c;
        }
        crate::layers::compute_entering(self, obj, controller)
    }
}

/// Whether a replacement of `whose` events, controlled by `ctl`, covers
/// player `p`'s.
fn who_ok(whose: crate::card::Who, ctl: PlayerId, p: PlayerId) -> bool {
    match whose {
        crate::card::Who::Any => true,
        crate::card::Who::You => p == ctl,
        crate::card::Who::Opponents => p != ctl,
    }
}

/// A count after a replacement of "one or more": twice, three times,
/// plus one, plus N.
fn many(r: Replacement, n: u32) -> u32 {
    match r {
        Replacement::Double => n.saturating_mul(2),
        Replacement::Triple => n.saturating_mul(3),
        Replacement::PlusOne => n.saturating_add(1),
        Replacement::PlusN { n: k, .. } => n.saturating_add(k),
        _ => n,
    }
}

/// `m` more +1/+1 counters on an entering permanent (devour, amplify,
/// tribute), with any it already enters with.
fn plus_counters(counters: Option<(CounterKind, u32)>, m: u32) -> Option<(CounterKind, u32)> {
    match counters {
        _ if m == 0 => counters,
        Some((k, c)) if k == CounterKind::PlusOnePlusOne => Some((k, c + m)),
        Some(other) => Some(other),
        None => Some((CounterKind::PlusOnePlusOne, m)),
    }
}
