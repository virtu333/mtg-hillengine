//! Abilities a permanent gives cards in a hand or graveyard (CR 113.6b;
//! `AbilityDef::CardGrant`): a way to cast them ("Each instant and sorcery
//! card in your graveyard has flashback.", "... in your hand have warp
//! {2}{R}.") or an activated ability ("Each Sliver card in each player's
//! hand has slivercycling {3}."), offered beside the cards' own.

use super::{CostBasis, Sources, Spend};
use crate::card::{
    AbilityDef, AbilityId, ActivatedAbility, ActivatedKeyword, CardGrant, CardType, Cost,
    GrantedWay, GraveRider, ObjFilter, SacCost, TypeSet,
};
use crate::decision::Choice;
use crate::ids::{ObjId, PlayerId};
use crate::mana::ManaCost;
use crate::state::{AltCast, GameState, Zone};

/// A granted way's cost (`GrantedWay`): the card's mana cost, or one
/// written.
#[derive(Clone, Copy)]
pub(in crate::engine) enum GrantCost<'a> {
    Mana,
    Fixed(&'a ManaCost),
}

impl<'a> GrantCost<'a> {
    fn of(c: Option<&'a ManaCost>) -> Self {
        c.map_or(GrantCost::Mana, GrantCost::Fixed)
    }

    /// The cost written, if any.
    fn fixed(self) -> Option<&'a ManaCost> {
        match self {
            GrantCost::Mana => None,
            GrantCost::Fixed(c) => Some(c),
        }
    }
}

/// Retrace's additional cost: a land card discarded (CR 702.81a).
static RETRACE_COST: std::sync::LazyLock<Cost> = std::sync::LazyLock::new(|| Cost {
    discard: 1,
    discard_filter: Some(ObjFilter {
        types: TypeSet::of([CardType::Land]),
        ..ObjFilter::default()
    }),
    ..Cost::default()
});

/// Jump-start's additional cost: a card discarded (CR 702.133a).
static JUMP_START_COST: std::sync::LazyLock<Cost> = std::sync::LazyLock::new(|| Cost {
    discard: 1,
    ..Cost::default()
});

/// Beam me up's creature returned (`AltCast::BeamMeUp`).
static BEAM_ME_UP_COST: std::sync::LazyLock<Cost> =
    std::sync::LazyLock::new(crate::card::beam_me_up_cost);

/// The additional cost of a way a grant gives (`AltCast::Retrace`,
/// `AltCast::JumpStart`), `None` for any other way.
pub(in crate::engine) fn granted_way_additional(alt: AltCast) -> Option<&'static Cost> {
    match alt {
        AltCast::Retrace => Some(&RETRACE_COST),
        // "by discarding a card rather than paying its mana cost": the
        // same discard (CR 118.9).
        AltCast::JumpStart | AltCast::DiscardCost => Some(&JUMP_START_COST),
        AltCast::BeamMeUp => Some(&BEAM_ME_UP_COST),
        _ => None,
    }
}

impl GameState {
    /// Whether a card grant could be in force: some card in the pool has
    /// one and a player-level static source is on the battlefield. Free
    /// in a game without such cards.
    #[inline]
    pub(in crate::engine) fn card_grants_live(&self) -> bool {
        self.pool.card_grants && self.player_static_sources > 0
            || !self.grave_turn_grants.is_empty()
    }

