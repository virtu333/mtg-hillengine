//! Object and zone primitives: creation, zone changes (CR 400.7), drawing,
//! tapping, life, damage, destruction. Events that can be replaced (zone
//! changes, damage, life gain, draws, counters) go through `propose`, which
//! runs stage 1 of the pipeline (`replace`) and then performs what is left.

use rand::seq::SliceRandom;
use smallvec::SmallVec;

use super::replace::{Enter, Proposed};
use crate::card::CounterKind;
use crate::card::{CardRef, DefFlags, Keyword, TurnEvent};
use crate::event::Event;
use crate::ids::{ObjId, PlayerId};
use crate::state::{
    Affected, AltCast, CastInfo, Chosen, GameObject, GameState, LastKnown, ObjKind, Target, Zone,
};

impl GameState {
    // ----- the event pipeline ------------------------------------------------------

    /// Stage 2 of the pipeline: make an event happen (see `propose`). For
    /// zone changes, the new object's id.
    pub(super) fn perform(&mut self, ev: Proposed) -> Option<ObjId> {
        match ev {
            Proposed::Damage {
                source,
                target,
                amount,
                combat,
            } => {
                self.deal_damage_now(source, target, amount, combat);
                None
            }
            Proposed::GainLife { player, amount } => {
                self.change_life(player, i32::try_from(amount).unwrap_or(i32::MAX));
                None
            }
            Proposed::LoseLife { player, amount } => {
                self.change_life(player, -i32::try_from(amount).unwrap_or(i32::MAX));
                None
            }
            Proposed::Draw { player } => {
                self.draw_now(player);
                None
            }
            Proposed::ZoneChange {
                obj,
                to,
                to_top,
                controller,
                mut enter,
            } => {
                // "Creature cards in graveyards and libraries can't enter
                // the battlefield." (Grafdigger's Cage): it stays put.
                if to == Zone::Battlefield
                    && self.player_static_sources > 0
                    && self.enter_banned(obj)
                {
                    return None;
                }
                // "Lands you control enter untapped." (Spelunking).
                if enter.tapped
                    && to == Zone::Battlefield
                    && self.replacement_sources > 0
                    && self.enters_untapped(obj, controller)
                {
                    enter.tapped = false;
                }
                Some(self.move_object_now(obj, to, to_top, controller, enter))
            }
            Proposed::AddCounters { obj, kind, n } => {
                self.add_counters_now(obj, kind, n);
                None
            }
            Proposed::Destroy { obj, by_rule, .. } => {
                self.destroy_now(obj, by_rule);
                None
            }
        }
    }

    // ----- objects and zones -------------------------------------------------

    pub(super) fn new_object(&mut self, def: CardRef, owner: PlayerId, zone: Zone) -> ObjId {
        let timestamp = self.tick();
        if zone == Zone::Graveyard && self.pool.get(def).graveyard_active() {
            self.player_mut(owner).flashback_in_graveyard += 1;
        }
        if zone == Zone::Exile && self.pool.get(def).exile_cast {
            self.player_mut(owner).exile_cast_cards += 1;
        }
        if zone == Zone::Graveyard && self.pool.get(def).flags().has_graveyard_trigger() {
            self.graveyard_trigger_cards += 1;
        }
        if zone == Zone::Graveyard && self.pool.get(def).graveyard_statics {
            self.graveyard_static_cards += 1;
            self.cbump();
        }
        if zone == Zone::Exile && self.pool.get(def).exile_works {
            self.exile_works_cards += 1;
        }
        // A card with dredge anywhere in the game: one effect can put it
        // into a graveyard and then draw ("Discard your hand, then draw
        // two cards", Dangerous Wager with Shenanigans in hand), and the
        // draw then asks (CR 702.52a) with no action in between.
        if self.pool.get(def).dredge > 0 {
            self.dredge_cards += 1;
        }
        if self.pool.get(def).pick_cost {
            self.pick_cost_cards += 1;
        }
        // "If the amount of mana spent to cast that spell was less than its
        // mana value" (Unravel): from now on every cast records what was
        // spent, the spell it checks being cast before it.
        if self.pool.get(def).flags().watches_underpaid() {
            self.spent_watchers += 1;
        }
        // "Counter target spell if no mana was spent to cast it." (Nix):
        // an instant or sorcery asking about another spell's mana, cast
        // from wherever it is, never on the battlefield to be counted
        // there.
        {
            let d = self.pool.get(def);
            if d.flags().watches_spent()
                && (d.types.contains(crate::card::CardType::Instant)
                    || d.types.contains(crate::card::CardType::Sorcery))
            {
                self.spent_watchers += 1;
            }
        }
        // A Saga with read ahead chooses its chapter as it enters (CR
        // 702.155b), however it gets there.
        // So does an Aura put onto the battlefield other than by resolving
        // (CR 303.4f): a token copy of a Role (Replicator copying a Cursed
        // Role) or an Aura card returned is attached to what its
        // controller chooses. Only whether the count is zero matters.
        if self.pool.get(def).flags().has_enters_choice()
            || self.pool.get(def).read_ahead
            || (self.enters_choice_cards == 0 && self.pool.get(def).enchant().is_some())
        {
            self.enters_choice_cards += 1;
        }
        if self.pool.get(def).abilities.iter().any(|a| {
            matches!(a, crate::card::AbilityDef::Replacement(r)
                if matches!(r.replaces, crate::card::Replaces::ThisToGraveyard))
        }) {
            self.own_graveyard_replacers += 1;
        }
        // A copy of a card made in exile to be cast (CR 707.12) is counted
        // there ("cards you own in exile", Crackling Drake) until it is
        // cast or ceases to exist (`remove_from_game`). A card brought
        // from outside the game into a library or a hand (a wish) changes
        // what a static counting those reads.
        if (zone == Zone::Exile && self.exile_static_sources > 0)
            || (zone == Zone::Library && self.library_static_sources > 0)
            || (zone == Zone::Hand && self.turn_static_sources > 0)
        {
            self.cbump();
        }
        self.objects.insert(GameObject {
            def,
            card: def,
            except: None,
            cast: CastInfo::default(),
            kind: ObjKind::Card,
            owner,
            controller: owner,
            zone,
            tapped: false,
            damage: 0,
            deathtouch_damage: false,
            controlled_since_turn_start: false,
            marks: 0,
            chosen: Chosen::None,
            alt: AltCast::None,
            timestamp,
            targets: SmallVec::new(),
            counters: SmallVec::new(),
            attached_to: None,
            ability: None,
            revealed: 0,
            sized: 0,
        })
    }

    pub(super) fn remove_from_zone_list(&mut self, id: ObjId) {
        let obj = &self.objects[id];
        let (zone, owner) = (obj.zone, obj.owner);
        let list: &mut Vec<ObjId> = match zone {
            Zone::Battlefield => &mut self.battlefield,
            Zone::Stack => &mut self.stack,
            Zone::Command => return,
            Zone::PhasedOut => {
                self.phased_out.retain(|p| p.id != id);
                return;
            }
            z => self.player_mut(owner).zone_mut(z),
        };
        if let Some(i) = list.iter().position(|x| *x == id) {
            list.remove(i);
        }
    }

    /// Move an object to another zone, subject to replacement effects
    /// ("exile it instead", "enters tapped"). It becomes a new object with a
    /// new id (CR 400.7); the old id is remembered in `lki`. `to_top` places
    /// it on top of a library or stack; otherwise at the bottom. A permanent
    /// entering this way is controlled by its owner.
    pub(super) fn move_object(&mut self, id: ObjId, to: Zone, to_top: bool) -> ObjId {
        let controller = self.objects[id].owner;
        self.propose(Proposed::ZoneChange {
            obj: id,
            to,
            to_top,
            controller,
            enter: Enter::default(),
        })
        .unwrap_or(id)
    }

    /// Put a permanent onto the battlefield under `controller`'s control
    /// (a resolving permanent spell, CR 608.3), subject to replacement
    /// effects.
    pub(super) fn put_onto_battlefield(&mut self, id: ObjId, controller: PlayerId) -> ObjId {
        self.put_onto_battlefield_with(id, controller, Enter::default())
    }

    /// `put_onto_battlefield` with how the effect says it enters ("with a
    /// +1/+1 counter on it"), before replacement effects.
    pub(super) fn put_onto_battlefield_with(
        &mut self,
        id: ObjId,
        controller: PlayerId,
        mut enter: Enter,
    ) -> ObjId {
        // "You may have this land enter tapped as a copy of any land on
        // the battlefield" (Vesuva), a Clone put onto the battlefield or a
        // token copy of a Clone card: the copy is chosen before other
        // replacement effects apply (CR 614.12). A resolving spell chose
        // already (`choose_copy_on_resolving`).
        if self.enters_choice_cards > 0 && self.objects[id].zone != Zone::Stack {
            let card = self.objects[id].card;
            if let Some((_, way)) = self.pool.get(card).enters_as_copy()
                && self.choose_copy_on_entering(id, controller)
                && way.tapped
            {
                enter.tapped = true;
            }
        }
        // Dominion Saboteur: the copied permanent's counters
        // (`choose_copy_on_entering`); an entering permanent carries at
        // most two kinds (`Enter::add_counters`).
        if !self.copy_counters.is_empty() {
            for (_, k, n) in self.copy_counters.iter().filter(|c| c.0 == id) {
                enter = enter.add_counters(*k, *n);
            }
            self.copy_counters.retain(|c| c.0 != id);
        }
        self.propose(Proposed::ZoneChange {
            obj: id,
            to: Zone::Battlefield,
            to_top: true,
            controller,
            enter,
        })
        .unwrap_or(id)
    }

    /// CR 702.145b: "If it is night and this permanent is represented by a
    /// double-faced card, it enters transformed." The definition a
    /// permanent enters as.
    fn daybound_entering(&self, def: CardRef) -> CardRef {
        if self.desig.day_night != crate::state::DayNight::Night || self.mark_sources == 0 {
            return def;
        }
        let d = self.pool.get(def);
        if d.marks.has(crate::card::Marks::DAYBOUND)
            && d.layout == crate::card::Layout::Transform
            && let Some(back) = d.faces.first()
        {
            return *back;
        }
        def
    }

    /// Whether a permanent of `def` enters with counters by its own rules
    /// (`entering_counters`): loyalty, defense, a Saga's lore counter,
    /// modular, graft, vanishing, fading.
    pub(super) fn enters_with_own_counters(&self, def: CardRef) -> bool {
        let d = self.pool.get(def);
        (d.types.contains(crate::card::CardType::Planeswalker) && d.loyalty > 0)
            || (d.types.contains(crate::card::CardType::Battle) && d.defense > 0)
            || d.final_chapter > 0
            || d.modular + d.graft + d.vanishing + d.fading > 0
    }