    /// The permission to cast `card` from its owner's graveyard a grant
    /// or an until-end-of-turn permission gives `p` (`GrantedWay::Cast`,
    /// `Effect::GraveCastTurn`), if any: one without an added cost or a
    /// finality counter first (CR 601.3: the player chooses which
    /// permission to use). Judged where the card is or, on the stack,
    /// where it was cast from.
    pub(in crate::engine) fn grave_permission<'a>(
        &'a self,
        p: PlayerId,
        card: ObjId,
    ) -> Option<&'a GraveRider> {
        let o = self.objects.get(card)?;
        if o.owner != p {
            return None;
        }
        // Fewer riders first: no added cost, then no finality counter,
        // then not once each turn.
        let rank = |r: &GraveRider| (r.costs(), r.finality, r.once || r.exile || r.each_type);
        let take = |r: &'a GraveRider, found: &mut Option<&'a GraveRider>| {
            if found.is_none_or(|b| rank(r) < rank(b)) {
                *found = Some(r);
            }
        };
        let mut found: Option<&'a GraveRider> = None;
        if !self.grave_turn_grants.is_empty() {
            let zone = if o.zone == Zone::Stack {
                o.cast.cast_from()
            } else {
                Some(o.zone)
            };
            if zone == Some(Zone::Graveyard) {
                let chars = self.base_characteristics(o);
                for (who, f, r) in &self.grave_turn_grants {
                    if *who == p && f.matches(card, o.owner, &chars, None, Some(p)) {
                        take(r, &mut found);
                    }
                }
            }
        }
        if self.pool.card_grants && self.player_static_sources > 0 {
            for (src, a, g) in self.grants_with_source(card) {
                if let GrantedWay::Cast(r) = g
                    && (!r.once || self.grave_once_open(p, src, a))
                    && (!r.each_type || self.grave_type_pick(p, src, a, card).is_some())
                {
                    take(r, &mut found);
                }
            }
        }
        found
    }

    /// Whether `p` may still use a "Once during each of your turns"
    /// permission `src`'s ability `a` gives (CR 601.3): during their own
    /// turn, not yet used this turn.
    fn grave_once_open(&self, p: PlayerId, src: ObjId, a: crate::card::AbilityId) -> bool {
        self.active_player == p && !self.activated_once.contains(&(src, a))
    }

    /// The permanent type (a `CardType` bit) `card` would use of the
    /// "a land and ... a permanent spell of each permanent type"
    /// permission `src`'s ability `a` gives `p` (Muldrotha; CR 601.3):
    /// during their own turn, one of the card's permanent types not used
    /// by that permission this turn. A land played is a land (CR 305.1);
    /// a spell of several types takes the first open of artifact,
    /// enchantment, planeswalker, battle, creature (the engine's pick).
    fn grave_type_pick(
        &self,
        p: PlayerId,
        src: ObjId,
        a: crate::card::AbilityId,
        card: ObjId,
    ) -> Option<u16> {
        if self.active_player != p {
            return None;
        }
        let o = self.objects.get(card)?;
        // A spell already cast by it has used its type (recorded as the
        // cast began); its costs and rider are still this permission's.
        if o.zone == Zone::Stack {
            return Some(0);
        }
        let def = self.pool.get(o.def);
        let used = self
            .grave_types_used
            .iter()
            .filter(|(s, b, _)| *s == src && *b == a)
            .fold(0u16, |m, (_, _, t)| m | t);
        let bit = |t: CardType| 1u16 << (t as u16);
        let order: &[CardType] = if def.is_land() {
            &[CardType::Land]
        } else {
            &[
                CardType::Artifact,
                CardType::Enchantment,
                CardType::Planeswalker,
                CardType::Battle,
                CardType::Creature,
            ]
        };
        order
            .iter()
            .find(|t| def.types.contains(**t) && used & bit(**t) == 0)
            .map(|t| bit(*t))
    }

    /// Records the permanent type a card played or cast from the
    /// graveyard by an "each permanent type" permission uses
    /// (`grave_types_used`, Muldrotha): the first such permission open
    /// for it, when no permission without that limit lets it be played.
    pub(in crate::engine) fn use_grave_type(&mut self, p: PlayerId, card: ObjId) {
        if !(self.pool.card_grants && self.player_static_sources > 0) {
            return;
        }
        if self.grave_permission(p, card).is_none_or(|r| !r.each_type) {
            return;
        }
        let found = self
            .grants_with_source(card)
            .find_map(|(src, a, g)| match g {
                GrantedWay::Cast(r) if r.each_type => {
                    self.grave_type_pick(p, src, a, card).map(|t| (src, a, t))
                }
                _ => None,
            });
        if let Some(e) = found {
            self.grave_types_used.push(e);
        }
    }

    /// The once-each-turn permission a cast of `card` from the graveyard
    /// by `rider` uses up (`activated_once`), if it is one.
    pub(in crate::engine) fn grave_once_source(
        &self,
        p: PlayerId,
        card: ObjId,
        rider: &GraveRider,
    ) -> Option<(ObjId, crate::card::AbilityId)> {
        if !rider.once {
            return None;
        }
        self.grants_with_source(card)
            .find_map(|(src, a, g)| match g {
                GrantedWay::Cast(r) if r == rider && self.grave_once_open(p, src, a) => {
                    Some((src, a))
                }
                _ => None,
            })
    }

    /// Whether `Choice::Cast` of the graveyard card `id` would cast it by
    /// a permission to cast from a graveyard (`grave_permission`): it has
    /// no other way to be cast from there that `cast_way_of` takes first
    /// (flashback, its own or given; escape; mayhem the turn it was
    /// discarded; jump-start or retrace given; aftermath; "You may cast
    /// this card from your graveyard" given until end of turn).
    pub(in crate::engine) fn grave_way_open(&self, id: ObjId, def: &crate::card::CardDef) -> bool {
        let discarded = self.mayhem_discarded.contains(&id);
        let own = def.flashback.is_some()
            || def.escape.is_some()
            || (def.mayhem.is_some() && discarded)
            || def.keywords.contains(crate::card::Keyword::Aftermath);
        let until_eot =
            self.granted_flashback.contains(&id) || self.granted_graveyard_cast.contains(&id);
        let granted = self.pool.card_grants
            && self.player_static_sources > 0
            && (self.granted_flashback(id).is_some()
                || self.granted_discard_way(id).is_some()
                || (discarded && self.granted_mayhem(id).is_some()));
        !(own || until_eot || granted)
    }

    /// The card grants in force: each with its source and the source's
    /// controller, its condition holding (CR 611.3a).
    fn card_grants_in_force(
        &self,
    ) -> impl Iterator<Item = (ObjId, PlayerId, crate::card::AbilityId, &CardGrant)> + '_ {
        // An emblem's static ability too (CR 114.4: Wrenn and Six's
        // "Instant and sorcery cards in your graveyard have retrace.").
        self.battlefield
            .iter()
            .chain(self.emblems.iter())
            .filter(|id| self.flags_of(&self.objects[**id]).has_player_static())
            .flat_map(move |id| {
                let o = &self.objects[*id];
                self.pool
                    .get(o.def)
                    .ability_ids
                    .iter()
                    .filter_map(move |a| match self.pool.ability(*a) {
                        AbilityDef::CardGrant(g)
                            if g.condition.is_none_or(|c| {
                                self.condition_now(self.pool.condition(c), o.controller, *id)
                            }) =>
                        {
                            Some((*id, o.controller, *a, &**g))
                        }
                        _ => None,
                    })
            })
    }

    /// What the grants in force give `card`: those for the zone it is in,
    /// or, for a spell, the zone it was cast from (its cost is judged as
    /// it is cast; CR 601.2f), matching its characteristics and owner.
    fn grants_of(&self, card: ObjId) -> impl Iterator<Item = &GrantedWay> + '_ {
        self.grants_with_source(card).map(|(_, _, g)| g)
    }

    /// `grants_of`, each with its source and the source's ability.
    fn grants_with_source(
        &self,
        card: ObjId,
    ) -> impl Iterator<Item = (ObjId, crate::card::AbilityId, &GrantedWay)> + '_ {
        let o = self.objects.get(card);
        let zone = o.and_then(|o| {
            if o.zone == Zone::Stack {
                o.cast.cast_from()
            } else {
                Some(o.zone)
            }
        });
        let chars = o.map(|o| self.base_characteristics(o));
        self.card_grants_in_force()
            .filter(move |(src, who, _, g)| {
                let (Some(o), Some(zone), Some(c)) = (o, zone, chars.as_ref()) else {
                    return false;
                };
                g.zone == zone
                    && (g.players || o.owner == *who)
                    && g.cards.matches(card, o.owner, c, Some(*src), Some(*who))
            })
            .map(|(src, _, a, g)| (src, a, &g.grant))
    }

    /// The flashback cost a grant gives `card`; with several, the one of
    /// least mana value (the player may choose any, CR 702.34a).
    pub(in crate::engine) fn granted_flashback(&self, card: ObjId) -> Option<GrantCost<'_>> {
        self.granted_cost(card, |g| match g {
            GrantedWay::Flashback(c) => Some(GrantCost::of(c.as_ref())),
            _ => None,
        })
    }

    /// The mayhem cost a grant gives `card`, as `granted_flashback`.
    pub(in crate::engine) fn granted_mayhem(&self, card: ObjId) -> Option<GrantCost<'_>> {
        self.granted_cost(card, |g| match g {
            GrantedWay::Mayhem(c) => Some(GrantCost::of(c.as_ref())),
            _ => None,
        })
    }

    /// The warp cost a grant gives `card` (CR 702.185a).
    fn granted_warp(&self, card: ObjId) -> Option<&ManaCost> {
        self.granted_cost(card, |g| match g {
            GrantedWay::Warp(c) => Some(GrantCost::Fixed(c)),
            _ => None,
        })
        .and_then(GrantCost::fixed)
    }

    /// Whether a grant gives `card` foretell (CR 702.143a; Dream Devourer).
    fn granted_foretell(&self, card: ObjId) -> bool {
        self.grants_of(card)
            .any(|g| matches!(g, GrantedWay::Foretell))
    }

    /// The sneak cost a grant gives `card` (CR 702.190a).
    pub(in crate::engine) fn granted_sneak(&self, card: ObjId) -> Option<&ManaCost> {
        self.granted_cost(card, |g| match g {
            GrantedWay::Sneak(c) => Some(GrantCost::Fixed(c)),
            _ => None,
        })
        .and_then(GrantCost::fixed)
    }

    /// The miracle cost a grant gives `card` (CR 702.94a).
    pub(in crate::engine) fn granted_miracle(&self, card: ObjId) -> Option<&ManaCost> {
        self.granted_cost(card, |g| match g {
            GrantedWay::Miracle(c) => Some(GrantCost::Fixed(c)),
            _ => None,
        })
        .and_then(GrantCost::fixed)
    }

    /// The way to cast from a graveyard by discarding a card a grant gives
    /// `card`: `AltCast::JumpStart` or `AltCast::Retrace` (jump-start
    /// first, with both); or by returning a creature, `AltCast::BeamMeUp`
    /// (an instant or sorcery card only).
    pub(in crate::engine) fn granted_discard_way(&self, card: ObjId) -> Option<AltCast> {
        let mut way = None;
        for g in self.grants_of(card) {
            match g {
                GrantedWay::JumpStart => return Some(AltCast::JumpStart),
                // "(Only instant and sorcery spells can be cast this
                // way.)"
                GrantedWay::BeamMeUp
                    if self.objects.get(card).is_some_and(|o| {
                        let d = self.pool.get(o.def);
                        d.is_instant() || d.is_sorcery()
                    }) =>
                {
                    way = Some(AltCast::BeamMeUp);
                }
                GrantedWay::Retrace => way = Some(AltCast::Retrace),
                _ => {}
            }
        }
        way
    }

    fn granted_cost<'a>(
        &'a self,
        card: ObjId,
        pick: impl Fn(&'a GrantedWay) -> Option<GrantCost<'a>>,
    ) -> Option<GrantCost<'a>> {
        let own = self
            .objects
            .get(card)
            .map_or(0, |o| self.pool.get(o.def).mana_cost.mana_value());
        self.grants_of(card)
            .filter_map(pick)
            .min_by_key(|c| c.fixed().map_or(own, ManaCost::mana_value))
    }

    /// The cost a granted way pays instead of the mana cost (`cost_of`'s
    /// base): a granted flashback, mayhem, or warp cost written as mana.
    /// `None`: the way is the card's own, or its cost is the mana cost.
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn granted_way_cost(&self, b: &CostBasis) -> Option<&ManaCost> {
        if !self.card_grants_live() {
            return None;
        }
        let def = b.def;
        if b.flashback && def.flashback.is_none() && b.alt == AltCast::None {
            return self.granted_flashback(b.id).and_then(GrantCost::fixed);
        }
        match b.alt {
            AltCast::Mayhem if def.mayhem.is_none() => {
                self.granted_mayhem(b.id).and_then(GrantCost::fixed)
            }
            AltCast::Warp if def.warp.is_none() => self.granted_warp(b.id),
            AltCast::Miracle if def.miracle.is_none() => self.granted_miracle(b.id),
            AltCast::Sneak if def.sneak.is_none() => self.granted_sneak(b.id),
            _ => None,
        }
    }

    /// The activated abilities grants give `card` where it is.
    fn granted_abilities(&self, card: ObjId) -> impl Iterator<Item = AbilityId> + '_ {
        self.grants_of(card).filter_map(|g| match g {
            GrantedWay::Ability(a) => Some(*a),
            _ => None,
        })
    }

    /// The priority options grants give `p`'s cards (`priority_options`):
    /// casting a graveyard card with flashback or mayhem, a hand card for
    /// its warp cost, and the abilities activated from those zones.
    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_lines)] // one block per granted way
    pub(in crate::engine) fn card_grant_options(
        &self,
        p: PlayerId,
        sorcery_timing: bool,
        sources: &Sources,
        changers: &[ObjId],
        options: &mut Vec<Choice>,
    ) {
        // A permanent with some other player static (most of them, in a
        // random game) makes grants live: with no grant in force and no
        // until-end-of-turn permission, every query below finds nothing,
        // and each would scan the battlefield again for each card.
        if self.grave_turn_grants.is_empty() && self.card_grants_in_force().next().is_none() {
            return;
        }
        let ps = self.player(p);
        for id in &ps.graveyard {
            let id = *id;
            let def = self.pool.get(self.objects[id].def);
            for a in self.granted_abilities(id) {
                if let AbilityDef::Activated(ab) = self.pool.ability(a)
                    && ab.from_graveyard
                {
                    self.graveyard_ability_options(p, id, a, ab, sorcery_timing, sources, options);
                }
            }
            // CR 601.3, 305.1: "During your turn, you may play cards from
            // your graveyard." (Hades), a land with a land play.
            if def.is_land() {
                if sorcery_timing
                    && !options.contains(&Choice::PlayLand(id))
                    && self.grave_permission(p, id).is_some_and(|r| r.lands)
                    && self.may_play_another_land(p)
                {
                    options.push(Choice::PlayLand(id));
                }
                continue;
            }
            // A card a permission lets its player play (`Cast` for its
            // mana cost) may still be cast by a way given to it
            // (`CastGraveyardWay`).
            let own = self.grave_way_choice(p, id);
            if options.contains(&own) {
                continue;
            }
            // CR 702.190a: "You may cast creature spells from your
            // graveyard using their sneak abilities." (Ninja Teen).
            if self.step == crate::turn::Step::DeclareBlockers
                && self.granted_sneak(id).is_some()
                && self.sneak_castable(p, def, id, sources)
            {
                options.push(Choice::CastSneak(id));
            }
            // CR 702.34a: cast with flashback, for the granted cost.
            if def.flashback.is_none()
                && let Some(cost) = self.granted_flashback(id)
                && (cost.fixed().is_some() || !def.no_mana_cost)
                && self.granted_castable(
                    p,
                    &CostBasis {
                        flashback: true,
                        ..self.offer_basis(p, id, def, AltCast::None)
                    },
                    sorcery_timing,
                    sources,
                    changers,
                )
            {
                options.push(own);
                continue;
            }
            // CR 702.133a, 702.81a: jump-start or retrace, for its mana
            // cost and a card (a land card) discarded besides.
            if def.flashback.is_none()
                && !def.no_mana_cost
                && self.granted_flashback(id).is_none()
                && let Some(alt) = self.granted_discard_way(id)
            {
                let add = granted_way_additional(alt).expect("a discard way");
                let none = if alt == AltCast::BeamMeUp {
                    !self.beam_candidate_exists(p, id)
                } else {
                    self.discard_candidates(p, add.discard_filter.as_ref(), id)
                        .is_empty()
                };
                if none {
                    continue;
                }
                if self.granted_castable(
                    p,
                    &CostBasis {
                        flashback: matches!(alt, AltCast::JumpStart | AltCast::BeamMeUp),
                        ..self.offer_basis(p, id, def, alt)
                    },
                    sorcery_timing,
                    sources,
                    changers,
                ) {
                    options.push(own);
                }
                continue;
            }
            // Mayhem: a card its owner discarded this turn.
            if def.mayhem.is_none()
                && self.mayhem_discarded.contains(&id)
                && let Some(cost) = self.granted_mayhem(id)
                && (cost.fixed().is_some() || !def.no_mana_cost)
                && self.granted_castable(
                    p,
                    &self.offer_basis(p, id, def, AltCast::Mayhem),
                    sorcery_timing,
                    sources,
                    changers,
                )
            {
                options.push(own);
                continue;
            }
            // CR 601.3: "You may cast artifact spells from your graveyard
            // by paying 3 life in addition to paying their other costs."
            // (Noctis): for its costs and the rider's, with its usual
            // timing. A card's own way from the graveyard comes first
            // (`cast_way_of` takes the same order).
            if self.grave_way_open(id, def)
                && let Some(r) = self.grave_permission(p, id)
                && self.additional_payable(p, &r.cost(), id)
                && self.granted_castable(
                    p,
                    &self.offer_basis(p, id, def, AltCast::None),
                    sorcery_timing,
                    sources,
                    changers,
                )
                && !options.contains(&Choice::Cast(id))
            {
                options.push(Choice::Cast(id));
            }
        }
        if !ps.outside.is_empty() {
            self.outside_options(p, sorcery_timing, sources, changers, options);
        }
        self.hand_grant_options(p, sorcery_timing, sources, changers, options);
    }

    /// `card_grant_options` for `p`'s cards outside the game (CR 400.11a;
    /// `PlayerState::outside`): "you may play a permanent card you own
    /// from outside the game" (The Holodeck), a land with a land play, a
    /// spell for its costs, each with its usual timing (CR 305.1, 601.3).
    pub(in crate::engine) fn outside_options(
        &self,
        p: PlayerId,
        sorcery_timing: bool,
        sources: &Sources,
        changers: &[ObjId],
        options: &mut Vec<Choice>,
    ) {
        for id in &self.player(p).outside {
            let id = *id;
            if self.outside_permission(p, id).is_none() && !self.outside_plays.contains(&p) {
                continue;
            }
            let def = self.pool.get(self.objects[id].def);
            if def.is_land() {
                if sorcery_timing
                    && self.may_play_another_land(p)
                    && !options.contains(&Choice::PlayLand(id))
                {
                    options.push(Choice::PlayLand(id));
                }
            } else if !options.contains(&Choice::Cast(id))
                && self.castable(p, def, id, sorcery_timing, sources, changers)
            {
                options.push(Choice::Cast(id));
            }
        }
    }

    /// The permission (its source and the source's ability) that lets `p`
    /// play `card`, one of their cards outside the game
    /// (`GraveRider::outside`), if any: its "Once during each of your
    /// turns" still open.
    pub(in crate::engine) fn outside_permission(
        &self,
        p: PlayerId,
        card: ObjId,
    ) -> Option<(ObjId, AbilityId)> {
        let o = self.objects.get(card)?;
        if o.owner != p || o.zone != Zone::Command {
            return None;
        }
        let chars = self.base_characteristics(o);
        self.card_grants_in_force()
            .find(|(src, who, a, g)| {
                *who == p
                    && matches!(&g.grant, GrantedWay::Cast(r)
                        if r.outside && (!r.once || self.grave_once_open(p, *src, *a)))
                    && g.cards
                        .matches(card, o.owner, &chars, Some(*src), Some(*who))
            })
            .map(|(src, _, a, _)| (src, a))
    }

    /// `p` plays (casts, or plays as a land) `card`, one of their cards
    /// outside the game: it leaves the sideboard, and the permission's
    /// "Once during each of your turns" is used. Nothing for any other
    /// card.
    pub(in crate::engine) fn take_from_outside(&mut self, p: PlayerId, card: ObjId) {
        let Some(i) = self.player(p).outside.iter().position(|c| *c == card) else {
            return;
        };
        // A permanent's permission first; else a "this turn" one (Wish).
        if let Some(key) = self.outside_permission(p, card) {
            self.activated_once.push(key);
        } else if let Some(w) = self.outside_plays.iter().position(|x| *x == p) {
            self.outside_plays.remove(w);
        }
        let ps = self.player_mut(p);
        ps.outside.remove(i);
        ps.sideboard.remove(i);
    }

    /// The options to activate the abilities granted to `p`'s cards in
    /// exile (`GameState::exile_abilities`; Q, Stacking the Deck): its
    /// owner activates it (CR 602.2), with its conditions, timing, costs
    /// (mana, cards from the hand) and targets.
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn exile_ability_options(
        &self,
        p: PlayerId,
        sorcery_timing: bool,
        sources: &Sources,
        options: &mut Vec<Choice>,
    ) {
        for &(id, a) in &self.exile_abilities {
            if !self
                .objects
                .get(id)
                .is_some_and(|o| o.zone == Zone::Exile && o.owner == p)
            {
                continue;
            }
            let AbilityDef::Activated(ab) = self.pool.ability(a) else {
                continue;
            };
            if !((!ab.sorcery_speed || sorcery_timing)
                && self.activation_allowed(ab, a, p, id)
                && (ab.per_turn == 0
                    || self
                        .activated_once
                        .iter()
                        .filter(|x| **x == (id, a))
                        .count()
                        < usize::from(ab.per_turn))
                && self.payable_for(
                    p,
                    sources,
                    &self.activation_mana(id, ab, p),
                    Spend::Ability(
                        self.characteristics(id).as_ref(),
                        crate::card::SpendWays::of_ability(ab),
                    ),
                )
                && self.targets_available(p, &ab.targets, Some(id)))
            {
                continue;
            }
            // "Exile a card from your hand": one option per card that
            // could be exiled, none without enough of them.
            if ab.cost.discard > 0 {
                let c = self.discard_candidates(p, ab.cost.discard_filter.as_ref(), id);
                if c.len() < ab.cost.discard as usize {
                    continue;
                }
                for d in c {
                    options.push(Choice::Activate {
                        source: id,
                        ability: a,
                        sacrifice: None,
                        discard: Some(d),
                    });
                }
                continue;
            }
            options.push(Choice::Activate {
                source: id,
                ability: a,
                sacrifice: None,
                discard: None,
            });
        }
    }

    /// `p` plays the land `card` from their graveyard: a "Once during each
    /// of your turns, you may play ... from your graveyard" permission it
    /// is played by is used (The Holodeck), unless a permission without
    /// that limit lets it be played.
    pub(in crate::engine) fn use_grave_land_once(&mut self, p: PlayerId, card: ObjId) {
        let Some(r) = self.grave_permission(p, card).filter(|r| r.once).cloned() else {
            return;
        };
        if let Some(key) = self.grave_once_source(p, card, &r) {
            self.activated_once.push(key);
        }
    }

    /// `card_grant_options` for `p`'s hand: abilities activated from it,
    /// foretell, and warp.
    fn hand_grant_options(
        &self,
        p: PlayerId,
        sorcery_timing: bool,
        sources: &Sources,
        changers: &[ObjId],
        options: &mut Vec<Choice>,
    ) {
        for id in &self.player(p).hand {
            let id = *id;
            let def = self.pool.get(self.objects[id].def);
            for a in self.granted_abilities(id) {
                if let AbilityDef::Activated(ab) = self.pool.ability(a)
                    && ab.from_hand
                {
                    self.hand_ability_options(p, id, a, ab, sorcery_timing, sources, options);
                }
            }
            // CR 702.143a: foretell, any time during its owner's turn, for
            // {2} (mana restricted to foretelling may pay it).
            if def.foretell.is_none()
                && !def.is_land()
                && (p == self.active_player || self.foretell_any_turn(p))
                && self.granted_foretell(id)
                && !options.contains(&Choice::Foretell(id))
                && self.payable_for(
                    p,
                    sources,
                    &self.foretell_cost(p).requirements(0),
                    Spend::Foretell,
                )
            {
                options.push(Choice::Foretell(id));
            }
            // CR 702.185a: cast for the warp cost instead, with a
            // permanent spell's timing.
            if def.warp.is_none()
                && !def.is_land()
                && self.granted_warp(id).is_some()
                && !options.contains(&Choice::CastWarp(id))
                && (sorcery_timing || self.has_flash(p, def, id))
                && self.alt_payable(p, id, def, AltCast::Warp, sources, changers)
                && self.targets_available(p, def.unkicked_cast_targets(), Some(id))
            {
                options.push(Choice::CastWarp(id));
            }
        }
    }

    /// Whether `b`'s spell may be cast now: its timing, its cost
    /// (`basis_payable`), and its targets.
    fn granted_castable(
        &self,
        p: PlayerId,
        b: &CostBasis,
        sorcery_timing: bool,
        sources: &Sources,
        changers: &[ObjId],
    ) -> bool {
        let (def, id) = (b.def, b.id);
        (sorcery_timing || def.is_instant() || self.has_flash(p, def, id))
            && self.basis_payable(b, sources, changers)
            && ((!def.spree.is_empty() || !def.tiered.is_empty()) && def.modes().is_some()
                || self.way_targets_available(p, def, id))
    }

    /// The options to activate `ab` (ability `a`) of the card `id` in
    /// `p`'s hand (cycling, CR 702.29): mana, or life ("Cycling—Pay 2
    /// life.", CR 119.4); instant speed unless "Activate only as a
    /// sorcery" (transmute, CR 702.53a).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn hand_ability_options(
        &self,
        p: PlayerId,
        id: ObjId,
        a: AbilityId,
        ab: &ActivatedAbility,
        sorcery_timing: bool,
        sources: &Sources,
        options: &mut Vec<Choice>,
    ) {
        if !(ab.from_hand
            && (!ab.sorcery_speed || sorcery_timing)
            && self.activation_allowed(ab, a, p, id)
            // "only once each turn" (forecast, CR 702.57b).
            && (ab.per_turn == 0
                || self
                    .activated_once
                    .iter()
                    .filter(|x| **x == (id, a))
                    .count()
                    < usize::from(ab.per_turn))
            && (ab.cost.life == 0
                || self.player(p).life >= i32::try_from(ab.cost.life).unwrap_or(i32::MAX))
            && self.payable_for(
                p,
                sources,
                &self.activation_mana(id, ab, p),
                Spend::Ability(
                    self.characteristics(id).as_ref(),
                    crate::card::SpendWays::of_ability(ab),
                ),
            )
            && self.targets_available(p, &ab.targets, Some(id)))
        {
            return;
        }
        // CR 702.49a: one option per unblocked attacker that could be
        // returned.
        if ab.keyword == Some(ActivatedKeyword::Ninjutsu) {
            for c in self.unblocked_attackers(p) {
                options.push(Choice::Activate {
                    source: id,
                    ability: a,
                    sacrifice: Some(c),
                    discard: None,
                });
            }
            return;
        }
        // "Cycling—Sacrifice a land." (Edge of Autumn): one option per
        // permanent that could be sacrificed, none without one.
        if let Some(SacCost::Filter(f)) = &ab.cost.sacrifice {
            let c = self.sacrifice_candidates(p, f, id);
            if c.len() < ab.cost.chosen_count() {
                return;
            }
            for s in c {
                options.push(Choice::Activate {
                    source: id,
                    ability: a,
                    sacrifice: Some(s),
                    discard: None,
                });
            }
            return;
        }
        options.push(Choice::Activate {
            source: id,
            ability: a,
            sacrifice: None,
            discard: None,
        });
    }

    /// The options to activate `ab` (ability `a`) of the card `id` in
    /// `p`'s graveyard (CR 702.84a and friends: unearth).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn graveyard_ability_options(
        &self,
        p: PlayerId,
        id: ObjId,
        a: AbilityId,
        ab: &ActivatedAbility,
        sorcery_timing: bool,
        sources: &Sources,
        options: &mut Vec<Choice>,
    ) {
        if !((ab.from_graveyard || ab.from_exile)
            && (!ab.sorcery_speed || sorcery_timing)
            && self.activation_allowed(ab, a, p, id)
            && self.payable_for(
                p,
                sources,
                &self.activation_mana(id, ab, p),
                Spend::Ability(
                    self.characteristics(id).as_ref(),
                    crate::card::SpendWays::of_ability(ab),
                ),
            )
            && self.targets_available(p, &ab.targets, Some(id))
            // "Mill four cards", "Sacrifice a Swamp and a Forest".
            && self.other_costs_payable(p, &ab.cost, id))
        {
            return;
        }
        // "Exile an instant or sorcery card from your graveyard" beside
        // it: other cards, enough.
        if let Some(g) = &ab.cost.exile_cards
            && !g.x
            && self.exile_candidates(p, g.filter.as_ref(), id).len() < g.n as usize
        {
            return;
        }
        // "{2}{B}, Tap an untapped creature you control: Return this card
        // from your graveyard ...".
        if ab.cost.taps_chosen() {
            for c in self.tap_cost_options(p, ab, id, sources) {
                options.push(Choice::Activate {
                    source: id,
                    ability: a,
                    sacrifice: c,
                    discard: None,
                });
            }
            return;
        }
        // "{2}, Sacrifice an artifact or creature: Return this card from
        // your graveyard ...": one option per permanent that could be
        // sacrificed, none without enough of them.
        if let Some(SacCost::Filter(f)) = &ab.cost.sacrifice {
            let c = self.sacrifice_candidates(p, f, id);
            if c.len() < ab.cost.chosen_count() {
                return;
            }
            for s in c {
                options.push(Choice::Activate {
                    source: id,
                    ability: a,
                    sacrifice: Some(s),
                    discard: None,
                });
            }
            return;
        }
        // "{2}{U}, Discard two cards: Return this card from your graveyard
        // ...": one option per card that could be discarded, none without
        // enough of them.
        if ab.cost.discard > 0 {
            let mut c = self.discard_candidates(p, ab.cost.discard_filter.as_ref(), id);
            if c.len() < ab.cost.discard as usize {
                return;
            }
            if ab.cost.discard_random {
                c.truncate(1);
            }
            for d in c {
                options.push(Choice::Activate {
                    source: id,
                    ability: a,
                    sacrifice: None,
                    discard: Some(d),
                });
            }
            return;
        }
        options.push(Choice::Activate {
            source: id,
            ability: a,
            sacrifice: None,
            discard: None,
        });
    }
}