    /// Counters a permanent enters the battlefield with: those the event
    /// says ("with a +1/+1 counter"), and a planeswalker's printed loyalty
    /// (CR 306.5b), less two for each Phyrexian symbol paid with life
    /// (`life_symbols`) if it's compleated (CR 702.150a). Nothing off the
    /// battlefield.
    fn entering_counters(
        &self,
        def: CardRef,
        to: Zone,
        enter: Enter,
        life_symbols: u8,
    ) -> SmallVec<[(CounterKind, u32); 2]> {
        let mut counters = SmallVec::new();
        if to != Zone::Battlefield {
            return counters;
        }
        let given = [enter.counters, enter.more]
            .into_iter()
            .flatten()
            .filter(|(_, n)| *n > 0)
            .count();
        for (kind, n) in [enter.counters, enter.more].into_iter().flatten() {
            if n > 0 {
                counters.push((kind, n));
            }
        }
        let d = self.pool.get(def);
        if d.types.contains(crate::card::CardType::Planeswalker) && d.loyalty > 0 {
            // CR 702.150a: compleated, "that many loyalty counters minus
            // two for each of those mana symbols".
            let less = if d.compleated {
                2 * u32::from(life_symbols)
            } else {
                0
            };
            let n = d.loyalty.saturating_sub(less);
            // "Each planeswalker you control enters with an additional
            // loyalty counter on it" (Oath of Gideon): with those the event
            // gives, not a second entry of the same kind.
            if n > 0 {
                match counters
                    .iter_mut()
                    .find(|(k, _)| *k == CounterKind::Loyalty)
                {
                    Some((_, m)) => *m += n,
                    None => counters.push((CounterKind::Loyalty, n)),
                }
            }
        }
        // CR 310.4b: a battle enters with its printed defense in defense
        // counters.
        if d.types.contains(crate::card::CardType::Battle) && d.defense > 0 {
            counters.push((CounterKind::Defense, d.defense));
        }
        // CR 714.3a: a Saga enters with a lore counter (with read ahead's
        // others, CR 702.155a).
        if d.final_chapter > 0 {
            match counters.iter_mut().find(|(k, _)| *k == CounterKind::Lore) {
                Some((_, n)) => *n += 1,
                None => counters.push((CounterKind::Lore, 1)),
            }
        }
        // CR 702.43a, 702.58a: modular's and graft's counters; CR 702.63a:
        // vanishing's time counters.
        for (kind, extra) in [
            (CounterKind::PlusOnePlusOne, d.modular + d.graft),
            (CounterKind::Time, d.vanishing),
            // CR 702.32a: fading's fade counters.
            (CounterKind::Fade, d.fading),
        ] {
            if extra == 0 {
                continue;
            }
            match counters.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, n)) => *n += extra,
                None => counters.push((kind, extra)),
            }
        }
        // Doubling Season and the like on the counters it enters with by
        // its own rules (CR 122.6); those the event gave were replaced
        // already. (A kind in both is counted with the event's.)
        if enter.intrinsic_doubled > 0 || enter.intrinsic_plus > 0 || enter.intrinsic_halved > 0 {
            for (_, n) in counters.iter_mut().skip(given) {
                *n = (*n << enter.intrinsic_doubled.min(16)) + u32::from(enter.intrinsic_plus);
                *n >>= enter.intrinsic_halved.min(31);
            }
        }
        counters
    }

    /// The zone change itself (stage 2). A copy effect set on the object
    /// before it enters the battlefield (Clone, a token copy) carries over;
    /// leaving the battlefield, the object is its printed card again (CR
    /// 400.7, 707.?).
    #[allow(clippy::too_many_lines)]
    fn move_object_now(
        &mut self,
        id: ObjId,
        to: Zone,
        to_top: bool,
        controller: PlayerId,
        enter: Enter,
    ) -> ObjId {
        // "If this would be put into a graveyard from anywhere, exile it
        // instead." (a disturbed card's back face, CR 702.146).
        // CR 122.1h: a permanent with a finality counter on it that would
        // be put into a graveyard from the battlefield is exiled instead.
        // CR 702.84a: an unearthed permanent that would leave the
        // battlefield is exiled instead of put anywhere else.
        let to = if (to == Zone::Graveyard
            && (self.pool.get(self.objects[id].def).graveyard_exile
                || (self.objects[id].zone == Zone::Battlefield
                    && self.objects[id].counters(CounterKind::Finality) > 0)))
            || (self.objects[id].zone == Zone::Battlefield
                && self.objects[id].exile_on_leave()
                && to != Zone::Battlefield)
        {
            Zone::Exile
        } else {
            to
        };
        let characteristics = self
            .characteristics(id)
            .expect("moving an object that exists");
        // A spell cast this turn, as it last existed on the stack (CR
        // 608.2h): a type Leyline of Transformation gave it or took away
        // while it was there. Only then can it differ from the cast.
        if self.objects[id].zone == Zone::Stack
            && (self.zone_type_sources > 0 || !self.cast_as.is_empty())
        {
            self.note_cast_as(id, characteristics);
        }
        let characteristics_is_land = characteristics.is_land();
        let characteristics_is_artifact = characteristics
            .types
            .contains(crate::card::CardType::Artifact);
        self.remove_from_zone_list(id);
        let old = self.objects.remove(id).expect("object exists");
        if old.zone == Zone::Battlefield && self.pool.is_face_down(old.def) {
            self.face_down_count = self.face_down_count.saturating_sub(1);
        }
        if old.zone == Zone::Battlefield && to == Zone::Graveyard && characteristics.is_creature() {
            self.log_event(TurnEvent::Died, old.controller, 1);
            self.died_this_turn.push((
                id,
                old.controller,
                characteristics,
                old.kind == crate::state::ObjKind::Token,
            ));
        }
        // Revolt: under its controller's control as it left.
        if old.zone == Zone::Battlefield {
            self.log_event(TurnEvent::PermanentLeft, old.controller, 1);
            if characteristics.is_creature() {
                self.log_event(TurnEvent::CreatureLeft, old.controller, 1);
            }
            // Void (CR 702.185): "a nonland permanent left the battlefield
            // this turn".
            if !characteristics_is_land {
                self.log_event(TurnEvent::NonlandLeft, old.controller, 1);
            }
            if to == Zone::Graveyard {
                // By the graveyard's owner (CR 404.1: its owner's
                // graveyard): "if an enchantment was put into your
                // graveyard from the battlefield this turn".
                self.log_typed(TurnEvent::ToGraveyard, old.owner, characteristics.types);
                if characteristics_is_artifact {
                    self.log_event(TurnEvent::ArtifactToGraveyard, old.controller, 1);
                }
            }
            // "if a permanent was returned to your hand from the
            // battlefield this turn": by its owner.
            if to == Zone::Hand {
                self.log_event(TurnEvent::ReturnedToHand, old.owner, 1);
            }
        }
        // CR 700.11: its owner descended if a permanent card went to their
        // graveyard (a token is no card).
        if to == Zone::Graveyard && old.kind == crate::state::ObjKind::Card {
            let types = self.pool.get(old.card).types;
            if types.is_permanent_type() {
                self.log_event(TurnEvent::Descended, old.owner, 1);
            }
            // "if a creature card was put into your graveyard from anywhere
            // this turn".
            self.log_typed(TurnEvent::CardToGraveyard, old.owner, types);
            if types.contains(crate::card::CardType::Creature) {
                self.log_event(TurnEvent::CreatureCardToGraveyard, old.owner, 1);
            }
            if old.zone == Zone::Library {
                self.log_event(TurnEvent::LibraryToGraveyard, old.owner, 1);
            }
        }
        // "if one or more cards were put into exile this turn".
        if to == Zone::Exile && old.zone != Zone::Exile {
            if old.kind == crate::state::ObjKind::Card {
                self.log_event(TurnEvent::Exiled, old.owner, 1);
            }
            if old.zone == Zone::Battlefield && characteristics.is_creature() {
                self.log_event(TurnEvent::CreatureExiled, old.controller, 1);
            }
        }
        // "if one or more cards left your graveyard this turn".
        if old.zone == Zone::Graveyard {
            self.log_event(TurnEvent::LeftGraveyard, old.owner, 1);
        }
        let mut old_flags = self.flags_of(&old);
        if old.marks & crate::state::OBJ_MERGED != 0 {
            old_flags = old_flags.union(self.merged_flags(id));
        }
        let (attacking, blocking) = match &self.combat {
            Some(c) if old.zone == Zone::Battlefield => (
                c.attackers.iter().any(|a| a.id == id),
                c.blocked_by(id).is_some(),
            ),
            _ => (false, false),
        };
        self.lki.insert(
            id,
            LastKnown {
                object: old.clone(),
                characteristics,
                moved_to: None,
                attacking,
                blocking,
            },
        );
        // Locked-in effects stop applying to the object (CR 611.2c);
        // nothing else about them changes.
        for e in &mut self.effects {
            if let Affected::Objects(set) = &mut e.affected {
                set.retain(|x| *x != id);
            }
        }
        self.effects
            .retain(|e| !matches!(&e.affected, Affected::Objects(set) if set.is_empty()));
        let timestamp = self.tick();
        let (def, except) = if to == Zone::Battlefield {
            // CR 709.5d: a Room that wasn't cast as a half enters with
            // neither door unlocked.
            match self.pool.get(old.def).doors.as_deref() {
                Some(d) if d.root == old.def => (d.none, old.except),
                _ => (self.daybound_entering(old.def), old.except),
            }
        } else {
            (old.card, None)
        };
        // CR 601.2b: the Phyrexian symbols its caster paid with life, for
        // compleated (CR 702.150a); forgotten as the spell leaves the
        // stack.
        let life_symbols = if old.zone == Zone::Stack && !self.phyrexian_life.is_empty() {
            match self.phyrexian_life.iter().position(|(s, _)| *s == id) {
                Some(i) => self.phyrexian_life.swap_remove(i).1,
                None => 0,
            }
        } else {
            0
        };
        let counters = self.entering_counters(def, to, enter, life_symbols);
        self.shield_counters |= counters.iter().any(|(k, _)| *k == CounterKind::Shield);
        self.trigger_counters |= counters.iter().any(|(k, _)| k.triggers());
        // CR 614.12: "As this enters, choose ..." is chosen before it
        // enters, by the player it enters under.
        let early = self
            .entering_chosen
            .take_if(|(o, _)| *o == id)
            .map(|(_, c)| c);
        let chosen = if to == Zone::Battlefield {
            match early {
                Some(c) => c,
                None => self
                    .pool
                    .get(def)
                    .enters_choice()
                    .map_or(Chosen::None, |k| self.choose_kind(controller, k, def)),
            }
        } else {
            Chosen::None
        };
        // CR 722.3a: "enters prepared", only a permanent with a prepare
        // spell.
        let prepared = enter.prepared && to == Zone::Battlefield && self.has_prepare_spell(def);
        if prepared {
            self.prepared_ever += 1;
        }
        let new = self.objects.insert(GameObject {
            def,
            card: old.card,
            except,
            kind: old.kind,
            owner: old.owner,
            controller: if to == Zone::Battlefield {
                controller
            } else {
                old.owner
            },
            zone: to,
            tapped: enter.tapped && to == Zone::Battlefield,
            damage: 0,
            deathtouch_damage: false,
            controlled_since_turn_start: false,
            marks: if to == Zone::Battlefield {
                let mut m = crate::state::OBJ_ECHO_DUE;
                if enter.haste {
                    m |= crate::state::OBJ_RIOT_HASTE;
                }
                if prepared {
                    m |= crate::state::OBJ_PREPARED;
                }
                m
            } else {
                0
            },
            chosen,
            // CR 702.62a: a creature cast by suspend has haste.
            alt: if old.zone == Zone::Stack
                && to == Zone::Battlefield
                && matches!(
                    old.alt,
                    AltCast::Suspend
                        | AltCast::Escape
                        | AltCast::Dash
                        | AltCast::Sneak
                        | AltCast::WebSlinging
                        | AltCast::Impending
                        // "If that creature was cast for its warp cost"
                        // (Full Bore).
                        | AltCast::Warp
                ) {
                old.alt
            } else if old.zone == Zone::Stack
                && to == Zone::Battlefield
                && old.alt == AltCast::AltCost
                && self.pool.get(def).blitz
            {
                // CR 702.152a: cast for its blitz cost.
                AltCast::Blitz
            } else if old.zone == Zone::Stack
                && to == Zone::Battlefield
                && old.alt == AltCast::AltCost
                && self.pool.get(def).prowl
            {
                // CR 702.76a: cast for its prowl cost.
                AltCast::Prowl
            } else if old.zone == Zone::Stack
                && to == Zone::Battlefield
                && matches!(old.alt, AltCast::AltCost | AltCast::Madness)
            {
                // "if its surge cost was paid", "if its madness cost was
                // paid" (`StaticCondition::AltPaid`).
                old.alt
            } else {
                AltCast::None
            },
            // CR 702.33c: a permanent spell's kicker was paid, so the
            // permanent was kicked.
            cast: if old.zone == Zone::Stack && to == Zone::Battlefield {
                old.cast.kept_by_permanent()
            } else if to == Zone::Battlefield && matches!(old.zone, Zone::Graveyard | Zone::Exile) {
                // "if it entered from a graveyard" (Breathless Knight).
                let mut c = CastInfo::default();
                c.set_entered_from(old.zone);
                c
            } else if to == Zone::Graveyard && old.zone == Zone::Battlefield {
                // "that was put there from the battlefield this turn".
                let mut c = CastInfo::default();
                c.set_entered_from(Zone::Battlefield);
                c
            } else {
                CastInfo::default()
            },
            timestamp,
            // CR 303.4f: an Aura spell with "Enchant player" enters attached
            // to the player it targets; a permanent's `targets` holds that
            // player (`GameObject::attached_player`).
            targets: if old.zone == Zone::Stack && to == Zone::Battlefield {
                match old.targets.first() {
                    Some(Target::Player(p)) if self.pool.get(def).enchant().is_some() => {
                        SmallVec::from_slice(&[Target::Player(*p)])
                    }
                    _ => SmallVec::new(),
                }
            } else {
                SmallVec::new()
            },
            counters,
            // CR 303.4f: an Aura spell enters attached to its target, so its
            // "When this Aura enters, if enchanted creature ..." sees what
            // it enchants (CR 603.4).
            attached_to: if old.zone == Zone::Stack && to == Zone::Battlefield {
                match old.targets.first() {
                    Some(Target::Object(t)) if self.pool.get(def).enchant().is_some() => Some(*t),
                    _ => None,
                }
            } else {
                None
            },
            ability: None,
            revealed: 0,
            // Copiable values, kept onto the battlefield like `except`.
            sized: if to == Zone::Battlefield {
                old.sized
            } else {
                0
            },
        });
        if let Some(l) = self.lki.get_mut(&id) {
            l.moved_to = Some(new);
        }
        // A copy "until end of turn" as it enters (Cursed Mirror).
        if !self.copy_eot_pending.is_empty()
            && let Some(i) = self.copy_eot_pending.iter().position(|p| p.0 == id)
        {
            let (_, back, except, sized) = self.copy_eot_pending.swap_remove(i);
            if to == Zone::Battlefield {
                let copied = self.objects[new].def;
                self.temp_copies.push(crate::state::TempCopy {
                    obj: new,
                    def: back,
                    except,
                    sized,
                    copied,
                    next_turn_of: None,
                    linked: None,
                    end_step: false,
                });
            }
        }
        // A copy of a merged permanent entering keeps its merged abilities
        // (CR 730.2a), before the board counts take it in.
        if to == Zone::Battlefield && old.zone != Zone::Battlefield && !self.merged.is_empty() {
            self.merged_entering(id, new);
        }
        // "As this creature enters, choose another creature you control."
        // (Dauntless Bodyguard, CR 614.12): one of the creatures its
        // controller already controls, remembered for "the chosen
        // creature".
        if to == Zone::Battlefield
            && self.enters_choice_cards > 0
            && self.pool.get(def).enters_choice()
                == Some(crate::card::ChoiceKind::OtherCreatureYouControl)
        {
            let options: Vec<crate::decision::Choice> = self
                .battlefield
                .iter()
                .copied()
                .filter(|o| {
                    *o != new
                        && self.objects[*o].controller == controller
                        && self.characteristics(*o).is_some_and(|c| c.is_creature())
                })
                .map(|o| crate::decision::Choice::Target(crate::state::Target::Object(o)))
                .collect();
            if !options.is_empty() {
                let k = self.choose_mid(
                    controller,
                    crate::decision::DecisionKind::ChooseCard,
                    options.clone(),
                );
                if let Some(crate::decision::Choice::Target(crate::state::Target::Object(o))) =
                    options.get(k)
                {
                    self.chosen_links.push((new, *o));
                    // "The chosen creature gets +3/+3" reads the link.
                    self.cbump();
                }
            }
        }
        // "As this Equipment enters, choose a creature you control it could
        // be attached to. If you do, it enters attached to that creature."
        // (Grifter's Blade, CR 301.5c).
        if to == Zone::Battlefield
            && self.enters_choice_cards > 0
            && self.pool.get(def).enters_choice()
                == Some(crate::card::ChoiceKind::CreatureYouControlAttach)
        {
            let options: Vec<crate::decision::Choice> = self
                .battlefield
                .iter()
                .copied()
                .filter(|o| {
                    *o != new
                        && self.objects[*o].controller == controller
                        && self.characteristics(*o).is_some_and(|c| c.is_creature())
                        && self.is_legal_attachment(crate::card::TargetSpec::Creature, *o)
                        && self.can_be_equipped(*o)
                        && self.attach_only_ok(new, *o)
                })
                .map(|o| crate::decision::Choice::Target(crate::state::Target::Object(o)))
                .collect();
            if !options.is_empty() {
                let k = self.choose_mid(
                    controller,
                    crate::decision::DecisionKind::ChooseCard,
                    options.clone(),
                );
                if let Some(crate::decision::Choice::Target(crate::state::Target::Object(o))) =
                    options.get(k)
                {
                    self.objects[new].attached_to = Some(*o);
                    self.cbump();
                }
            }
        }
        // CR 110.2a: under another player's control than its owner's, it
        // stays theirs when control is recomputed (`sync_control`).
        if to == Zone::Battlefield && controller != old.owner {
            self.entered_under.push((new, controller));
        }
        // "instead it enters tapped and attacking" (Kira Nerys, Firebrand;
        // CR 506.3a): attacking what an attacking creature its controller
        // controls attacks (the player's choice in the rules; the engine
        // takes the first such creature's).
        if let Some(at) = enter.attacking_at
            && to == Zone::Battlefield
        {
            self.enter_attacking(new, at);
        } else if enter.attacking
            && to == Zone::Battlefield
            && let Some(c) = &self.combat
            && let Some(at) = c
                .attackers
                .iter()
                .find(|a| {
                    self.objects
                        .get(a.id)
                        .is_some_and(|o| o.controller == controller)
                })
                .map(|a| a.attacking)
        {
            self.enter_attacking(new, at);
        }
        // CR 714.3a: its controller put a lore counter on the Saga as it
        // entered ("During any turn you put a lore counter on this Saga").
        if to == Zone::Battlefield && self.objects[new].counters(CounterKind::Lore) > 0 {
            self.lore_put_this_turn.push(new);
        }
        // CR 607.2a: a card the resolving ability of a permanent that
        // refers to "cards exiled with" it exiles is linked to it.
        if let Some(src) = self.linking
            && to == Zone::Exile
            && old.zone != Zone::Exile
        {
            self.link_exile(src, new, false);
        }
        // CR 607.2a: what the spell's costs exiled ("behold a Kithkin and
        // exile it") is linked to the permanent it becomes.
        // What it exiled as it entered (Mimeoplasm, Revered One), from
        // wherever it entered.
        if !self.linked_exiles.is_empty() && to == Zone::Battlefield {
            for l in &mut self.linked_exiles {
                if l.source == id {
                    l.source = new;
                }
            }
        }
        // What it devoured or whether its tribute was paid as it entered
        // (noted for the object about to enter).
        if !self.enter_notes.is_empty() && to == Zone::Battlefield {
            for n in &mut self.enter_notes {
                if n.0 == id {
                    n.0 = new;
                }
            }
        }
        // CR 601.2h: the permanent a spell becomes remembers the mana
        // spent to cast it ("if {B} was spent to cast it").
        if !self.spent_mana.is_empty()
            && old.zone == Zone::Stack
            && to == Zone::Battlefield
            && let Some(i) = self.spent_mana.iter().position(|(o, _)| *o == id)
        {
            self.spent_mana[i].0 = new;
        }
        // CR 702.51c: the permanent remembers what convoked its spell.
        if !self.convoked.is_empty()
            && old.zone == Zone::Stack
            && to == Zone::Battlefield
            && let Some(i) = self.convoked.iter().position(|(o, _)| *o == id)
        {
            self.convoked[i].0 = new;
        }
        // "If a creature card was exiled this way" (CR 608.2c).
        if let Some(log) = &mut self.this_way {
            log.moved.push(crate::state::Moved {
                old: id,
                new,
                from: old.zone,
                to,
                owner: old.owner,
                sacrificed: false,
                destroyed: false,
                modified: false,
            });
        }
        // CR 702.109a: a dashed permanent returns to its owner's hand at
        // the beginning of the next end step.
        // Spider Climb cast any time a sorcery couldn't have been: its
        // permanent is sacrificed at the beginning of the next cleanup step.
        let cleanup = old.cast.instant_timing();
        if to == Zone::Battlefield
            && old.zone == Zone::Stack
            && (matches!(old.alt, AltCast::Dash | AltCast::Warp)
                || cleanup
                || old.alt == AltCast::AltCost && self.pool.get(def).blitz)
        {
            // CR 702.185a: a warped permanent is exiled at the next end
            // step.
            let ability = self.pool.builtin(if cleanup {
                crate::card::Builtin::CleanupSacrifice
            } else if old.alt == AltCast::AltCost {
                crate::card::Builtin::BlitzSacrifice
            } else if old.alt == AltCast::Warp {
                crate::card::Builtin::WarpExile
            } else {
                crate::card::Builtin::DashReturn
            });
            self.delayed_triggers.push(crate::state::DelayedTrigger {
                controller,
                ability: crate::state::StackAbility {
                    ability,
                    source: new,
                    def,
                    trigger_obj: Some(new),
                    trigger_player: None,
                    trigger_amount: 0,
                },
                this_turn: false,
                forever: false,
                watch_source: false,
                turn: self.turn_number,
                until: crate::state::DelayedUntil::ThisTurn,
                chosen: crate::state::Chosen::None,
            });
        }
        if old.zone == Zone::Battlefield {
            // CR 506.4: a permanent that leaves the battlefield leaves combat.
            self.remove_from_combat(id);
            self.count_sources(old_flags, self.legend_of(&old), false);
        }
        if to == Zone::Battlefield {
            self.entered_this_turn.push((controller, new));
            self.log_event(TurnEvent::Entered, controller, 1);
            if characteristics_is_land {
                // Landfall: "you had a land enter the battlefield under
                // your control this turn".
                self.log_event(TurnEvent::LandEntered, controller, 1);
            }
            if characteristics_is_artifact {
                self.log_event(TurnEvent::ArtifactEntered, controller, 1);
            }
            if characteristics.is_creature() {
                self.log_event(TurnEvent::CreatureEntered, controller, 1);
            }
            if !characteristics_is_land {
                self.log_event(TurnEvent::NonlandEntered, controller, 1);
            }
            let flags = self.flags_of(&self.objects[new]);
            self.count_sources(flags, self.legend_of(&self.objects[new]), true);
            if self.pool.is_face_down(def) {
                self.face_down_count += 1;
                // "if a face-down creature entered the battlefield under
                // your control this turn".
                self.log_event(TurnEvent::FaceDownEntered, controller, 1);
            }
        }
        match to {
            Zone::Battlefield => self.battlefield.push(new),
            Zone::Stack => self.stack.push(new),
            Zone::Command => {}
            Zone::Library => {
                let lib = &mut self.player_mut(old.owner).library;
                if to_top {
                    lib.push(new);
                } else {
                    lib.insert(0, new);
                }
            }
            z => self.player_mut(old.owner).zone_mut(z).push(new),
        }
        if old.kind == ObjKind::Token && to != Zone::Battlefield {
            self.stray_tokens.push(new);
        }
        if old.kind == ObjKind::Card && self.pool.get(old.card).graveyard_active() {
            if old.zone == Zone::Graveyard {
                let n = &mut self.player_mut(old.owner).flashback_in_graveyard;
                *n = n.saturating_sub(1);
            }
            if to == Zone::Graveyard {
                self.player_mut(old.owner).flashback_in_graveyard += 1;
            }
        }
        if old.kind == ObjKind::Card && self.pool.get(old.card).exile_cast {
            if old.zone == Zone::Exile {
                let n = &mut self.player_mut(old.owner).exile_cast_cards;
                *n = n.saturating_sub(1);
            }
            if to == Zone::Exile {
                self.player_mut(old.owner).exile_cast_cards += 1;
            }
        }
        // A static ability that works from the graveyard starts or stops
        // applying (CR 113.6b).
        if old.kind == ObjKind::Card
            && self.pool.get(old.card).graveyard_statics
            && (old.zone == Zone::Graveyard || to == Zone::Graveyard)
        {
            if old.zone == Zone::Graveyard {
                self.graveyard_static_cards = self.graveyard_static_cards.saturating_sub(1);
            }
            if to == Zone::Graveyard {
                self.graveyard_static_cards += 1;
            }
            self.cbump();
        }
        if old.kind == ObjKind::Card && self.pool.get(old.card).flags().has_graveyard_trigger() {
            if old.zone == Zone::Graveyard {
                self.graveyard_trigger_cards = self.graveyard_trigger_cards.saturating_sub(1);
            }
            if to == Zone::Graveyard {
                self.graveyard_trigger_cards += 1;
            }
        }
        if old.zone == Zone::Exile
            && (old.cast.adventure()
                || matches!(
                    old.alt,
                    AltCast::Foretold | AltCast::Plotted | AltCast::Airbent
                ))
        {
            let n = &mut self.player_mut(old.owner).adventures_in_exile;
            *n = n.saturating_sub(1);
        }
        if old.kind == ObjKind::Card && self.pool.get(old.card).exile_works {
            if old.zone == Zone::Exile {
                self.exile_works_cards = self.exile_works_cards.saturating_sub(1);
            }
            if to == Zone::Exile {
                self.exile_works_cards += 1;
            }
        }
        if old.zone == Zone::Exile && old.alt == AltCast::Suspended {
            self.suspended_count = self.suspended_count.saturating_sub(1);
        }
        if old.zone == Zone::Stack && !self.x_values.is_empty() {
            // CR 107.3m: the permanent's enters triggers keep the spell's X.
            if to == Zone::Battlefield {
                let x = self.x_of(id);
                if x > 0 {
                    self.entered_x.push((new, x));
                }
            }
            self.x_values.retain(|(s, _)| *s != id);
        }
        if old.zone == Zone::Stack && !self.divisions.is_empty() {
            self.divisions.retain(|(s, _)| *s != id);
        }
        if old.zone == Zone::Stack && !self.splices.is_empty() {
            self.splices.retain(|s| s.spell != id);
        }
        // Graveyards feed characteristic-defining abilities (Tarmogoyf).
        let affects_chars = |z: Zone| matches!(z, Zone::Battlefield | Zone::Graveyard);
        // A static counting cards in hand (Empyrial Armor) sees hand moves.
        let hand_static = (old.zone == Zone::Hand || to == Zone::Hand)
            && self.turn_static_sources > 0
            && self
                .battlefield
                .iter()
                .any(|b| self.pool.get(self.objects[*b].def).hand_static);
        // "As long as you own a card in exile that has an Adventure".
        let exile_static =
            (old.zone == Zone::Exile || to == Zone::Exile) && self.exile_static_sources > 0;
        // "As long as a library has twenty or fewer cards in it" (a draw).
        let library_static =
            (old.zone == Zone::Library || to == Zone::Library) && self.library_static_sources > 0;
        if affects_chars(old.zone)
            || affects_chars(to)
            || hand_static
            || exile_static
            || library_static
        {
            self.cbump();
        } else {
            self.bump();
        }
        // "If it's neither day nor night, it becomes day as this creature
        // enters." (CR 731.1)
        if to == Zone::Battlefield
            && self.mark_sources > 0
            && self.desig.day_night == crate::state::DayNight::Neither
            && self
                .pool
                .get(self.objects[new].def)
                .marks
                .has(crate::card::Marks::BECOMES_DAY)
        {
            self.set_day_night(true);
        }
        // CR 730.3: a merged permanent's other components go where it
        // goes; a copy of one keeps its merged abilities onto the
        // battlefield (as `except` does).
        let components = if self.merged.is_empty() {
            SmallVec::new()
        } else {
            self.merged_zone_change(id)
        };
        self.emit(Event::ZoneChange {
            old: id,
            new,
            def: old.def,
            from: old.zone,
            to,
        });
        // CR 122.6: counters a permanent enters with are put on it, so a
        // Saga's first lore counter triggers its chapter I (CR 714.3a).
        if to == Zone::Battlefield && self.objects[new].counters.iter().any(|(_, n)| *n > 0) {
            let entered: SmallVec<[(CounterKind, u32); 2]> =
                self.objects[new].counters.iter().copied().collect();
            let by = self
                .effect_controller
                .unwrap_or(self.objects[new].controller);
            for (kind, n) in entered {
                if n > 0 {
                    if kind == CounterKind::PlusOnePlusOne {
                        self.log_event(TurnEvent::PlusCountersBy, by, 1);
                    }
                    // Asked once per player each turn (the cache was bumped
                    // as it entered).
                    if self.tallied(TurnEvent::CountersOnCreatureBy, by) == 0
                        && self.characteristics(new).is_some_and(|c| c.is_creature())
                    {
                        self.log_event(TurnEvent::CountersOnCreatureBy, by, 1);
                    }
                    // CR 702.155c: a Saga with read ahead entering with
                    // lore counters triggers only its chosen chapter.
                    let before = if kind == CounterKind::Lore
                        && self.pool.get(self.objects[new].def).read_ahead
                    {
                        n - 1
                    } else {
                        0
                    };
                    if self.object_first_watchers > 0 {
                        self.note_object_event(new, crate::card::ObjEvent::CountersPut);
                        if kind == CounterKind::Charge {
                            self.note_object_event(new, crate::card::ObjEvent::ChargeCountersPut);
                        }
                        if kind == CounterKind::PlusOnePlusOne {
                            self.note_object_event(new, crate::card::ObjEvent::PlusOneCountersPut);
                        }
                    }
                    self.emit(Event::CountersAdded {
                        obj: new,
                        kind,
                        n: n - before,
                        by,
                        before,
                    });
                }
            }
        }
        // CR 709.5h: a Room entering with a door unlocked (its half was
        // cast) unlocks that door as it enters.
        if to == Zone::Battlefield
            && let Some(doors) = self.pool.get(def).doors.as_deref()
        {
            let unlocked = doors.unlocked(def);
            for door in 0..2u8 {
                if unlocked[usize::from(door)] {
                    self.emit(Event::Unlocked {
                        obj: new,
                        door,
                        fully: unlocked == [true, true],
                    });
                }
            }
        }
        if old.zone == Zone::Battlefield && !self.linked_exiles.is_empty() {
            self.return_exiled_until(id);
        }
        for c in components {
            if self
                .objects
                .get(c)
                .is_some_and(|o| o.zone == Zone::PhasedOut)
            {
                let owner = self.objects[c].owner;
                self.move_object_now(c, to, to_top, owner, Enter::default());
            }
        }
        // CR 712.21: a melded permanent leaving the battlefield puts both
        // its cards into the new zone.
        if old.zone == Zone::Battlefield
            && !self.melded.is_empty()
            && let Some(i) = self.melded.iter().position(|(p, _)| *p == id)
        {
            let (_, other) = self.melded.swap_remove(i);
            if self
                .objects
                .get(other)
                .is_some_and(|o| o.zone == Zone::Exile)
            {
                let owner = self.objects[other].owner;
                self.move_object_now(other, to, to_top, owner, Enter::default());
            }
        }
        new
    }

    /// Link `card`, in exile, to the permanent `source` (CR 607.2a), or
    /// mark an existing link as lasting until it leaves (CR 610.3).
    pub(super) fn link_exile(&mut self, source: ObjId, card: ObjId, until: bool) {
        if let Some(l) = self
            .linked_exiles
            .iter_mut()
            .find(|l| l.source == source && l.card == card)
        {
            l.until |= until;
        } else {
            self.linked_exiles.push(crate::state::LinkedExile {
                source,
                card,
                until,
                to_hand: false,
                chosen: false,
                turn: self.turn_number,
            });
        }
        // "You may play that card until you exile another card with this
        // creature." (CR 607.2a): a new card linked to the source ends
        // the permission for the ones before it.
        if let Some(e) = &mut self.exile_casts
            && e.playable.iter().any(|pe| {
                pe.until == crate::card::PlayUntil::UntilAnotherExiled
                    && pe.source == source
                    && pe.card != card
            })
        {
            e.playable.retain(|pe| {
                pe.until != crate::card::PlayUntil::UntilAnotherExiled
                    || pe.source != source
                    || pe.card == card
            });
        }
        // A permission to cast the linked cards with a rider ("Mana of any
        // type can be spent to cast those spells", a finality counter):
        // offers and payment look for it from now on (`permission_rider`).
        if let Some(s) = self.objects.get(source)
            && self.pool.get(s.def).ability_ids.iter().any(|a| {
                matches!(self.pool.ability(*a), crate::card::AbilityDef::PlayExiled { more, .. }
                    if more.spend != crate::card::SpendAs::Normal || more.finality)
            })
        {
            self.exile_casts.get_or_insert_with(Box::default).riders = true;
        }
        // Counts and conditions read the links.
        self.cbump();
    }

    /// How many cards `source` exiled are still in exile, all or
    /// matching `f` (CR 607.2a).
    pub(crate) fn count_exiled_with(
        &self,
        source: ObjId,
        f: Option<&crate::card::ObjFilter>,
        you: PlayerId,
    ) -> usize {
        self.exiled_with(source)
            .filter(|id| self.card_matches(*id, f, you))
            .count()
    }

    /// The card types among the cards `source` exiled (CR 607.2a).
    /// Whether the cards exiled with `source` share a card type: the card
    /// types common to all of them aren't none (with no cards, they do).
    pub(crate) fn exiled_with_share_type(&self, source: ObjId) -> bool {
        let mut shared: Option<crate::card::TypeSet> = None;
        for id in self.exiled_with(source) {
            let t = self.base_characteristics(&self.objects[id]).types;
            shared = Some(shared.map_or(t, |s| {
                crate::card::TypeSet::of(s.iter().filter(|x| t.contains(*x)))
            }));
        }
        shared.is_none_or(|s| !s.is_empty())
    }

    /// The keywords of the cards `source` exiled, as printed (CR 607.2a;
    /// Urborg Scavengers: "as long as a card exiled with it has flying").
    pub(crate) fn exiled_with_keywords(&self, source: ObjId) -> crate::card::KeywordSet {
        self.exiled_with(source)
            .fold(crate::card::KeywordSet::default(), |k, id| {
                k.union(self.base_characteristics(&self.objects[id]).keywords)
            })
    }

    pub(crate) fn types_exiled_with(&self, source: ObjId) -> u32 {
        let mut types = crate::card::TypeSet::default();
        for id in self.exiled_with(source) {
            // CR 406.3a: a card exiled face down has no card types.
            types = types.union(self.base_characteristics(&self.objects[id]).types);
        }
        types.len()
    }

    /// Cards `you` own in exile, and with `graveyard` in their graveyard
    /// too, all or matching `f` ("cards you own in exile and in your
    /// graveyard"). A token is not a card (CR 111.8).
    pub(crate) fn owned_in_exile(
        &self,
        you: PlayerId,
        f: Option<&crate::card::ObjFilter>,
        graveyard: bool,
        source: Option<ObjId>,
    ) -> usize {
        let ps = self.player(you);
        let yard: &[ObjId] = if graveyard { &ps.graveyard } else { &[] };
        ps.exile
            .iter()
            .chain(yard.iter())
            .filter(|id| self.objects[**id].kind != crate::state::ObjKind::Token)
            .filter(|id| {
                // "that are Oozes or are named Slime Against Humanity":
                // a name is the source's.
                f.is_none_or(|f| {
                    let o = &self.objects[**id];
                    let c = self.base_characteristics(o);
                    f.matches(**id, o.owner, &c, source, Some(you))
                })
            })
            .count()
    }

    /// The total mana value of the cards `owned_in_exile` counts ("the
    /// total mana value of cards you own in exile"): a face-down card's
    /// is 0 (CR 708.2).
    pub(crate) fn owned_in_exile_mana_value(
        &self,
        you: PlayerId,
        f: Option<&crate::card::ObjFilter>,
        graveyard: bool,
        source: Option<ObjId>,
    ) -> u32 {
        let ps = self.player(you);
        let yard: &[ObjId] = if graveyard { &ps.graveyard } else { &[] };
        ps.exile
            .iter()
            .chain(yard.iter())
            .filter(|id| self.objects[**id].kind != crate::state::ObjKind::Token)
            .map(|id| {
                let o = &self.objects[*id];
                let c = self.base_characteristics(o);
                if f.is_some_and(|f| !f.matches(*id, o.owner, &c, source, Some(you)))
                    || o.marks & crate::state::OBJ_FACE_DOWN_EXILE != 0
                {
                    0
                } else {
                    self.mana_value(o)
                }
            })
            .sum()
    }

    /// Whether a card outside the battlefield matches `f` (all do without
    /// one), judged by its card's characteristics.
    fn card_matches(&self, id: ObjId, f: Option<&crate::card::ObjFilter>, you: PlayerId) -> bool {
        f.is_none_or(|f| {
            let o = &self.objects[id];
            let c = self.base_characteristics(o);
            f.matches(id, o.owner, &c, None, Some(you))
        })
    }

    /// `CountExpr::ExiledStat` and `CountExpr::ExiledColors` for the
    /// cards exiled with `source` (CR 607.2a, 702.167c): their printed
    /// values, a face-down card having none (CR 406.3); 0 for any other
    /// count.
    pub(crate) fn exiled_with_count(&self, source: ObjId, count: &crate::card::CountExpr) -> u32 {
        use crate::card::{CountExpr, Stat};
        let mut sum: i64 = 0;
        let mut colors = crate::mana::ColorSet::default();
        for id in self.exiled_with(source) {
            let o = &self.objects[id];
            if o.exiled_face_down() {
                continue;
            }
            let c = self.base_characteristics(o);
            match count {
                CountExpr::ExiledStat(Stat::Power) => sum += i64::from(c.power()),
                CountExpr::ExiledStat(Stat::Toughness) => sum += i64::from(c.toughness()),
                CountExpr::ExiledStat(Stat::ManaValue) => {
                    sum += i64::from(self.mana_value(o));
                }
                _ => {
                    for col in c.colors.iter() {
                        colors = colors.with(col);
                    }
                }
            }
        }
        if matches!(count, CountExpr::ExiledColors) {
            return u32::try_from(colors.iter().count()).unwrap_or(0);
        }
        u32::try_from(sum.max(0)).unwrap_or(u32::MAX)
    }

    /// The cards `source` exiled that are still in exile (CR 607.2a).
    pub(crate) fn exiled_with(&self, source: ObjId) -> impl Iterator<Item = ObjId> + '_ {
        self.linked_exiles
            .iter()
            .filter(move |l| {
                l.source == source
                    && self
                        .objects
                        .get(l.card)
                        .is_some_and(|o| o.zone == Zone::Exile)
            })
            .map(|l| l.card)
    }

    /// CR 610.3: the cards `left` exiled "until this leaves the
    /// battlefield" return to the battlefield under their owners' control
    /// (610.3c) right after it leaves, without using the stack.
    #[cold]
    #[inline(never)]
    fn return_exiled_until(&mut self, left: ObjId) {
        let mut back: SmallVec<[(ObjId, bool); 2]> = SmallVec::new();
        self.linked_exiles.retain(|l| {
            let mine = l.until && l.source == left;
            if mine {
                back.push((l.card, l.to_hand));
            }
            !mine
        });
        for (card, to_hand) in back {
            if let Some(o) = self.objects.get(card)
                && o.zone == Zone::Exile
            {
                let owner = o.owner;
                if to_hand {
                    // CR 610.3: to its owner's hand, where it was.
                    self.move_object(card, Zone::Hand, false);
                } else {
                    self.put_onto_battlefield_with(card, owner, Enter::default());
                }
            }
        }
    }

    /// Maintain the per-board counts that gate the engine's slow paths as
    /// a permanent with these flags arrives on (`add`) or leaves the
    /// battlefield.
    pub(super) fn count_sources(&mut self, flags: DefFlags, legendary: bool, add: bool) {
        let d = |on: bool| u32::from(on);
        if add {
            // Sticky (`GameState::renamed`).
            self.renamed |= flags.has_renames();
            self.token_copy_sources += d(flags.has_token_copies());
            self.cant_sac_sources += d(flags.has_cant_sac());
            self.trigger_sources += d(flags.has_triggers());
            self.replacement_sources += d(flags.has_replacements());
            self.control_sources += d(flags.has_control_static());
            self.legendary_count += d(legendary);
            self.activated_sources += d(flags.has_activated());
            self.life_cda_sources += d(flags.has_life_cda());
            self.tap_static_sources += d(flags.has_tap_static());
            self.cost_change_sources += d(flags.has_cost_change());
            self.restricted_mana_sources += d(flags.has_restricted_mana());
            self.mana_trigger_sources += d(flags.has_mana_trigger());
            self.turn_static_sources += d(flags.has_turn_static());
            self.attack_rule_sources += d(flags.has_attack_rule());
            self.grant_sources += d(flags.grants_abilities());
            self.trigger_grant_sources += d(flags.grants_triggers());
            self.spent_watchers += d(flags.watches_spent());
            self.valiant_watchers += d(flags.has_valiant());
            self.object_first_watchers += d(flags.has_object_firsts());
            self.player_target_watchers += d(flags.watches_player_targets());
            self.counter_deniers += d(flags.denies_counters());
            self.state_trigger_sources += d(flags.has_state_trigger());
            self.mark_sources += d(flags.has_marks());
            self.banding_sources += d(flags.has_banding());
            self.room_count += d(flags.has_room());
            self.saga_count += d(flags.has_saga());
            self.player_static_sources += d(flags.has_player_static());
            self.top_play_sources += d(flags.has_top_play());
            self.top_static_sources += d(flags.has_top_static());
            self.zone_type_sources += d(flags.has_zone_types());
            self.type_static_sources += d(flags.has_type_statics());
            self.exile_static_sources += d(flags.has_exile_static());
            self.library_static_sources += d(flags.has_library_static());
            self.counter_play_sources += d(flags.has_counter_play());
            // "... and mana of any type can be spent to cast those
            // spells": offers and payment look for permission riders.
            if flags.has_counter_play() {
                self.exile_casts.get_or_insert_with(Box::default).riders = true;
            }
            self.foreign_activated_sources += d(flags.has_foreign_activated());
            self.mana_from_watchers += d(flags.watches_mana_from());
            self.granted_once_sources += d(flags.has_granted_once());
        } else {
            self.token_copy_sources -= d(flags.has_token_copies());
            self.cant_sac_sources -= d(flags.has_cant_sac());
            self.trigger_sources -= d(flags.has_triggers());
            self.replacement_sources -= d(flags.has_replacements());
            self.control_sources -= d(flags.has_control_static());
            self.legendary_count -= d(legendary);
            self.activated_sources -= d(flags.has_activated());
            self.life_cda_sources -= d(flags.has_life_cda());
            self.tap_static_sources -= d(flags.has_tap_static());
            self.cost_change_sources -= d(flags.has_cost_change());
            self.restricted_mana_sources -= d(flags.has_restricted_mana());
            self.mana_trigger_sources -= d(flags.has_mana_trigger());
            self.turn_static_sources -= d(flags.has_turn_static());
            self.attack_rule_sources -= d(flags.has_attack_rule());
            self.grant_sources -= d(flags.grants_abilities());
            self.trigger_grant_sources -= d(flags.grants_triggers());
            self.spent_watchers -= d(flags.watches_spent());
            self.valiant_watchers -= d(flags.has_valiant());
            self.object_first_watchers -= d(flags.has_object_firsts());
            self.player_target_watchers -= d(flags.watches_player_targets());
            self.counter_deniers -= d(flags.denies_counters());
            self.state_trigger_sources -= d(flags.has_state_trigger());
            self.mark_sources -= d(flags.has_marks());
            self.banding_sources -= d(flags.has_banding());
            self.room_count -= d(flags.has_room());
            self.saga_count -= d(flags.has_saga());
            self.player_static_sources -= d(flags.has_player_static());
            self.top_play_sources -= d(flags.has_top_play());
            self.top_static_sources -= d(flags.has_top_static());
            self.zone_type_sources -= d(flags.has_zone_types());
            self.type_static_sources -= d(flags.has_type_statics());
            self.exile_static_sources -= d(flags.has_exile_static());
            self.library_static_sources -= d(flags.has_library_static());
            self.counter_play_sources -= d(flags.has_counter_play());
            self.foreign_activated_sources -= d(flags.has_foreign_activated());
            self.mana_from_watchers -= d(flags.watches_mana_from());
            self.granted_once_sources -= d(flags.has_granted_once());
            // Whatever it controlled goes back (CR 611.2c does not apply to
            // static abilities).
            self.control_dirty |= flags.has_control_static();
        }
    }

    /// CR 111.2: create a token under `controller`'s control. The token is
    /// made in the command zone and put onto the battlefield through the
    /// pipeline, so "enters" effects and triggers see it.
    pub(super) fn create_token(&mut self, def: CardRef, controller: PlayerId) -> ObjId {
        self.create_token_with(def, controller, false)
    }

    /// `create_token`, the token entering tapped if `tapped` ("create a
    /// tapped Powerstone token").
    pub(super) fn create_token_with(
        &mut self,
        def: CardRef,
        controller: PlayerId,
        tapped: bool,
    ) -> ObjId {
        self.create_token_entering(
            def,
            controller,
            Enter {
                tapped,
                ..Enter::default()
            },
        )
    }

    /// `create_token`, the token entering as `enter` says ("an Incubator
    /// token with two +1/+1 counters on it", CR 122.6).
    pub(super) fn create_token_entering(
        &mut self,
        def: CardRef,
        controller: PlayerId,
        enter: Enter,
    ) -> ObjId {
        let id = self.new_object(def, controller, Zone::Command);
        self.objects[id].kind = ObjKind::Token;
        let new = self.put_onto_battlefield_with(id, controller, enter);
        self.emit(Event::TokenCreated {
            obj: new,
            def,
            controller,
        });
        new
    }

    /// CR 707.2, 111.4: create a token that is a copy of `of` (its copiable
    /// values, exceptions included), with `except`'s own exceptions if
    /// given.
    pub(super) fn create_token_copy(
        &mut self,
        of: ObjId,
        controller: PlayerId,
        except: Option<CardRef>,
        tapped: bool,
    ) -> ObjId {
        let (def, x, sized) = {
            let o = &self.objects[of];
            (o.def, except.or(o.except), o.sized)
        };
        let new = self.create_token_copy_of(def, x, sized, controller, tapped);
        // CR 730.2a: a merged permanent's abilities from under its top
        // card are copiable values.
        if !self.merged.is_empty() {
            self.inherit_merged(of, new);
        }
        new
    }

    /// A token copy of the definition `def` with the copy exceptions of
    /// `x` (CR 707.2, 707.9b): what `create_token_copy` makes, also from
    /// an object's last known information.
    pub(super) fn create_token_copy_of(
        &mut self,
        def: CardRef,
        x: Option<CardRef>,
        sized: u8,
        controller: PlayerId,
        tapped: bool,
    ) -> ObjId {
        // CR 303.4f: a token copy of an Aura enters attached to an object
        // its controller chooses that it could enchant (Yenna, Redtooth
        // Regent's ruling); with none, it is still created and then put
        // into the graveyard as a state-based action (CR 704.5m).
        let host = self.pool.get(def).enchant().and_then(|spec| {
            let options: Vec<crate::decision::Choice> = self
                .battlefield
                .iter()
                .copied()
                .filter(|h| self.is_legal_attachment(spec, *h))
                .map(|h| crate::decision::Choice::Target(crate::state::Target::Object(h)))
                .collect();
            if options.is_empty() {
                return None;
            }
            let k = self.choose_mid(
                controller,
                crate::decision::DecisionKind::ChooseCard,
                options.clone(),
            );
            match options[k] {
                crate::decision::Choice::Target(crate::state::Target::Object(h)) => Some(h),
                _ => None,
            }
        });
        let id = self.new_object(def, controller, Zone::Command);
        let t = &mut self.objects[id];
        t.kind = ObjKind::Token;
        t.except = x;
        t.sized = sized;
        // "create a tapped token that's a copy of ..." (CR 614.1c).
        let new = self.put_onto_battlefield_with(
            id,
            controller,
            Enter {
                tapped,
                ..Enter::default()
            },
        );
        if let Some(h) = host
            && self
                .objects
                .get(new)
                .is_some_and(|o| o.zone == Zone::Battlefield)
            && self.objects.contains_key(h)
        {
            self.objects[new].attached_to = Some(h);
            self.cbump();
        }
        self.emit(Event::TokenCreated {
            obj: new,
            def,
            controller,
        });
        new
    }

    /// CR 708.8: a face-down permanent turns face up as the card it is;
    /// megamorph adds a +1/+1 counter if its cost was `paid` (CR
    /// 702.37b).
    pub(super) fn turn_face_up(&mut self, id: ObjId, paid: bool) {
        let o = &self.objects[id];
        let (old_flags, card) = (self.flags_of(o), o.card);
        self.count_sources(old_flags, false, false);
        self.face_down_count = self.face_down_count.saturating_sub(1);
        self.objects[id].def = card;
        let def = self.pool.get(card);
        let (flags, legend, mega) = (
            self.flags_of(&self.objects[id]),
            def.is_legendary(),
            matches!(
                def.morph.as_deref(),
                Some((_, crate::card::MorphKind::Megamorph))
            ),
        );
        self.count_sources(flags, legend, true);
        self.cbump();
        // CR 708.11: "As this creature is turned face up, put ... counters
        // on it", applied while it turns face up.
        let pool = std::sync::Arc::clone(&self.pool);
        for a in &pool.get(card).abilities {
            if let crate::card::AbilityDef::AsTurnedFaceUp { kind, n } = a {
                let n = self.eval_num_of(*n, id, self.objects[id].controller);
                self.add_counters(id, *kind, n);
            }
        }
        if mega && paid {
            self.add_counters(id, CounterKind::PlusOnePlusOne, 1);
        }
        self.emit(Event::TurnedFaceUp { obj: id });
    }

    /// A card just exiled "face down" (CR 406.3): hidden from every player
    /// but `looker` with `ExileFace::Look` (the effect lets them look at
    /// it), until it leaves exile (a new object, face up, CR 400.7).
    pub(super) fn turn_face_down_in_exile(
        &mut self,
        id: ObjId,
        face: crate::card::ExileFace,
        looker: PlayerId,
    ) {
        if face == crate::card::ExileFace::Up {
            return;
        }
        let Some(o) = self.objects.get_mut(id) else {
            return;
        };
        if o.zone != Zone::Exile {
            return;
        }
        o.marks |= crate::state::OBJ_FACE_DOWN_EXILE;
        o.revealed = if face == crate::card::ExileFace::Look {
            1 << looker.index().min(7)
        } else {
            0
        };
        // "You may look at cards exiled with this creature.", hideaway
        // (CR 702.75a): the controller of the permanent it is linked to.
        let sources: SmallVec<[ObjId; 2]> = self
            .linked_exiles
            .iter()
            .filter(|l| l.card == id)
            .map(|l| l.source)
            .collect();
        for s in sources {
            if let Some(so) = self.objects.get(s)
                && so.zone == Zone::Battlefield
                && self.lets_look_exiled(so.def)
            {
                let bit = 1 << so.controller.index().min(7);
                self.objects[id].revealed |= bit;
            }
        }
        self.bump();
    }

    /// Whether a permanent with this definition lets its controller look
    /// at the face-down cards exiled with it: "You may look at cards
    /// exiled with this creature." (`AbilityDef::PlayExiled::look`), or
    /// hideaway's "The player who controls the permanent that exiled this
    /// card may look at this card in the exile zone." (CR 702.75a).
    fn lets_look_exiled(&self, def: CardRef) -> bool {
        self.pool.get(def).abilities.iter().any(|a| match a {
            crate::card::AbilityDef::PlayExiled { look, .. } => *look,
            crate::card::AbilityDef::Triggered(t) => {
                matches!(t.effects.as_slice(), [crate::card::Effect::Hideaway { .. }])
            }
            _ => false,
        })
    }

    /// CR 406.3, 702.75a: a permanent that lets its controller look at
    /// the face-down cards exiled with it has a new controller, who may
    /// look at them from now on (and, having looked, keeps knowing them
    /// while they stay exiled, whoever controls it later).
    pub(super) fn grant_exile_looks(&mut self, source: ObjId, to: PlayerId) {
        let Some(def) = self.objects.get(source).map(|o| o.def) else {
            return;
        };
        if !self.lets_look_exiled(def) {
            return;
        }
        let cards: SmallVec<[ObjId; 4]> = self
            .linked_exiles
            .iter()
            .filter(|l| l.source == source)
            .map(|l| l.card)
            .collect();
        let bit = 1 << to.index().min(7);
        for c in cards {
            if let Some(o) = self.objects.get_mut(c)
                && o.exiled_face_down()
            {
                o.revealed |= bit;
            }
        }
        self.bump();
    }

    /// CR 708.2a: a face-up permanent turned face down by an effect that
    /// lists no characteristics is a 2/2 face-down creature with no text
    /// (no ward, even if its card has disguise). It stays the same object;
    /// what anyone has looked at is forgotten.
    pub(super) fn turn_face_down(&mut self, id: ObjId) {
        let o = &self.objects[id];
        let (old_flags, legend) = (self.flags_of(o), self.legend_of(o));
        self.count_sources(old_flags, legend, false);
        let face_down = self.pool.face_down(false);
        let o = &mut self.objects[id];
        o.def = face_down;
        o.except = None;
        o.revealed = 0;
        self.face_down_count += 1;
        self.turned_face_down.push(id);
        let flags = self.flags_of(&self.objects[id]);
        self.count_sources(flags, false, true);
        self.cbump();
    }

    /// CR 707: `id` becomes a copy of `of`, keeping `except`'s exceptions
    /// (CR 707.9b). Counters, damage, and attachments stay; the board
    /// counts follow the new definition.
    pub(super) fn become_copy(&mut self, id: ObjId, of: ObjId, except: Option<CardRef>) {
        let (def, x, sized) = {
            let o = &self.objects[of];
            (o.def, except.or(o.except), o.sized)
        };
        self.set_copy_def(id, def, x, sized);
        if !self.merged.is_empty() {
            self.inherit_merged(of, id);
        }
        self.emit(Event::BecameCopy { obj: id, of: def });
    }

    /// CR 611.2b: the copy effects whose duration ends now (`None`: "until
    /// end of turn", at cleanup; `Some(p)`: "until your next turn", as
    /// `p`'s turn begins): each permanent still the same object, and
    /// still that copy, gets back the values it had.
    #[cold]
    #[inline(never)]
    pub(super) fn end_temp_copies(&mut self, next_turn_of: Option<PlayerId>) {
        self.end_temp_copies_where(|_, t| {
            t.next_turn_of == next_turn_of && t.linked.is_none() && !t.end_step
        });
    }

    /// "until the next end step": the copy effects ending as an end step
    /// begins.
    #[cold]
    #[inline(never)]
    pub(super) fn end_step_copies(&mut self) -> bool {
        self.end_temp_copies_where(|_, t| t.end_step)
    }

    /// CR 611.2b: the copy effects lasting while their source is on the
    /// battlefield ("until this Aura leaves the battlefield") or attached
    /// to the copy ("for as long as this Equipment remains attached to
    /// it") whose source no longer is; checked with the state-based
    /// actions. Whether any ended.
    #[cold]
    #[inline(never)]
    pub(super) fn expire_linked_copies(&mut self) -> bool {
        self.end_temp_copies_where(|st, t| {
            let Some((src, attached)) = t.linked else {
                return false;
            };
            !st.objects.get(src).is_some_and(|o| {
                o.zone == Zone::Battlefield && (!attached || o.attached_to == Some(t.obj))
            })
        })
    }

    /// End the copy effects `ends` picks; whether any did.
    fn end_temp_copies_where(
        &mut self,
        ends: impl Fn(&GameState, &crate::state::TempCopy) -> bool,
    ) -> bool {
        let mut ending: SmallVec<[crate::state::TempCopy; 2]> = SmallVec::new();
        let all = std::mem::take(&mut self.temp_copies);
        for t in all {
            if ends(self, &t) {
                ending.push(t);
            } else {
                self.temp_copies.push(t);
            }
        }
        let any = !ending.is_empty();
        // The latest first, so an earlier copy's values come back last.
        for t in ending.into_iter().rev() {
            if self
                .objects
                .get(t.obj)
                .is_some_and(|o| o.zone == Zone::Battlefield && o.def == t.copied)
            {
                self.set_copy_def(t.obj, t.def, t.except, t.sized);
            }
        }
        any
    }

    /// Give `id` the copiable values of `def` with `x`'s exceptions (and
    /// an X/X token's X, `sized`).
    fn set_copy_def(&mut self, id: ObjId, def: CardRef, x: Option<CardRef>, sized: u8) {
        let (old_flags, old_legend) = {
            let o = &self.objects[id];
            (self.flags_of(o), self.legend_of(o))
        };
        self.count_sources(old_flags, old_legend, false);
        let o = &mut self.objects[id];
        o.def = def;
        o.except = x;
        o.sized = sized;
        let (flags, legend) = {
            let o = &self.objects[id];
            (self.flags_of(o), self.legend_of(o))
        };
        self.count_sources(flags, legend, true);
        self.cbump();
    }

    /// CR 701.21: sacrifice a permanent. Indestructible does not matter.
    pub(super) fn sacrifice(&mut self, id: ObjId) {
        let Some(o) = self.objects.get(id) else {
            return;
        };
        if o.zone != Zone::Battlefield || !self.can_be_sacrificed(id) {
            return;
        }
        let (def, who) = (o.def, o.controller);
        // "Spells and abilities your opponents control can't cause you to
        // sacrifice permanents." (Sigarda, Host of Herons; CR 701.21).
        if self.player_static_sources > 0
            && self
                .this_way
                .as_ref()
                .and_then(|l| l.controller)
                .is_some_and(|c| c != who)
            && self.has_player_static(who, crate::card::PlayerStaticKind::NoOpponentSacrifice)
        {
            return;
        }
        // "If you've sacrificed an artifact this turn".
        // "the number of permanents you've sacrificed this turn".
        let ch = self.characteristics(id);
        let types = ch.as_ref().map_or(crate::card::TypeSet::EMPTY, |c| c.types);
        // "If you've sacrificed a Food this turn": as it last existed.
        if let Some(ch) = ch {
            self.sacrificed_this_turn.push((id, who, ch));
        }
        self.log_typed(TurnEvent::Sacrificed, who, types);
        self.emit(Event::Sacrificed { obj: id, def });
        // "If the modified creature was sacrificed": judged now, while its
        // Equipment and Auras are still attached (CR 700.9).
        let modified = self.this_way.is_some()
            && self.modified(
                id,
                |a| {
                    self.characteristics(a)
                        .is_some_and(|c| c.has_subtype(crate::card::Subtype::EQUIPMENT))
                },
                |a| {
                    self.characteristics(a)
                        .is_some_and(|c| c.has_subtype(crate::card::Subtype::AURA))
                },
            );
        self.move_object(id, Zone::Graveyard, true);
        self.note_moved_how(id, true);
        if modified
            && let Some(m) = self
                .this_way
                .as_mut()
                .and_then(|l| l.moved.iter_mut().rev().find(|m| m.old == id))
        {
            m.modified = true;
        }
    }

    /// Mark the zone change of `id` just logged "this way" as a sacrifice
    /// or a destruction (`Moved::sacrificed`).
    fn note_moved_how(&mut self, id: ObjId, sacrificed: bool) {
        if let Some(m) = self
            .this_way
            .as_mut()
            .and_then(|l| l.moved.iter_mut().rev().find(|m| m.old == id))
        {
            if sacrificed {
                m.sacrificed = true;
            } else {
                m.destroyed = true;
            }
        }
    }

    /// Put `id` into its owner's library at `place`. Where the owner has a
    /// choice ("on their choice of the top or bottom", "second from the
    /// top or on the bottom"), they make it as the object moves.
    pub(super) fn put_in_library(&mut self, id: ObjId, place: crate::card::LibraryPlace) {
        use crate::card::LibraryPlace;
        let Some(o) = self.objects.get(id) else {
            return;
        };
        let (owner, def) = (o.owner, o.def);
        let choose = |s: &mut Self| {
            s.choose_mid(
                owner,
                crate::decision::DecisionKind::TopOrBottom { def },
                vec![
                    crate::decision::Choice::Accept,
                    crate::decision::Choice::Decline,
                ],
            ) == 0
        };
        // `n`th from the top, or `None` for the bottom.
        let depth = match place {
            // `BeneathTop` is counted before it gets here (`apply_effect`).
            LibraryPlace::Top | LibraryPlace::Shuffle | LibraryPlace::BeneathTop(_) => Some(1),
            LibraryPlace::Bottom => None,
            LibraryPlace::FromTop(n) => Some(n),
            // Chosen by the effect's controller before this (`apply_effect`);
            // the owner if it gets here.
            LibraryPlace::TopOrBottom | LibraryPlace::ChosenTopOrBottom => {
                choose(self).then_some(1)
            }
            LibraryPlace::FromTopOrBottom(n) => choose(self).then_some(n),
        };
        let new = self.move_object(id, Zone::Library, depth.is_some());
        if !self
            .objects
            .get(new)
            .is_some_and(|o| o.zone == Zone::Library)
        {
            return;
        }
        if place == LibraryPlace::Shuffle {
            self.shuffle_library(owner);
            return;
        }
        // CR 401.7: "Nth from the top" of a library with fewer than N-1
        // other cards is the bottom.
        if let Some(n) = depth
            && n > 1
        {
            let lib = &mut self.player_mut(owner).library;
            if let Some(pos) = lib.iter().rposition(|x| *x == new) {
                let card = lib.remove(pos);
                let at = lib.len().saturating_sub(usize::from(n) - 1);
                lib.insert(at, card);
                self.bump();
            }
        }
    }

    pub(super) fn shuffle_library(&mut self, p: PlayerId) {
        let mut lib = std::mem::take(&mut self.player_mut(p).library);
        lib.shuffle(&mut self.rng);
        // Nobody knows where a card is in a shuffled library (CR 701.24).
        for id in &lib {
            self.objects[*id].revealed = 0;
        }
        self.player_mut(p).library = lib;
        self.bump();
        // "Whenever an opponent shuffles their library" (CR 701.24).
        self.emit(Event::Acted {
            player: p,
            obj: None,
            action: crate::card::KeywordAction::Shuffle,
            n: 1,
        });
    }

    /// `p` rolls a `sides`-sided die (CR 706.1a): a result from 1 to
    /// `sides`, equally likely, from the game's random number generator
    /// (as a shuffle draws on it, so a game replays from its seed and a
    /// search resamples it with the hidden cards, `GameState::determinize`).
    pub(super) fn roll_die(&mut self, p: PlayerId, sides: u8) -> u8 {
        let mut result = rand::Rng::random_range(&mut self.rng, 1..=sides.max(1));
        // "instead roll that many dice plus one and ignore the lowest
        // roll" (CR 706.6): one more die for each such ability, the
        // highest kept.
        if self.player_static_sources > 0 {
            let extra = self
                .player_statics()
                .filter(|(who, k)| *who == p && *k == crate::card::PlayerStaticKind::DiceAdvantage)
                .count();
            for _ in 0..extra {
                result = result.max(rand::Rng::random_range(&mut self.rng, 1..=sides.max(1)));
            }
        }
        self.emit(Event::RolledDie {
            player: p,
            sides,
            result,
        });
        result
    }

    /// Reveal a card in a hand (CR 701.20a): every player has seen it,
    /// and knows it until it moves (`GameObject::revealed`). Anything not
    /// in a hand is only announced.
    pub(super) fn reveal_in_hand(&mut self, id: ObjId) {
        let Some(o) = self.objects.get_mut(id) else {
            return;
        };
        if o.zone == Zone::Hand {
            o.revealed = u8::MAX;
        }
        let def = o.def;
        self.emit(Event::Revealed { obj: id, def });
    }

    /// "Target player reveals their hand" (CR 701.20a): every card in it
    /// is known to every player until it moves.
    pub(super) fn reveal_hand(&mut self, p: PlayerId) {
        for i in 0..self.player(p).hand.len() {
            let id = self.player(p).hand[i];
            self.objects[id].revealed = u8::MAX;
        }
        self.emit(Event::RevealedHand { player: p });
    }

    /// Draw a card (CR 121.1), subject to replacement effects (CR 614.11).
    pub(super) fn draw(&mut self, p: PlayerId) {
        // "Players can't draw cards." (CR 101.2): nothing to replace.
        if self.cant_draw(p) {
            return;
        }
        if self.dredge_cards > 0 && self.dredge(p) {
            return;
        }
        self.propose(Proposed::Draw { player: p });
    }

    /// Dredge (CR 702.52a): instead of drawing, `p` may mill N cards and
    /// return a card with dredge N from their graveyard to their hand, if
    /// their library has at least N cards (CR 702.52b). Asked before other
    /// replacement effects of the draw. Whether they did.
    #[cold]
    #[inline(never)]
    fn dredge(&mut self, p: PlayerId) -> bool {
        use crate::decision::{Choice, DecisionKind};
        let library = self.player(p).library.len();
        let mut options = vec![Choice::Done];
        for id in &self.player(p).graveyard {
            let o = &self.objects[*id];
            let n = self.pool.get(o.def).dredge;
            if n > 0 && usize::from(n) <= library {
                options.push(Choice::Discard {
                    card: *id,
                    def: o.def,
                });
            }
        }
        if options.len() == 1 {
            return false;
        }
        let k = self.choose_mid(p, DecisionKind::ChooseCard, options.clone());
        let Choice::Discard { card, def } = options[k] else {
            return false;
        };
        self.mill(p, u32::from(self.pool.get(def).dredge));
        if self
            .objects
            .get(card)
            .is_some_and(|o| o.zone == Zone::Graveyard)
        {
            self.move_object(card, Zone::Hand, false);
        }
        true
    }

    fn draw_now(&mut self, p: PlayerId) {
        if let Some(top) = self.player(p).library.last().copied() {
            let new = self.move_object(top, Zone::Hand, false);
            self.log_event(TurnEvent::Drew, p, 1);
            // CR 702.94a: the first card drawn this turn, with miracle, is
            // revealed (always: revealing costs nothing), and its trigger
            // lets its owner cast it for the miracle cost.
            let first = self.tallied(TurnEvent::Drew, p) == 1;
            if first
                && let Some(o) = self.objects.get(new)
                && o.zone == Zone::Hand
                && (self.pool.get(o.def).miracle.is_some()
                    // A miracle cost a permanent gives cards in hand.
                    || self.card_grants_live() && self.granted_miracle(new).is_some())
            {
                let def = o.def;
                self.objects[new].revealed = u8::MAX;
                let ability = self.pool.builtin(crate::card::Builtin::Miracle);
                self.queue_builtin(p, ability, new, def);
            }
            // The move bumped before the count changed, and what it ran
            // may have cached characteristics since ("as long as you've
            // drawn two or more cards this turn").
            if self.turn_static_sources > 0 {
                self.cbump();
            }
            self.emit(Event::Draw {
                player: p,
                card: new,
            });
        } else {
            self.player_mut(p).drew_from_empty_library = true;
            self.sba_touch();
            self.emit(Event::DrawFromEmptyLibrary { player: p });
        }
    }

    /// Count an event about `id` this turn (`GameState::object_events`).
    #[cold]
    fn note_object_event(&mut self, id: ObjId, what: crate::card::ObjEvent) {
        match self
            .object_events
            .iter_mut()
            .find(|(o, w, _)| *o == id && *w == what)
        {
            Some(e) => e.2 = e.2.saturating_add(1),
            None => self.object_events.push((id, what, 1)),
        }
    }

    pub(super) fn tap(&mut self, id: ObjId) {
        if let Some(o) = self.objects.get_mut(id)
            && !o.tapped
        {
            o.tapped = true;
            let who = o.controller.index();
            self.bump();
            if let Some(e) = self.tap_epoch.get_mut(who) {
                *e = e.wrapping_add(1);
            }
            if self.tap_static_sources > 0 {
                self.cbump();
                // An Aura that enchants only a tapped (or untapped)
                // permanent may have become illegal (CR 704.5m).
                self.sba_touch();
            }
            if self.object_first_watchers > 0 {
                self.note_object_event(id, crate::card::ObjEvent::Tapped);
            }
            self.emit(Event::Tapped { obj: id });
        }
    }

    /// Tap `id` by a spell or ability `player` controls: "Whenever you tap
    /// an untapped creature an opponent controls" sees it.
    pub(super) fn tap_by(&mut self, id: ObjId, player: PlayerId) {
        if self.objects.get(id).is_none_or(|o| o.tapped) {
            return;
        }
        self.tap(id);
        if self.objects.get(id).is_some_and(|o| o.tapped) {
            self.emit(Event::TappedBy { obj: id, player });
        }
    }

    pub(super) fn untap(&mut self, id: ObjId) {
        // "Can't become untapped": nothing happens, and a stun counter
        // stays (it is removed only as the permanent would untap). Only a
        // tapped permanent pays for the lookup.
        if self.objects.get(id).is_some_and(|o| o.tapped)
            && self
                .characteristics(id)
                .is_some_and(|c| c.has(Keyword::CantBecomeUntapped))
        {
            return;
        }
        // CR 122.1d: a stun counter is removed instead.
        if self
            .objects
            .get(id)
            .is_some_and(|o| o.tapped && o.counters(CounterKind::Stun) > 0)
        {
            self.remove_counters(id, CounterKind::Stun, 1);
            return;
        }
        if let Some(o) = self.objects.get_mut(id)
            && o.tapped
        {
            o.tapped = false;
            // "For as long as Lwaxana Troi remains tapped": over.
            if !self.trigger_again_links.is_empty() {
                self.trigger_again_links.retain(|l| l.0 != id);
            }
            let Some(o) = self.objects.get_mut(id) else {
                return;
            };
            let who = o.controller.index();
            self.bump();
            if let Some(e) = self.tap_epoch.get_mut(who) {
                *e = e.wrapping_add(1);
            }
            if self.tap_static_sources > 0 {
                self.cbump();
                // An Aura that enchants only a tapped (or untapped)
                // permanent may have become illegal (CR 704.5m).
                self.sba_touch();
            }
            // CR 611.2b: "for as long as it remains tapped" may end.
            if self.linked_durations > 0 {
                self.sba_touch();
            }
            self.emit(Event::Untapped { obj: id });
        }
    }

    /// CR 119.3: a player gains life, subject to replacement effects and to
    /// "can't gain life" (CR 614.17c: such an event is not replaced).
    pub(super) fn gain_life(&mut self, p: PlayerId, amount: u32) {
        if amount == 0 || self.cant_gain_life(p) || self.life_cant_change(p) {
            return;
        }
        self.propose(Proposed::GainLife { player: p, amount });
    }

    /// CR 119.3: a player loses life (damage included), subject to
    /// replacement effects. Life paid as a cost goes to `change_life`
    /// directly.
    pub(super) fn lose_life(&mut self, p: PlayerId, amount: u32) {
        // "Your life total can't change." (CR 119.8).
        if amount == 0 || self.life_cant_change(p) {
            return;
        }
        self.propose(Proposed::LoseLife { player: p, amount });
    }

    /// Give a player poison counters (CR 122.1f). Characteristics may
    /// read them ("as long as an opponent has three or more poison
    /// counters"), and poison changes are rare, so every cached
    /// characteristic is invalidated.
    /// `by` is the player putting them (doubled by their "If you would put
    /// one or more counters on a permanent or player", Innkeeper's Talent).
    pub(super) fn add_poison_by(&mut self, p: PlayerId, n: u32, by: Option<PlayerId>) {
        if n == 0 {
            return;
        }
        // "You can't get poison counters." (Melira, Sylvok Outcast).
        if self.player_static_sources > 0
            && self.player_statics().any(|(who, kind)| {
                (who == p && kind == crate::card::PlayerStaticKind::CantGetPoison)
                    || kind == crate::card::PlayerStaticKind::PlayersCantGetCounters
            })
        {
            return;
        }
        let n = by.map_or(n, |b| self.player_counters(b, n));
        if n == 0 {
            return;
        }
        self.player_mut(p).poison += n;
        self.cbump();
        self.sba_touch();
    }

    /// "Players can't get counters." (Solemnity, CR 122.1).
    pub(super) fn players_cant_get_counters(&self) -> bool {
        self.player_static_sources > 0
            && self
                .player_statics()
                .any(|(_, kind)| kind == crate::card::PlayerStaticKind::PlayersCantGetCounters)
    }

    /// A record of the turn that static conditions read without a zone
    /// change ("as long as you gained life this turn") got its first entry
    /// for some player: refresh characteristics if such a static is on the
    /// battlefield. At most a few times a turn.
    pub(super) fn history_bump(&mut self) {
        if self.turn_static_sources > 0
            && self
                .battlefield
                .iter()
                .any(|b| self.pool.get(self.objects[*b].def).history_static)
        {
            self.cbump();
        }
    }

    /// A land was played (CR 305.1): counted against the player's land
    /// plays, and in the turn log if not from their hand.
    pub(super) fn land_played(&mut self, player: PlayerId, land: ObjId, from: Zone) {
        self.player_mut(player).lands_played_this_turn += 1;
        if from != Zone::Hand {
            self.log_event(TurnEvent::PlayedNotFromHand, player, 1);
        }
        if from == Zone::Exile {
            self.log_event(TurnEvent::PlayedFromExile, player, 1);
        }
        self.emit(Event::LandPlayed { player, land, from });
    }

    /// Count `n` events of a kind for `p` in the turn log (`TurnLog::tally`;
    /// life for the life kinds), the one place each kind is counted, and
    /// refresh the statics that read it (`history_bump`).
    /// `p` performs a bending action (CR 701.65-701.67, 702.189b): counted
    /// for "if you've done all four this turn", and triggering "Whenever you
    /// waterbend, earthbend, firebend, or airbend".
    /// `id` was exerted (CR 701.43a): "Whenever you exert a creature".
    pub(super) fn note_exert(&mut self, id: ObjId) {
        let Some(player) = self.objects.get(id).map(|o| o.controller) else {
            return;
        };
        self.emit(Event::Acted {
            player,
            obj: Some(id),
            action: crate::card::KeywordAction::Exert,
            n: 1,
        });
    }

    pub(super) fn note_bend(&mut self, p: PlayerId, action: crate::card::KeywordAction) {
        use crate::card::{KeywordAction as A, TurnEvent as T};
        let kind = match action {
            A::Waterbend => T::Waterbent,
            A::Earthbend => T::Earthbent,
            A::Firebend => T::Firebent,
            _ => T::Airbent,
        };
        self.log_event(kind, p, 1);
        self.emit(Event::Acted {
            player: p,
            obj: None,
            action,
            n: 1,
        });
    }

    pub(super) fn log_event(&mut self, kind: crate::card::TurnEvent, p: PlayerId, n: u32) {
        let t = &mut self.turn_log.tally[kind as usize][p.index().min(3)];
        *t = t.saturating_add(n);
        self.history_bump();
    }

    /// Count an event of a kind for `p` whose objects had these card types
    /// (`TurnLog::types`; `TurnCount::types`).
    pub(super) fn log_typed(
        &mut self,
        kind: crate::card::TurnEvent,
        p: PlayerId,
        types: crate::card::TypeSet,
    ) {
        let t = &mut self.turn_log.types[kind as usize][p.index().min(3)];
        *t = t.union(types);
        self.log_event(kind, p, 1);
    }

    /// `p` pays `life` life (CR 119.4; a cost, Phyrexian mana, or an
    /// effect's "pay N life"), whoever checked they could. "If you would
    /// pay life while your library has at least that many cards in it,
    /// exile that many cards from the top of your library instead."
    /// (Ashiok, Wicked Manipulator): not optional, never split (its
    /// rulings).
    pub(super) fn pay_life(&mut self, p: PlayerId, life: i32) {
        if life <= 0 || self.life_cant_change(p) {
            return;
        }
        if self.player_static_sources > 0
            && self.has_player_static(p, crate::card::PlayerStaticKind::PayLifeExiles)
            && self.player(p).library.len() >= usize::try_from(life).unwrap_or(usize::MAX)
        {
            for _ in 0..life {
                let Some(top) = self.player(p).library.last().copied() else {
                    break;
                };
                self.move_object(top, Zone::Exile, true);
            }
            return;
        }
        self.change_life(p, -life);
        // "Whenever you pay life" (Font of Agonies).
        self.emit(Event::Acted {
            player: p,
            obj: None,
            action: crate::card::KeywordAction::PayLife,
            n: u32::try_from(life).unwrap_or(0),
        });
    }

    /// Change a life total directly (life loss, or a gain that has passed
    /// through the pipeline).
    pub(super) fn change_life(&mut self, p: PlayerId, delta: i32) {
        if delta == 0 {
            return;
        }
        if delta < 0 {
            self.log_event(TurnEvent::LifeLost, p, delta.unsigned_abs());
            if let Some(log) = &mut self.this_way {
                log.life_lost = log.life_lost.saturating_add(delta.unsigned_abs());
            }
        } else {
            // "If you've gained 3 or more life this turn" may now hold.
            self.log_event(TurnEvent::LifeGained, p, delta.unsigned_abs());
        }
        let ps = self.player_mut(p);
        ps.life += delta;
        let life = ps.life;
        // A life total is a characteristic only through a CDA that reads it.
        if self.life_cda_sources > 0 {
            self.cbump();
        } else {
            self.bump();
        }
        self.sba_touch();
        self.emit(Event::LifeChange {
            player: p,
            delta,
            life,
        });
    }

    /// Deal damage from `source` to `target` (CR 120.3), subject to
    /// prevention and replacement effects (CR 614.2, 615).
    pub(super) fn deal_damage(&mut self, source: ObjId, target: Target, amount: u32, combat: bool) {
        if amount == 0 {
            return;
        }
        self.propose(Proposed::Damage {
            source,
            target,
            amount,
            combat,
        });
    }

    /// The total toxic N among a source's abilities (CR 702.164c).
    fn toxic_total(&self, c: &crate::state::Characteristics) -> u32 {
        c.abilities
            .iter()
            .map(|a| match self.pool.ability(*a) {
                crate::card::AbilityDef::Toxic(n) => *n,
                _ => 0,
            })
            .sum()
    }

    /// The damage itself (CR 120.3). Lifelink applies to the damage dealt
    /// (CR 702.15); deathtouch is remembered for the next SBA check.
    #[allow(clippy::too_many_lines)] // one branch per kind of recipient
    fn deal_damage_now(&mut self, source: ObjId, target: Target, amount: u32, combat: bool) {
        if amount == 0 {
            return;
        }
        let mut src = self.characteristics_or_lki(source);
        // A resolving spell's keywords from a static ability ("Instant and
        // sorcery spells you control have lifelink") or an effect ("That
        // spell gains deathtouch and lifelink").
        if ((self.pool.stack_grants && self.cost_change_sources > 0)
            || !self.spell_gains.is_empty())
            && let Some(c) = src.as_mut()
        {
            c.keywords = c.keywords.union(self.stack_spell_keywords(source));
        }
        let lifelink = src.as_ref().is_some_and(|c| c.has(Keyword::Lifelink));
        let deathtouch = src.as_ref().is_some_and(|c| c.has(Keyword::Deathtouch));
        let mut infect = src.as_ref().is_some_and(|c| c.has(Keyword::Infect));
        let wither = infect || src.as_ref().is_some_and(|c| c.has(Keyword::Wither));
        let controller = self
            .objects
            .get(source)
            .map(|o| o.controller)
            .or_else(|| self.lki.get(&source).map(|l| l.object.controller));
        if let Some(log) = &mut self.this_way {
            log.damage = log.damage.saturating_add(amount);
        }
        // "red sources you controlled dealt 4 or more noncombat damage this
        // turn" (Temple of Power), its controller's as it was dealt.
        let red_noncombat = (!combat
            && src
                .as_ref()
                .is_some_and(|c| c.colors.contains(crate::mana::Color::Red)))
        .then_some(controller)
        .flatten();
        match target {
            Target::Player(p) => {
                // CR 702.16d: protection from a color (a player's, "you
                // gain protection from the color of your choice")
                // prevents damage from sources of that color.
                if (!self.player_grants.is_empty() && self.player_protected_from(p, source)
                    // "You have protection from each of your opponents."
                    // (CR 702.16j).
                    || self.player_static_sources > 0
                        && controller.is_some_and(|q| self.protected_from_player(p, q)))
                    && !self.damage_unpreventable(combat, source)
                {
                    return;
                }
                if let Some(log) = &mut self.this_way
                    && !log.damaged_players.contains(&p)
                {
                    log.damaged_players.push(p);
                }
                self.log_event(TurnEvent::Damaged, p, 1);
                self.log_event(TurnEvent::DamageTaken, p, amount);
                // "that dealt damage to you this turn".
                if !self.damaged_players_this_turn.contains(&(source, p)) {
                    self.damaged_players_this_turn.push((source, p));
                    // "if you've been dealt damage by two or more
                    // creatures this turn" (Inferno Trap).
                    if src
                        .as_ref()
                        .is_some_and(crate::state::Characteristics::is_creature)
                    {
                        self.log_event(TurnEvent::DamagedByCreature, p, 1);
                    }
                }
                match self
                    .damage_to_players_this_turn
                    .iter_mut()
                    .find(|(s, q, _)| *s == source && *q == p)
                {
                    Some(e) => e.2 = e.2.saturating_add(amount),
                    None => self.damage_to_players_this_turn.push((source, p, amount)),
                }
                if combat && !self.combat_damaged_players_this_turn.contains(&(source, p)) {
                    self.combat_damaged_players_this_turn.push((source, p));
                }
                if combat {
                    self.log_event(TurnEvent::CombatDamageTaken, p, amount);
                }
                if !combat {
                    self.log_event(TurnEvent::NoncombatDamaged, p, 1);
                } else if src.as_ref().is_some_and(|c| {
                    c.is_creature() && c.supertypes.contains(crate::card::Supertype::Legendary)
                }) {
                    self.log_event(TurnEvent::LegendaryCombatDamaged, p, 1);
                }
                self.note_damage_source(source, combat);
                if let Some(ctl) = red_noncombat {
                    self.log_event(TurnEvent::RedNoncombatDamage, ctl, amount);
                }
                // CR 702.173a: an Assassin's combat damage enables
                // freerunning for its controller this turn.
                if combat
                    && let Some(a) = self.pool.assassin()
                    && let (Some(c), Some(ctl)) = (src.as_ref(), controller)
                    && c.is_creature()
                    && c.has_subtype(a)
                {
                    self.log_event(TurnEvent::AssassinDamage, ctl, 1);
                }
                // CR 702.76a: combat damage by a creature of a prowl type.
                if combat
                    && !self.pool.prowl_types().is_empty()
                    && let (Some(c), Some(ctl)) = (src.as_ref(), controller)
                    && c.is_creature()
                {
                    for i in 0..self.pool.prowl_types().len() {
                        let t = self.pool.prowl_types()[i];
                        if c.has_subtype(t) && !self.prowl_damage.contains(&(ctl, t)) {
                            self.prowl_damage.push((ctl, t));
                        }
                    }
                }
                self.emit(Event::Damage {
                    source,
                    target,
                    amount,
                    combat,
                });
                // CR 702.99a: an encoded creature's trigger.
                if combat && !self.encoded.is_empty() {
                    self.cipher_triggers(source);
                }
                // "As long as you have 0 or less life, all damage is dealt
                // to you as though its source had infect." (Phyrexian
                // Unlife).
                if !infect
                    && self.player_static_sources > 0
                    && self.has_player_static(p, crate::card::PlayerStaticKind::DamageAsInfect)
                {
                    infect = true;
                }
                if infect {
                    // CR 702.90b: damage to a player as poison counters.
                    self.add_poison_by(p, amount, controller);
                } else {
                    // CR 120.3a: damage to a player causes that much life
                    // loss; "damage that would reduce your life total to
                    // less than 1 reduces it to 1 instead" (Worship, CR
                    // 614.1a: the damage is still dealt in full).
                    let mut loss = amount;
                    if (self.player_static_sources > 0 || !self.player_rules.is_empty())
                        && let Some(floor) = self.life_floor(p)
                    {
                        let life = self.player(p).life;
                        if life >= floor {
                            loss = loss.min((life - floor).unsigned_abs());
                        }
                    }
                    self.lose_life(p, loss);
                }
                // CR 702.164c: toxic adds poison counters with combat damage.
                if combat && let Some(c) = src.as_ref() {
                    let toxic = self.toxic_total(c);
                    if toxic > 0 {
                        self.add_poison_by(p, toxic, controller);
                    }
                }
            }
            Target::Object(id) => {
                let Some(o) = self.objects.get(id) else {
                    return;
                };
                if o.zone != Zone::Battlefield {
                    return;
                }
                let Some(c) = self.characteristics(id) else {
                    return;
                };
                // CR 702.16d: damage from a source with the quality is
                // prevented.
                if let Some(sc) = src.as_ref()
                    && c.protected_from(
                        sc,
                        self.objects
                            .get(source)
                            .is_none_or(|s| s.controller != o.controller),
                        &self.pool,
                        // Damage from a spell (CR 702.16: "from spells").
                        self.objects
                            .get(source)
                            .is_some_and(|s| s.zone == Zone::Stack && s.ability.is_none()),
                    )
                    && !self.damage_unpreventable(combat, source)
                {
                    return;
                }
                // "if a creature or planeswalker an opponent controlled was
                // dealt excess damage this turn" (Rith, Liberated
                // Primeval; CR 120.4a), its controller's, kept only with
                // such a card in the pool.
                if self.pool.history(crate::card::CardPool::HISTORY_EXCESS)
                    && (c.is_creature() || c.is_planeswalker())
                    && amount > self.lethal_left(id, &c, deathtouch)
                {
                    let ctl = o.controller;
                    self.log_event(TurnEvent::ExcessDamaged, ctl, 1);
                }
                // CR 120.4a: damage beyond lethal damage (beyond its
                // loyalty for a planeswalker) is excess, for "the excess
                // damage dealt this way".
                if let Some(lethal) = self
                    .this_way
                    .is_some()
                    .then(|| self.lethal_left(id, &c, deathtouch))
                    && let Some(log) = &mut self.this_way
                {
                    log.excess = log.excess.saturating_add(amount.saturating_sub(lethal));
                    if amount > lethal {
                        let more = amount - lethal;
                        if let Some(i) = log.excess_to.iter().position(|x| *x == id) {
                            log.excess_each[i] = log.excess_each[i].saturating_add(more);
                        } else {
                            log.excess_to.push(id);
                            log.excess_each.push(more);
                        }
                    }
                    if !log.damaged.contains(&id) {
                        log.damaged.push(id);
                    }
                }
                // CR 120.3c: damage to a planeswalker removes loyalty;
                // CR 120.3e: damage to a creature is marked on it.
                if c.is_planeswalker() {
                    self.remove_counters(id, CounterKind::Loyalty, amount);
                }
                // CR 310.6: damage to a battle removes defense counters.
                if c.is_battle() {
                    self.remove_counters(id, CounterKind::Defense, amount);
                }
                if c.is_creature() {
                    if combat && !self.combat_damaged_creature_this_turn.contains(&source) {
                        self.combat_damaged_creature_this_turn.push(source);
                    }
                    let o = &mut self.objects[id];
                    if !wither {
                        o.damage += amount;
                    }
                    if deathtouch {
                        o.deathtouch_damage = true;
                    }
                }
                // A planeswalker or battle was dealt damage too ("any
                // target that was dealt damage this turn").
                if !self.damaged_by_this_turn.contains(&(source, id)) {
                    self.damaged_by_this_turn.push((source, id));
                }
                self.bump();
                self.sba_touch();
                self.note_damage_source(source, combat);
                if let Some(ctl) = red_noncombat {
                    self.log_event(TurnEvent::RedNoncombatDamage, ctl, amount);
                }
                self.emit(Event::Damage {
                    source,
                    target,
                    amount,
                    combat,
                });
                // CR 702.80c, 702.90c: damage to a creature from a source
                // with wither or infect is -1/-1 counters.
                if wither && c.is_creature() {
                    self.add_counters(id, CounterKind::MinusOneMinusOne, amount);
                }
            }
        }
        if lifelink && let Some(c) = controller {
            self.gain_life(c, amount);
        }
    }

    /// The damage a permanent can be dealt before any more is excess (CR
    /// 120.4a): lethal damage to a creature, given the damage marked on it
    /// (1 from a source with deathtouch, CR 702.2c), its loyalty to a
    /// planeswalker; with both types the lesser, so the excess is the
    /// greatest.
    pub(super) fn lethal_left(
        &self,
        id: ObjId,
        c: &crate::state::Characteristics,
        deathtouch: bool,
    ) -> u32 {
        let o = &self.objects[id];
        let mut left = u32::MAX;
        if c.is_creature() {
            let t = u32::try_from(c.toughness().max(0)).unwrap_or(0);
            let lethal = t.saturating_sub(o.damage);
            left = left.min(if deathtouch { lethal.min(1) } else { lethal });
        }
        if c.is_planeswalker() {
            left = left.min(o.counters(CounterKind::Loyalty));
        }
        if c.is_battle() {
            left = left.min(o.counters(CounterKind::Defense));
        }
        left
    }

    /// Whether what `source` has done may show in a cached characteristic
    /// (`StaticCondition::SourceHistory` is read of the object whose
    /// ability it is): an ability of it, printed, copied, or had now, that
    /// isn't one of those judged afresh as it is used (a spell's, a
    /// triggered or activated ability, a mana ability, enchant). Most
    /// damage sources have none, and skip the bump.
    fn history_may_show(&self, source: ObjId) -> bool {
        use crate::card::AbilityDef as A;
        let fresh = |a: &crate::card::AbilityId| {
            matches!(
                self.pool.ability(*a),
                A::Spell { .. }
                    | A::Modal(_)
                    | A::TapForMana(_)
                    | A::SacForMana(_)
                    | A::Triggered(_)
                    | A::Activated(_)
                    | A::Enchant(_)
            )
        };
        let Some(o) = self.objects.get(source) else {
            return true;
        };
        o.except.is_some()
            || !self.pool.get(o.def).ability_ids.iter().all(fresh)
            || !self.pool.get(o.card).ability_ids.iter().all(fresh)
            || self
                .characteristics(source)
                .is_some_and(|c| !c.abilities.iter().all(fresh))
    }

    /// Remember that `source` dealt damage this turn ("creature that dealt
    /// damage this turn").
    fn note_damage_source(&mut self, source: ObjId, combat: bool) {
        // "as long as it hasn't dealt damage yet": refreshed as it first
        // does.
        if self.pool.history(crate::card::CardPool::HISTORY_DAMAGE)
            && !self.dealt_damage_ever.contains(&(source, combat))
        {
            self.dealt_damage_ever.push((source, combat));
            if self.history_may_show(source) {
                self.cbump();
            }
        }
        if !self.dealt_damage_this_turn.contains(&source) {
            self.dealt_damage_this_turn.push(source);
            // "three or more sources you controlled dealt damage this
            // turn": its controller as it dealt the damage.
            let controller = self
                .objects
                .get(source)
                .map(|o| o.controller)
                .or_else(|| self.lki.get(&source).map(|l| l.object.controller));
            if let Some(c) = controller {
                self.log_event(TurnEvent::DamageSource, c, 1);
            }
        }
    }

    /// CR 122.6: put counters on a permanent, subject to replacement
    /// effects.
    pub(super) fn add_counters(&mut self, id: ObjId, kind: CounterKind, n: u32) {
        let on_battlefield = self
            .objects
            .get(id)
            .is_some_and(|o| o.zone == Zone::Battlefield);
        if !on_battlefield || n == 0 {
            return;
        }
        // "Enchanted creature ... can't have counters put on it."
        // (Blossombind).
        if self.counter_deniers > 0
            && self
                .characteristics(id)
                .is_some_and(|c| c.has(Keyword::CantHaveCounters))
        {
            return;
        }
        self.propose(Proposed::AddCounters { obj: id, kind, n });
    }

    fn add_counters_now(&mut self, id: ObjId, kind: CounterKind, n: u32) {
        if self
            .objects
            .get(id)
            .is_none_or(|o| o.zone != Zone::Battlefield || n == 0)
        {
            return;
        }
        // Judged before the counters change it (the cache is refreshed
        // only after them).
        let was_creature = kind == CounterKind::PlusOnePlusOne
            && self.characteristics(id).is_some_and(|c| c.is_creature());
        let Some(o) = self.objects.get_mut(id) else {
            return;
        };
        let before = o.counters(kind);
        o.add_counters(kind, n);
        self.shield_counters |= kind == CounterKind::Shield;
        self.trigger_counters |= kind.triggers();
        let by = self.effect_controller.unwrap_or(o.controller);
        let on = o.controller;
        // "During any turn you put a lore counter on this Saga".
        if kind == CounterKind::Lore && by == on && !self.lore_put_this_turn.contains(&id) {
            self.lore_put_this_turn.push(id);
        }
        if kind == CounterKind::PlusOnePlusOne {
            self.log_event(TurnEvent::PlusCountersOn, on, 1);
            self.log_event(TurnEvent::PlusCountersBy, by, 1);
            // "each +1/+1 counter you've put on creatures under your
            // control this turn": judged before the counters change it.
            if by == on && was_creature {
                self.log_event(TurnEvent::PlusCountersOnOwnCreatures, by, n);
            }
        }
        // "you've put one or more +1/+1 counters on this creature this
        // turn": who put which kind on what (the bump below refreshes the
        // statics that read it).
        if self.pool.history(crate::card::CardPool::HISTORY_COUNTERS) {
            let e = (id, by, kind == CounterKind::PlusOnePlusOne);
            if !self.counters_put_this_turn.contains(&e) {
                self.counters_put_this_turn.push(e);
            }
        }
        self.cbump();
        // "if you put a counter on a creature this turn": asked once per
        // player each turn, after the bump (the counters may change what
        // the permanent is).
        if self.tallied(TurnEvent::CountersOnCreatureBy, by) == 0
            && self.characteristics(id).is_some_and(|c| c.is_creature())
        {
            self.log_event(TurnEvent::CountersOnCreatureBy, by, 1);
        }
        if self.object_first_watchers > 0 {
            self.note_object_event(id, crate::card::ObjEvent::CountersPut);
            if kind == CounterKind::Charge {
                self.note_object_event(id, crate::card::ObjEvent::ChargeCountersPut);
            }
            if kind == CounterKind::PlusOnePlusOne {
                self.note_object_event(id, crate::card::ObjEvent::PlusOneCountersPut);
            }
        }
        self.emit(Event::CountersAdded {
            obj: id,
            kind,
            n,
            by,
            before,
        });
    }

    /// CR 122.5: remove counters from a permanent.
    /// Remove every counter from a permanent (Vampire Hexmage).
    pub(super) fn remove_all_counters(&mut self, id: ObjId) {
        let counters = self.objects[id].counters.clone();
        for (kind, n) in counters {
            self.remove_counters(id, kind, n);
        }
    }

    /// Put the top `n` cards of `p`'s library into their graveyard (CR 701.13).
    pub(super) fn mill(&mut self, p: PlayerId, n: u32) {
        let n = self.mill_count(p, n);
        for _ in 0..n {
            let Some(top) = self.player(p).library.last().copied() else {
                return;
            };
            self.move_object(top, Zone::Graveyard, true);
        }
    }

    /// Create an emblem for `controller` (CR 114.1): an object in the
    /// command zone whose static abilities apply like a permanent's.
    pub(super) fn create_emblem(&mut self, def: CardRef, controller: PlayerId) -> ObjId {
        let id = self.new_object(def, controller, Zone::Command);
        self.objects[id].kind = ObjKind::Emblem;
        self.emblems.push(id);
        // An emblem never leaves the command zone (CR 114.1).
        let flags = self.pool.get(def).flags();
        self.cost_change_sources += u32::from(flags.has_cost_change());
        // "Islands you control have '{T}: Draw a card.'" (Mu Yanling, Sky
        // Dancer's emblem): a grant from the command zone gates the same
        // slow paths a permanent's does.
        self.grant_sources += u32::from(flags.grants_abilities());
        self.trigger_grant_sources += u32::from(flags.grants_triggers());
        // A player-level static (`player_statics_of`, the card grants).
        self.player_static_sources += u32::from(flags.has_player_static());
        // A replacement ability (Ajani Steadfast's emblem; `candidates`).
        self.replacement_sources += u32::from(flags.has_replacements());
        self.cbump();
        self.emit(Event::EmblemCreated {
            obj: id,
            def,
            controller,
        });
        id
    }

    /// Discard a card from hand (CR 701.8).
    pub(super) fn discard_card(&mut self, p: PlayerId, card: ObjId) {
        self.log_event(TurnEvent::Discarded, p, 1);
        self.emit(Event::Discard { player: p, card });
        let def = self.objects[card].def;
        if self
            .pool
            .get(def)
            .may_watch(&Event::Discard { player: p, card })
        {
            self.discard_this_triggers(p, card, def);
        }
        // "If a spell or ability an opponent controls causes you to
        // discard this card, put it onto the battlefield instead of putting
        // it into your graveyard." (Wilt-Leaf Liege, CR 701.9b, 614.1): the
        // discard is made by the resolving spell or ability, the top of
        // the stack, of another player's. It is still discarded.
        if self.pool.get(def).opponent_discard_enters && self.discard_by_opponent(p) {
            // "with two +1/+1 counters on it" (Dodecapod).
            let n = self.pool.get(def).opponent_discard_counters;
            if n > 0 {
                self.put_onto_battlefield_with(
                    card,
                    p,
                    Enter {
                        counters: Some((crate::card::CounterKind::PlusOnePlusOne, u32::from(n))),
                        ..Enter::default()
                    },
                );
            } else {
                self.put_onto_battlefield(card, p);
            }
            return;
        }
        // CR 702.35a: a card with madness is discarded into exile, and its
        // trigger lets its owner cast it for the madness cost.
        if self.pool.get(self.objects[card].def).madness.is_some() {
            let new = self.move_object(card, Zone::Exile, true);
            if let Some(o) = self.objects.get_mut(new)
                && o.zone == Zone::Exile
            {
                o.alt = AltCast::MadnessExiled;
                let def = o.def;
                let ability = self.pool.builtin(crate::card::Builtin::Madness);
                self.queue_builtin(p, ability, new, def);
            }
            return;
        }
        // Mayhem a permanent may give it later this turn (Green Goblin's
        // "Each nonland card in your graveyard has mayhem."): remembered
        // in a game with such a grant.
        let mayhem =
            self.pool.get(self.objects[card].def).mayhem.is_some() || self.pool.card_grants;
        let new = self.move_object(card, Zone::Graveyard, true);
        if mayhem
            && self
                .objects
                .get(new)
                .is_some_and(|o| o.zone == Zone::Graveyard)
        {
            self.mayhem_discarded.push(new);
        }
    }

    /// "When you discard this card" (CR 701.9): triggers from the card
    /// itself, controlled by the player discarding it; its source is the
    /// card as it was discarded (it has left the hand once the ability is
    /// put on the stack, and nothing reads it there).
    #[cold]
    #[inline(never)]
    fn discard_this_triggers(&mut self, p: PlayerId, card: ObjId, def: CardRef) {
        let by_opponent = self.discard_by_opponent(p);
        let abilities: SmallVec<[crate::card::AbilityId; 2]> = self
            .pool
            .get(def)
            .ability_ids
            .iter()
            .copied()
            .filter(|a| {
                matches!(self.pool.ability(*a),
                    crate::card::AbilityDef::Triggered(t) if t.trigger.discards_this()
                        // "When a spell or ability an opponent controls
                        // causes you to discard this card" (CR 701.9b).
                        && (by_opponent
                            || t.trigger != crate::card::TriggerSpec::DiscardedByOpponent))
            })
            .collect();
        for ability in abilities {
            let timestamp = self.tick();
            self.pending_triggers.push(crate::state::PendingTrigger {
                trigger_other: None,
                controller: p,
                ability: crate::state::StackAbility {
                    ability,
                    source: card,
                    def,
                    trigger_obj: Some(card),
                    trigger_player: Some(p),
                    trigger_amount: 0,
                },
                timestamp,
            });
        }
    }

    /// Whether a discard by `p` now is caused by a spell or ability another
    /// player controls (CR 701.9b): it is made as the top of the stack
    /// resolves, and that object is another player's. A discard as a cost,
    /// to hand size, or by `p`'s own spell or ability isn't.
    fn discard_by_opponent(&self, p: PlayerId) -> bool {
        self.this_way.is_some()
            && self
                .stack
                .last()
                .and_then(|s| self.objects.get(*s))
                .is_some_and(|o| o.controller != p)
    }

    /// Puts one of the pool's built-in triggered abilities (madness,
    /// suspend, cascade) among the pending triggers, from `source`.
    pub(super) fn queue_builtin(
        &mut self,
        controller: PlayerId,
        ability: crate::card::AbilityId,
        source: ObjId,
        def: CardRef,
    ) {
        let timestamp = self.tick();
        self.pending_triggers.push(crate::state::PendingTrigger {
            trigger_other: None,
            controller,
            ability: crate::state::StackAbility {
                ability,
                source,
                def,
                trigger_obj: None,
                trigger_player: None,
                trigger_amount: 0,
            },
            timestamp,
        });
    }

    pub(super) fn remove_counters(&mut self, id: ObjId, kind: CounterKind, n: u32) {
        // "Remove a counter from this creature": one at a time, of the kind
        // the engine picks for the player (-1/-1 first, then kinds that
        // don't change power or toughness, then the rest).
        if kind == CounterKind::Any {
            for _ in 0..n {
                let Some(o) = self.objects.get(id) else {
                    return;
                };
                let has = |k: CounterKind| o.counters(k) > 0;
                let pick = if has(CounterKind::MinusOneMinusOne) {
                    Some(CounterKind::MinusOneMinusOne)
                } else {
                    o.counters
                        .iter()
                        .filter(|(_, c)| *c > 0)
                        .map(|(k, _)| *k)
                        .min_by_key(|k| (k.pt().is_some(), *k == CounterKind::PlusOnePlusOne))
                };
                let Some(k) = pick else {
                    return;
                };
                self.remove_counters(id, k, 1);
            }
            return;
        }
        let Some(o) = self.objects.get_mut(id) else {
            return;
        };
        let n = n.min(o.counters(kind));
        if o.zone != Zone::Battlefield || n == 0 {
            return;
        }
        o.remove_counters(kind, n);
        let defeated = kind == CounterKind::Defense && o.counters(kind) == 0;
        self.cbump();
        // CR 611.2b: "for as long as it has a blight counter on it" may end.
        if self.linked_durations > 0 {
            self.sba_touch();
        }
        self.emit(Event::CountersRemoved { obj: id, kind, n });
        // CR 310.12b: a Siege's intrinsic "When the last defense counter is
        // removed from this permanent, exile it, then you may cast it
        // transformed without paying its mana cost."
        if defeated
            && let Some(c) = self.characteristics(id)
            && c.is_battle()
            && c.has_subtype(crate::card::Subtype::SIEGE)
        {
            let ability = self.pool.builtin(crate::card::Builtin::SiegeDefeated);
            let controller = self.objects[id].controller;
            self.queue_builtin(controller, ability, id, c.def);
        }
    }

    /// Unlock a Room's door (CR 709.5e-f): the permanent takes the
    /// definition of its new set of unlocked doors.
    /// A Class gains a level or a Case becomes solved (CR 716.2a,
    /// 719.3a): the permanent becomes that stage of its card, if it is at
    /// an earlier one. It stays the same object.
    pub(super) fn become_stage(&mut self, id: ObjId, stage: u8) {
        let Some(o) = self.objects.get(id) else {
            return;
        };
        if o.zone != Zone::Battlefield {
            return;
        }
        let stages = &self.pool.get(o.def).stages;
        let (Some(now), Some(&to)) = (
            stages.iter().position(|s| *s == o.def),
            stages.get(usize::from(stage)),
        ) else {
            return;
        };
        if now >= usize::from(stage) {
            return;
        }
        let flags = self.flags_of(&self.objects[id]);
        let legendary = self.legend_of(&self.objects[id]);
        self.count_sources(flags, legendary, false);
        self.objects[id].def = to;
        let flags = self.flags_of(&self.objects[id]);
        self.count_sources(flags, legendary, true);
        self.cbump();
        self.emit(Event::StageChanged { obj: id, stage });
    }

    /// Lock a Room's unlocked door ("Lock or unlock a door of target
    /// Room you control", CR 709.5): the permanent takes the definition of
    /// its remaining unlocked doors. Nothing triggers.
    pub(super) fn lock(&mut self, id: ObjId, door: u8) {
        let Some(o) = self.objects.get(id) else {
            return;
        };
        let Some(doors) = self.pool.get(o.def).doors.as_deref().copied() else {
            return;
        };
        let mut unlocked = doors.unlocked(o.def);
        if !unlocked[usize::from(door)] {
            return;
        }
        unlocked[usize::from(door)] = false;
        let flags = self.flags_of(&self.objects[id]);
        self.count_sources(flags, false, false);
        self.objects[id].def = doors.def_for(unlocked);
        let flags = self.flags_of(&self.objects[id]);
        self.count_sources(flags, false, true);
        self.cbump();
    }

    pub(super) fn unlock(&mut self, id: ObjId, door: u8) {
        let Some(o) = self.objects.get(id) else {
            return;
        };
        let Some(doors) = self.pool.get(o.def).doors.as_deref().copied() else {
            return;
        };
        let mut unlocked = doors.unlocked(o.def);
        if unlocked[usize::from(door)] {
            return;
        }
        unlocked[usize::from(door)] = true;
        let flags = self.flags_of(&self.objects[id]);
        self.count_sources(flags, false, false);
        self.objects[id].def = doors.def_for(unlocked);
        let flags = self.flags_of(&self.objects[id]);
        self.count_sources(flags, false, true);
        self.cbump();
        self.emit(Event::Unlocked {
            obj: id,
            door,
            fully: unlocked == [true, true],
        });
    }

    /// Destroy a permanent (CR 701.7), unless it is indestructible (CR
    /// 702.12b). Regeneration shields may replace it (CR 701.15).
    pub(super) fn destroy(&mut self, id: ObjId) {
        self.destroy_with(id, true);
    }

    pub(super) fn destroy_with(&mut self, id: ObjId, regenerate: bool) {
        self.destroy_inner(id, regenerate, false);
    }

    /// Destroy a permanent by a state-based action (CR 704.5g, 704.5h):
    /// not "as the result of an effect", so shield counters don't apply
    /// (CR 122.1c).
    pub(super) fn destroy_by_rule(&mut self, id: ObjId) {
        self.destroy_inner(id, true, true);
    }

    fn destroy_inner(&mut self, id: ObjId, regenerate: bool, by_rule: bool) {
        // CR 702.12b: an indestructible permanent can't be destroyed, so
        // there is no destruction for a regeneration shield or another
        // replacement to replace (the shield stays unused).
        if self
            .characteristics(id)
            .is_none_or(|c| c.has(Keyword::Indestructible))
        {
            return;
        }
        // "That creature can't be regenerated this turn".
        let regenerate = regenerate && (self.no_regen.is_empty() || !self.no_regen.contains(&id));
        self.propose(Proposed::Destroy {
            obj: id,
            regenerate,
            by_rule,
        });
    }

    /// CR 702.26b: `id` phases out, and what's attached to it with it
    /// (`indirect`, CR 702.26g). It stays the same object, out of the
    /// battlefield list, so nothing sees it; it leaves combat. No zone
    /// change happens and nothing triggers (CR 702.26d).
    pub(super) fn phase_out(&mut self, id: ObjId, indirect: bool) {
        let Some(o) = self.objects.get(id) else {
            return;
        };
        if o.zone != Zone::Battlefield {
            return;
        }
        let controller = o.controller;
        let attached: SmallVec<[ObjId; 2]> = self
            .battlefield
            .iter()
            .copied()
            .filter(|a| self.objects[*a].attached_to == Some(id))
            .collect();
        self.remove_from_combat(id);
        // The board counts are of the battlefield list, which it leaves.
        let (flags, legend) = {
            let o = &self.objects[id];
            (self.flags_of(o), self.pool.get(o.def).is_legendary())
        };
        self.count_sources(flags, legend, false);
        self.battlefield.retain(|x| *x != id);
        self.objects[id].zone = Zone::PhasedOut;
        self.phased_out.push(crate::state::PhasedOut {
            id,
            controller,
            indirect,
            lock: crate::state::PhaseLock::None,
        });
        for a in attached {
            self.phase_out(a, true);
        }
        self.cbump();
    }

    /// Whether a "can't phase in" lock still holds (`PhasedOut::lock`).
    fn phase_locked(&self, lock: crate::state::PhaseLock) -> bool {
        match lock {
            crate::state::PhaseLock::None => false,
            crate::state::PhaseLock::UntilTurnEnds(p, n) => {
                let begun = self.player(p).turns_begun;
                begun < n || (begun == n && self.active_player == p)
            }
            crate::state::PhaseLock::WhileControlled(id, p) => self
                .objects
                .get(id)
                .is_some_and(|o| o.zone == Zone::Battlefield && o.controller == p),
        }
    }

    /// CR 702.26a: the permanents that phased out under `p`'s control
    /// phase in, with those that phased out with them (CR 702.26g);
    /// returns them.
    pub(super) fn phase_in_all(&mut self, p: PlayerId) -> SmallVec<[ObjId; 2]> {
        let mut back: SmallVec<[ObjId; 2]> = self
            .phased_out
            .iter()
            .filter(|x| x.controller == p && !x.indirect && !self.phase_locked(x.lock))
            .map(|x| x.id)
            .collect();
        let mut i = 0;
        while i < back.len() {
            let id = back[i];
            for x in &self.phased_out {
                if x.indirect && self.objects.get(x.id).and_then(|o| o.attached_to) == Some(id) {
                    back.push(x.id);
                }
            }
            i += 1;
        }
        self.phased_out.retain(|x| !back.contains(&x.id));
        for id in &back {
            if let Some(o) = self.objects.get_mut(*id) {
                o.zone = Zone::Battlefield;
                self.battlefield.push(*id);
                let (flags, legend) = {
                    let o = &self.objects[*id];
                    (self.flags_of(o), self.pool.get(o.def).is_legendary())
                };
                self.count_sources(flags, legend, true);
            }
        }
        if !back.is_empty() {
            self.cbump();
        }
        back
    }

    fn destroy_now(&mut self, id: ObjId, by_rule: bool) {
        let Some(c) = self.characteristics(id) else {
            return;
        };
        if c.has(Keyword::Indestructible) {
            return;
        }
        let def = c.def;
        // "If a noncreature permanent under your control was destroyed
        // this turn by a spell or ability an opponent controlled" (Cobra
        // Trap): destroyed by the resolving spell or ability.
        if !by_rule
            && self.this_way.is_some()
            && !c.is_creature()
            && let Some(ctl) = self.objects.get(id).map(|o| o.controller)
            && self
                .stack
                .last()
                .and_then(|s| self.objects.get(*s))
                .is_some_and(|s| s.controller != ctl)
        {
            self.log_event(TurnEvent::NoncreatureDestroyedByOpponent, ctl, 1);
        }
        self.emit(Event::Destroyed { obj: id, def });
        self.move_object(id, Zone::Graveyard, true);
        self.note_moved_how(id, false);
    }
}