impl GameState {
    /// CR 118.9: the alternative cost a static ability of one of
    /// `changers` gives `p`'s spell `def`, cast as the card `id`
    /// (`SpellGrant::alt`: "You may pay {W}{U}{B}{R}{G} rather than pay
    /// the mana cost for spells you cast."), with its source and ability:
    /// the first that applies. `used_ok`: a once-each-turn grant counts
    /// though used this turn (the spell on the stack used it).
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn granted_alt(
        &self,
        p: PlayerId,
        def: &crate::card::CardDef,
        id: ObjId,
        changers: &[ObjId],
        used_ok: bool,
    ) -> Option<(ObjId, AbilityId, &Cost, bool)> {
        for src in changers {
            for a in &self.pool.get(self.objects[*src].def).ability_ids {
                if let AbilityDef::CostChange(cc) = self.pool.ability(*a)
                    && let Some(g) = &cc.grant
                    && let Some(c) = g.alt.as_deref()
                    && (used_ok || !g.alt_once || !self.activated_once.contains(&(*src, *a)))
                    && self.cost_change_applies(cc, p, def, id, *src)
                {
                    return Some((*src, *a, c, g.alt_once));
                }
            }
        }
        None
    }

    /// Whether `p` may cast the card `id` as `def` now for an alternative
    /// cost a permanent gives it (`granted_alt`; `Choice::CastAlt` of a
    /// card without one of its own): with its usual timing, the cost's
    /// other parts payable ("collect evidence 10"), the rest of its
    /// costs payable, and its targets available.
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn granted_alt_castable(
        &self,
        p: PlayerId,
        def: &crate::card::CardDef,
        id: ObjId,
        sorcery_timing: bool,
        sources: &Sources,
        changers: &[ObjId],
    ) -> bool {
        if def.alt_cost.is_some()
            || def.is_land()
            || def.additional.sacrifice.is_some()
            || def.additional_or.is_some()
            || !(sorcery_timing || def.is_instant() || self.has_flash(p, def, id))
        {
            return false;
        }
        let Some((_, _, cost, _)) = self.granted_alt(p, def, id, changers, false) else {
            return false;
        };
        if !self.additional_payable(p, cost, id)
            || !self.alt_payable(p, id, def, AltCast::Granted, sources, changers)
        {
            return false;
        }
        match def.modes() {
            Some(modes) => modes
                .iter()
                .any(|m| self.targets_available(p, &m.targets, Some(id))),
            None => self.spell_targets_available(p, def, id),
        }
    }

    /// The parts other than mana of the granted alternative cost `spell`
    /// was cast for (`AltCast::Granted`), if it has any.
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn granted_alt_rest(&self, spell: ObjId) -> Option<Cost> {
        let o = &self.objects[spell];
        let def = self.pool.get(o.def);
        let (_, _, c, _) =
            self.granted_alt(o.controller, def, spell, &self.cost_changers(), true)?;
        let rest = Cost {
            mana: ManaCost::default(),
            ..c.clone()
        };
        (rest != Cost::default()).then_some(rest)
    }
}
