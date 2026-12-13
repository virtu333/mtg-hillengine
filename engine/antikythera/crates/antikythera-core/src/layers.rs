//! The CR 613 layer system: derives every object's current characteristics
//! from printed values, counters, stored continuous effects, and the static
//! abilities of permanents on the battlefield.
//!
//! Within a layer, effects apply in timestamp order (CR 613.7) except that an
//! effect that depends on another applies after it (CR 613.8). An effect
//! that has started to apply keeps applying in later layers to the same
//! objects even if its ability is removed along the way (CR 613.6), and
//! effects of static abilities exist only while the ability does (CR 611.3).

use smallvec::SmallVec;

use crate::card::{
    AbilityDef, AbilityId, Layer, Modification, ObjFilter, PtValue, StaticCondition, Subtype,
};
use crate::ids::{ObjId, PlayerId, Timestamp};
use crate::state::{Affected, Characteristics, Derived, GameState, Zone, pt16};

/// Where an effect comes from, for identity across layers.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
enum Origin {
    Stored(usize),
    Static { source: ObjId, ability: AbilityId },
}

struct Live {
    origin: Origin,
    source: Option<ObjId>,
    controller: Option<PlayerId>,
    timestamp: Timestamp,
    /// Locked once the effect starts applying (CR 613.6).
    affected: Option<SmallVec<[ObjId; 4]>>,
    /// Has applied in some layer; from then on it keeps applying (CR 613.6).
    started: bool,
    /// Its ability was gone by the time it would have started (CR 613.8
    /// existence dependency); it never applies.
    dead: bool,
    filter: Option<ObjFilter>,
    parts: SmallVec<[Modification; 2]>,
}

/// The positions of `Work::ids`, by arena slot as `CharMap` keys them: a
/// lookup is two array reads and a key compare rather than a hash probe
/// (the pass asks for every object each effect touches). A repeated id
/// keeps its last position, as collecting into a map did.
#[derive(Clone)]
struct WorkIndex {
    /// Per arena slot: 1 + the position in `entries` of that slot's id,
    /// or 0.
    slots: Vec<u32>,
    /// Each distinct id and its position in `ids`.
    entries: Vec<(ObjId, usize)>,
}

impl WorkIndex {
    #[inline]
    fn slot(id: ObjId) -> usize {
        use slotmap::Key;
        (id.data().as_ffi() & 0xffff_ffff) as usize
    }

    fn new(ids: &[ObjId]) -> WorkIndex {
        let len = ids.iter().map(|id| Self::slot(*id) + 1).max().unwrap_or(0);
        let mut index = WorkIndex {
            slots: vec![0; len],
            entries: Vec::with_capacity(ids.len()),
        };
        for (i, id) in ids.iter().enumerate() {
            let s = Self::slot(*id);
            match index.slots[s].checked_sub(1).map(|e| e as usize) {
                Some(e) if index.entries[e].0 == *id => index.entries[e].1 = i,
                _ => {
                    // Live objects never share a slot; another id there
                    // would be a stale key, which no pass is given.
                    debug_assert_eq!(index.slots[s], 0, "two live objects in one arena slot");
                    index.entries.push((*id, i));
                    index.slots[s] =
                        u32::try_from(index.entries.len()).expect("fewer objects than u32::MAX");
                }
            }
        }
        index
    }

    #[inline]
    #[allow(clippy::trivially_copy_pass_by_ref)] // the map's signature, so callers are unchanged
    fn get(&self, id: &ObjId) -> Option<&usize> {
        let e = (*self.slots.get(Self::slot(*id))? as usize).checked_sub(1)?;
        match self.entries.get(e) {
            Some((k, i)) if k == id => Some(i),
            _ => None,
        }
    }

    /// The number of distinct ids.
    fn len(&self) -> usize {
        self.entries.len()
    }
}

impl std::ops::Index<&ObjId> for WorkIndex {
    type Output = usize;
    #[inline]
    fn index(&self, id: &ObjId) -> &usize {
        self.get(id).expect("an object of the pass")
    }
}

/// Working characteristics of every object plus per-object flags.
struct Work<'a> {
    state: &'a GameState,
    ids: Vec<ObjId>,
    index: WorkIndex,
    chars: Vec<Characteristics>,
    /// A permanent about to enter, judged as if on the battlefield under
    /// this controller (CR 614.12); it is the last of `ids`.
    entering: Option<(ObjId, PlayerId)>,
    /// CR 305.7: lost the abilities of its rules text.
    lost_printed: Vec<bool>,
    /// The characteristics a first pass ended with, in `ids` order. A
    /// condition on power or toughness that gates an effect in an earlier
    /// layer ("as long as this creature's power is 5 or greater, it can
    /// attack as though it didn't have defender") is judged against these,
    /// since the working power is not final until the last layers.
    settled: Option<Vec<Characteristics>>,
    /// Set while such a condition is being judged.
    use_settled: std::cell::Cell<bool>,
    /// A first pass met such a condition: run the second.
    needs_settled: std::cell::Cell<bool>,
    /// Some object's abilities changed in layer 6 (an ability granted or
    /// all removed, or the rules text's lost to a land type): only then
    /// are the static masks worked out again for the later layers.
    abilities_changed: bool,
}

impl Work<'_> {
    fn get(&self, id: ObjId) -> Option<&Characteristics> {
        self.index.get(&id).map(|i| &self.chars[*i])
    }

    /// The controller an object has, or will have as it enters.
    fn controller_of(&self, id: ObjId) -> PlayerId {
        match self.entering {
            Some((e, p)) if e == id => p,
            _ => self.state.objects[id].controller,
        }
    }

    fn on_battlefield(&self, id: ObjId) -> bool {
        self.state
            .objects
            .get(id)
            .is_some_and(|o| o.zone == Zone::Battlefield)
    }

    /// Objects a filter matches, judged for an effect from `source`
    /// controlled by `controller`.
    fn matching(
        &self,
        filter: &ObjFilter,
        source: Option<ObjId>,
        controller: Option<PlayerId>,
    ) -> SmallVec<[ObjId; 4]> {
        // Soulbond (CR 702.95b): the source and its partner, if paired.
        if filter.paired {
            return source
                .and_then(|s| Some((s, self.state.partner(s)?)))
                .filter(|(s, t)| self.on_battlefield(*s) && self.on_battlefield(*t))
                .map(|(s, t)| [s, t])
                .into_iter()
                .flatten()
                .collect();
        }
        // "The chosen creature gets +3/+3" (Tyrannical Pitlord): what the
        // source chose as it entered.
        if filter.chosen_linked {
            return source
                .filter(|s| self.on_battlefield(*s))
                .and_then(|s| {
                    self.state
                        .chosen_links
                        .iter()
                        .rev()
                        .find(|(src, _)| *src == s)
                        .map(|(_, t)| *t)
                })
                .filter(|t| self.on_battlefield(*t))
                .into_iter()
                .collect();
        }
        if filter.enchanted {
            return source
                .and_then(|s| self.state.objects.get(s))
                .and_then(|o| o.attached_to)
                .filter(|t| self.on_battlefield(*t))
                // "As long as equipped creature is attacking, it has first
                // strike ..." (The Masamune).
                .filter(|t| {
                    !filter.attacking
                        || self
                            .state
                            .combat
                            .as_ref()
                            .is_some_and(|cb| cb.attackers.iter().any(|a| a.id == *t))
                })
                .into_iter()
                .collect();
        }
        // "Creatures you control that are enchanted" (CR 303.4), "equipped
        // creatures": judged with the Auras' and Equipment's working
        // characteristics (`status_ok` would ask the cache being built).
        // "Modified" (CR 700.9) likewise asks what is attached (Upriser
        // Renegade's count of other modified creatures).
        let attached =
            filter.status.enchanted.is_some() || filter.status.equipped || filter.status.modified;
        let rest = if attached {
            let mut g = filter.clone();
            g.status.enchanted = None;
            g.status.aura_yours = false;
            g.status.equipped = false;
            g.status.modified = false;
            std::borrow::Cow::Owned(g)
        } else {
            std::borrow::Cow::Borrowed(filter)
        };
        // With no object listed twice the working characteristics are read
        // by position, as `gather_statics` does.
        let in_step = self.index.len() == self.ids.len();
        self.ids
            .iter()
            .enumerate()
            .filter(|&(i, id)| {
                let affectable = self.state.objects[*id].zone == Zone::Battlefield
                    || self.entering.is_some_and(|(e, _)| e == *id);
                let c = if in_step {
                    &self.chars[i]
                } else {
                    &self.chars[self.index[id]]
                };
                affectable
                    && filter.matches(*id, self.controller_of(*id), c, source, controller)
                    // "Commander creatures you own" (Flaming Fist): the
                    // effect's controller owns it.
                    && (!filter.status.you_own
                        || controller.is_some_and(|p| self.state.objects[*id].owner == p))
                    // "Creatures you control but don't own" (Laughing
                    // Jasper Flint).
                    && (!filter.status.not_own
                        || controller.is_some_and(|p| self.state.objects[*id].owner != p))
                    && self.status_ok_working(&rest, *id, c)
                    // "Each creature that's attacking one of your opponents
                    // has trample." (Oviya): judged for the effect's
                    // controller; only the attack target, no
                    // characteristics.
                    && (!(filter.status.attacking_opponent || filter.status.attacking_you_player)
                        || controller
                            .is_some_and(|p| self.state.player_quals_ok(&filter.status, *id, p)))
                    && (!attached || self.attached_ok(filter, *id, controller))
            })
            .map(|(_, id)| *id)
            .collect()
    }

    /// `GameState::status_ok` for a filter with alternatives, each side
    /// matched against the working characteristics (`status_ok` itself
    /// would ask for the characteristics being built, and recurse):
    /// "Insects and Spiders you control get +1/+1".
    fn status_ok_working(&self, f: &ObjFilter, id: ObjId, c: &Characteristics) -> bool {
        // "Creatures you control with toxic have lifelink" (Skrelv's
        // Hive, CR 702.164): toxic among the working abilities, not the
        // cache being built (which would recurse).
        if f.status.toxic {
            if !c
                .abilities
                .iter()
                .any(|a| matches!(self.state.pool.ability(*a), AbilityDef::Toxic(_)))
            {
                return false;
            }
            let mut g = f.clone();
            g.status.toxic = false;
            return self.status_ok_working(&g, id, c);
        }
        // "+1/+1 for each Aura you control that's attached to a creature"
        // (Sage's Reverie, CR 303.4): the host's working characteristics,
        // not the cache being built (which would recurse).
        if let Some(on) = f.status.on {
            let host_id = self.state.objects.get(id).and_then(|o| o.attached_to);
            let host = host_id.and_then(|h| self.index.get(&h).map(|wi| self.chars[*wi]));
            let ok = host.is_some_and(|h| match on {
                crate::card::OnHost::Creature => h.is_creature(),
                crate::card::OnHost::Land => h.is_land(),
                crate::card::OnHost::CreatureYouControl => {
                    h.is_creature()
                        && host_id
                            .is_some_and(|hid| self.controller_of(hid) == self.controller_of(id))
                }
            });
            if !ok {
                return false;
            }
            let mut g = f.clone();
            g.status.on = None;
            return self.status_ok_working(&g, id, c);
        }
        let Some(alt) = &f.or else {
            return self.state.status_ok(f, id);
        };
        // Neither side has state to judge: the sides' characteristics,
        // without a copy of the filter.
        if !f.needs_state_own() && !alt.needs_state() {
            return f.matches(id, self.controller_of(id), c, None, None);
        }
        let base = ObjFilter {
            or: None,
            ..f.clone()
        };
        let side = |g: &ObjFilter| {
            g.matches(id, self.controller_of(id), c, None, None) && self.status_ok_working(g, id, c)
        };
        side(&base) || side(alt)
    }

    /// `status.enchanted` and `status.equipped` for `id`, from the working
    /// characteristics of what is attached to it.
    /// With `status.aura_yours`, an Aura `controller` controls ("enchanted
    /// by an Aura you control").
    fn attached_ok(&self, filter: &ObjFilter, id: ObjId, controller: Option<PlayerId>) -> bool {
        let has = |sub: Subtype| {
            self.ids.iter().any(|a| {
                self.on_battlefield(*a)
                    && self.state.objects[*a].attached_to == Some(id)
                    && self.chars[self.index[a]].has_subtype(sub)
                    && (!filter.status.aura_yours
                        || sub != Subtype::AURA
                        || controller.is_some_and(|p| self.controller_of(*a) == p))
            })
        };
        let is = |a: ObjId, sub: Subtype| {
            self.index
                .get(&a)
                .is_some_and(|i| self.chars[*i].has_subtype(sub))
        };
        filter
            .status
            .enchanted
            .is_none_or(|e| has(Subtype::AURA) == e)
            && (!filter.status.equipped || has(Subtype::EQUIPMENT))
            && (!filter.status.modified
                || self
                    .state
                    .modified(id, |a| is(a, Subtype::EQUIPMENT), |a| is(a, Subtype::AURA)))
    }
}

/// Compute the characteristics of every battlefield object.
pub fn compute_battlefield(state: &GameState) -> Derived {
    compute(state, None)
}

/// CR 614.12: the characteristics `obj` would have on the battlefield under
/// `controller`, given the continuous effects now in play (its own static
/// abilities included), to decide which of its "enters" replacement effects
/// apply.
pub fn compute_entering(state: &GameState, obj: ObjId, controller: PlayerId) -> Characteristics {
    match compute(state, Some((obj, controller))) {
        Derived::Printed => state.base_characteristics(&state.objects[obj]),
        Derived::Battlefield(map) => map[&obj],
    }
}

#[cfg(debug_assertions)]
thread_local! {
    /// Whether a layer pass is running on this thread (debug builds).
    static IN_PASS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Debug builds: fails at once, by name, when something inside the layer
/// pass asks for finished characteristics (`GameState::characteristics`)
/// while the cache is invalid. That call starts another pass, which asks
/// again: unbounded recursion and a stack overflow in a release build.
/// Code run by the pass must read the pass's own working characteristics
/// (`Work::chars`).
#[cfg(debug_assertions)]
struct PassGuard;

#[cfg(debug_assertions)]
impl PassGuard {
    fn enter() -> PassGuard {
        IN_PASS.with(|f| {
            assert!(
                !f.replace(true),
                "layers::compute re-entered: code inside the layer pass asked for finished \
                 characteristics; read the pass's working characteristics instead"
            );
        });
        PassGuard
    }
}

#[cfg(debug_assertions)]
impl Drop for PassGuard {
    fn drop(&mut self) {
        IN_PASS.with(|f| f.set(false));
    }
}

#[allow(clippy::too_many_lines)] // the layer loop
fn compute(state: &GameState, entering: Option<(ObjId, PlayerId)>) -> Derived {
    #[cfg(debug_assertions)]
    let _guard = PassGuard::enter();
    match pass(state, entering, None, Layer::L7dSwitchPt) {
        (Derived::Battlefield(first), true) => {
            pass(state, entering, Some(first), Layer::L7dSwitchPt).0
        }
        (d, _) => d,
    }
}

/// A battlefield object's base power (Kutzil, Malamet Exemplar's rulings,
/// CR 613.4a-b): its power after the characteristic-defining and setting
/// effects of layers 7a and 7b, before modifications and counters. A
/// layer pass of its own each call, so only the rare filter and count
/// that read it (`StatusQuals::power_over_base`,
/// `CountExpr::PowerOverBase`) ask.
pub fn base_power(state: &GameState, id: ObjId) -> Option<i16> {
    let obj = state.objects.get(id)?;
    if obj.zone != Zone::Battlefield {
        return Some(state.base_characteristics(obj).power);
    }
    #[cfg(debug_assertions)]
    let _guard = PassGuard::enter();
    match pass(state, None, None, Layer::L7bSetPt).0 {
        Derived::Printed => Some(state.base_characteristics(obj).power),
        Derived::Battlefield(map) => map.get(&id).map(|c| c.power),
    }
}

/// One pass over the layers; the flag says a condition wanted the final
/// power and toughness, which only a second pass given `settled` has.
#[allow(clippy::too_many_lines)]
fn pass(
    state: &GameState,
    entering: Option<(ObjId, PlayerId)>,
    settled: Option<crate::state::CharMap>,
    through: Layer,
) -> (Derived, bool) {
    // Fast path: nothing can modify anything.
    let plain = |id: &ObjId| {
        let o = &state.objects[*id];
        o.counters.is_empty()
            && o.except.is_none()
            && o.sized == 0
            && o.marks & crate::state::OBJ_MERGED == 0
            && !o.riot_haste()
            && !o.suspected()
            && !matches!(
                o.alt,
                crate::state::AltCast::Suspend
                    | crate::state::AltCast::Dash
                    | crate::state::AltCast::Blitz
            )
            && !state.pool.get(o.def).has_static()
    };
    let simple = state.effects.is_empty()
        && state.emblems.is_empty()
        && state.graveyard_static_cards == 0
        && state.desig.tempted == [0; 4]
        && state.battlefield.iter().all(plain)
        && entering.is_none_or(|(e, _)| plain(&e));
    if simple {
        return (Derived::Printed, false);
    }
    // Emblems (CR 114) are sources of static abilities but, being in the
    // command zone, never affected (`matching` skips them).
    let mut ids: Vec<ObjId> = state.battlefield.clone();
    ids.extend(state.emblems.iter().copied());
    // Cards whose static abilities work from a graveyard (CR 113.6b; "As
    // long as this card is in your graveyard ...", Wonder) are sources
    // likewise, never affected (`matching` takes battlefield objects).
    if state.graveyard_static_cards > 0 {
        for p in state.players_in_game() {
            ids.extend(
                state
                    .player(p)
                    .graveyard
                    .iter()
                    .copied()
                    .filter(|id| state.pool.get(state.objects[*id].def).graveyard_statics),
            );
        }
    }
    if let Some((e, _)) = entering {
        // CR 614.12: only effects that already exist; a permanent put
        // onto the battlefield by the same instruction, before this one,
        // isn't there yet.
        if state.this_way.is_some() {
            ids.retain(|id| !state.entered_together(*id));
        }
        ids.push(e);
    }
    let mut chars: Vec<Characteristics> = ids
        .iter()
        .map(|id| state.base_characteristics(&state.objects[*id]))
        .collect();
    let index = WorkIndex::new(&ids);
    let lost_printed = vec![false; ids.len()];
    // In `ids` order, as the working characteristics are.
    let settled: Option<Vec<Characteristics>> =
        settled.and_then(|mut m| ids.iter().map(|id| m.remove(id)).collect());
    let mut work = Work {
        state,
        ids,
        index,
        chars: std::mem::take(&mut chars),
        lost_printed,
        entering,
        settled,
        use_settled: std::cell::Cell::new(false),
        needs_settled: std::cell::Cell::new(false),
        abilities_changed: false,
    };

    let mut live = stored_effects(state);

    // Each object's static abilities' layers, for `gather_statics`: only
    // layer 6 changes abilities, so these hold through layer 5 and, worked
    // out again, from layer 7a on.
    let mut masks = static_masks(&work);
    for layer in Layer::ALL {
        // CR 305.7: a land that became a basic land type loses the abilities
        // of its rules text; this takes effect in the ability layer.
        if layer == Layer::L6Ability {
            for (i, lost) in work.lost_printed.iter().enumerate() {
                if *lost {
                    work.abilities_changed = true;
                    let printed = work
                        .state
                        .base_characteristics(&work.state.objects[work.ids[i]]);
                    let c = &mut work.chars[i];
                    c.keywords = c.keywords.difference(printed.keywords);
                    c.abilities.retain(|a| !printed.abilities.contains(a));
                }
            }
        }
        // CR 701.54c: "Your Ring-bearer is legendary", from The Ring
        // emblem, which entered the game before any permanent it affects.
        if layer == Layer::L4Type && state.desig.tempted != [0; 4] {
            for p in state.players_in_game() {
                if let Some(b) = state.ring_bearer(p)
                    && let Some(&wi) = work.index.get(&b)
                {
                    work.chars[wi].supertypes = work.chars[wi]
                        .supertypes
                        .with(crate::card::Supertype::Legendary);
                }
            }
        }
        if layer == Layer::L7aCda && work.abilities_changed {
            masks = static_masks(&work);
        }
        gather_statics(
            &work,
            &mut live,
            layer,
            (layer != Layer::L6Ability).then_some(&masks),
        );
        // A static ability granted in layer 6 ("has 'This creature has
        // hexproof as long as it's untapped'", Giant's Amulet) exists once
        // the grant has applied; its own layer-6 effect applies after the
        // grant in the same layer (CR 613.8a: it depends on the grant).
        // A later round applies only the effects it newly gathered.
        let mut from = 0;
        while apply_layer(&mut work, &mut live, from, layer) && layer == Layer::L6Ability {
            from = live.len();
            gather_statics(&work, &mut live, layer, None);
            if from == live.len() {
                break;
            }
        }
        apply_counters(&mut work, layer);
        if layer == through {
            break;
        }
    }

    let again = work.needs_settled.get() && work.settled.is_none();
    (
        Derived::Battlefield(crate::state::CharMap::new(work.ids, work.chars)),
        again,
    )
}

/// Applies the live effects from index `from` on that have a part in
/// `layer`, in dependency and timestamp order. Returns whether one of them
/// granted a static ability with a layer-6 part.
#[allow(clippy::too_many_lines)] // the dependency order, then one arm per kind of part
fn apply_layer(work: &mut Work<'_>, live: &mut [Live], from: usize, layer: Layer) -> bool {
    let mut granted_static = false;
    {
        // Effects with a part in this layer.
        let mut here: Vec<usize> = live
            .iter()
            .enumerate()
            .skip(from)
            .filter(|(_, l)| !l.dead && l.parts.iter().any(|p| p.layer() == layer))
            .map(|(i, _)| i)
            .collect();
        if here.is_empty() {
            return false;
        }
        // Lock affected sets of effects starting now (CR 613.6).
        for &i in &here {
            if live[i].affected.is_none() {
                let l = &live[i];
                let set = work.matching(
                    l.filter.as_ref().expect("filter or locked set"),
                    l.source,
                    l.controller,
                );
                live[i].affected = Some(set);
            }
        }
        here.sort_by_key(|i| live[*i].timestamp);
        let (order, waited) = dependency_order(work, live, &here, layer);
        for i in order {
            // CR 613.6, 613.8: an effect that waited for one it depends on
            // finds what it applies to once that one has applied ("Vehicle
            // creatures you control are the chosen creature type" after the
            // Vehicle is crewed, Lifecraft Engine).
            if !live[i].started
                && waited.contains(&i)
                && let Some(filter) = &live[i].filter
            {
                let set = work.matching(filter, live[i].source, live[i].controller);
                live[i].affected = Some(set);
            }
            if !live[i].started {
                // A static ability's effect exists only if the ability still
                // does once the effects it depends on have applied.
                if let Origin::Static { source, ability } = live[i].origin {
                    let exists = work.index.get(&source).is_some_and(|wi| {
                        !work.lost_printed[*wi] && work.chars[*wi].abilities.contains(&ability)
                    });
                    if !exists {
                        live[i].dead = true;
                        continue;
                    }
                }
                live[i].started = true;
            }
            let l = &live[i];
            let targets = l.affected.clone().unwrap_or_default();
            for part in l.parts.iter().filter(|p| p.layer() == layer) {
                // "has all activated abilities of ...": the abilities those
                // objects have now, each granted (CR 613.1f).
                // "protection from each color among permanents you
                // control": their colors as layer 5 left them.
                if matches!(part, Modification::ProtectionFromColorsYouControl) {
                    let you = l
                        .controller
                        .or_else(|| l.source.map(|s| work.controller_of(s)));
                    let mut colors = crate::mana::ColorSet::default();
                    for id in &work.state.battlefield {
                        if Some(work.controller_of(*id)) == you
                            && let Some(c) = work.get(*id)
                        {
                            colors = colors.union(c.colors);
                        }
                    }
                    let ks = crate::card::KeywordSet::of(
                        colors.iter().map(crate::card::Keyword::protection_from),
                    );
                    for t in &targets {
                        if let Some(&wi) = work.index.get(t) {
                            apply(work, wi, &Modification::AddKeywords(ks));
                        }
                    }
                    continue;
                }
                if let Modification::AddActivatedOf(from)
                | Modification::AddNonmanaActivatedOf(from) = part
                {
                    let mut granted = activated_of(work, l.source, l.controller, from);
                    if matches!(part, Modification::AddNonmanaActivatedOf(_)) {
                        let pool = &work.state.pool;
                        granted.retain(|a| {
                            matches!(pool.ability(*a), AbilityDef::Activated(ab) if !ab.is_mana_ability())
                        });
                    }
                    for t in &targets {
                        if let Some(&wi) = work.index.get(t) {
                            for a in &granted {
                                apply(work, wi, &Modification::AddAbility(*a));
                            }
                        }
                    }
                    continue;
                }
                // "Each legendary creature you control gets +1/+1 for each
                // other legendary creature you control" (Heroes' Podium):
                // over a group, "other" is other than the creature it
                // applies to, so the count is that creature's (and a
                // "same" filter is relative to it too).
                if let Modification::ModifyPtPer {
                    power,
                    toughness,
                    count: count @ crate::card::CountExpr::Permanents(f),
                } = part
                    && ((f.relation == crate::card::Relation::Other && f.attached_to.is_none())
                        // "Each creature you control gets +2/+0 for each
                        // Equipment attached to it" (Bruenor
                        // Battlehammer): attached to the creature it
                        // applies to.
                        || f.attached_to == Some(crate::card::AttachedTo::SourceHost))
                    && l.filter.as_ref().is_some_and(|a| {
                        a.relation != crate::card::Relation::This && !a.enchanted && !a.paired
                    })
                {
                    // "attached to it": to the creature, counted as the
                    // source of its own count.
                    let own;
                    let count = if f.attached_to == Some(crate::card::AttachedTo::SourceHost) {
                        let mut g = f.clone();
                        g.attached_to = Some(crate::card::AttachedTo::Source);
                        own = crate::card::CountExpr::Permanents(g);
                        &own
                    } else {
                        count
                    };
                    for t in &targets {
                        if let Some(&wi) = work.index.get(t) {
                            let n = per_count(work, Some(*t), l.controller, count);
                            apply(
                                work,
                                wi,
                                &Modification::ModifyPt {
                                    power: power.saturating_mul(n),
                                    toughness: toughness.saturating_mul(n),
                                },
                            );
                        }
                    }
                    continue;
                }
                // "Equipped creature has base power and toughness X/X,
                // where X is your life total" (CR 613.4b): set in layer 7b
                // from the count of the static ability's source and
                // controller, not of each creature it applies to.
                if let Modification::CdaPt {
                    count,
                    sets,
                    plus_toughness,
                    granted: true,
                } = part
                    && l.source.is_some()
                    && !targets.iter().all(|t| Some(*t) == l.source)
                {
                    let n = per_count(work, l.source, l.controller, count);
                    let set = |on: bool, v: i32| {
                        if on {
                            PtValue::Fixed(v)
                        } else {
                            PtValue::Unchanged
                        }
                    };
                    let part = Modification::SetPt {
                        power: set(sets.power(), n),
                        toughness: set(sets.toughness(), n.saturating_add(*plus_toughness)),
                    };
                    for t in &targets {
                        if let Some(&wi) = work.index.get(t) {
                            apply(work, wi, &part);
                        }
                    }
                    continue;
                }
                // "Each non-Human creature you control gets +1/+1 for each
                // of its creature types": each creature's own count.
                if let Modification::ModifyPtPer {
                    power,
                    toughness,
                    count:
                        count @ (crate::card::CountExpr::ItsCreatureTypes(_)
                        | crate::card::CountExpr::ItsColors
                        | crate::card::CountExpr::ItsManaValue
                        | crate::card::CountExpr::ItsCounters(_)
                        | crate::card::CountExpr::ItsSymbols(_)
                        | crate::card::CountExpr::SharesTypeWithIt(_)),
                } = part
                {
                    for t in &targets {
                        if let Some(&wi) = work.index.get(t) {
                            let n = per_count(work, Some(*t), l.controller, count);
                            apply(
                                work,
                                wi,
                                &Modification::ModifyPt {
                                    power: power.saturating_mul(n),
                                    toughness: toughness.saturating_mul(n),
                                },
                            );
                        }
                    }
                    continue;
                }
                // "for each ...": the count is the source's, once.
                let part = match part {
                    Modification::ModifyPtPer {
                        power,
                        toughness,
                        count,
                    } => {
                        let n = per_count(work, l.source, l.controller, count);
                        Modification::ModifyPt {
                            power: power.saturating_mul(n),
                            toughness: toughness.saturating_mul(n),
                        }
                    }
                    other => other.clone(),
                };
                if let Modification::AddAbility(a) = part
                    && let AbilityDef::Static(sa) = work.state.pool.ability(a)
                    && sa.parts.iter().any(|p| p.layer() == Layer::L6Ability)
                {
                    granted_static = true;
                }
                for t in &targets {
                    if let Some(&wi) = work.index.get(t) {
                        apply(work, wi, &part);
                    }
                }
            }
        }
    }
    granted_static
}

/// The number of creature types an object has (CR 205.3m): every one with
/// changeling or "all creature types" (CR 702.73a).
pub(crate) fn creature_type_count(c: &Characteristics) -> u32 {
    if c.has(crate::card::Keyword::Changeling)
        || c.subtypes
            .contains(&crate::card::Subtype::ALL_CREATURE_TYPES)
    {
        return u32::MAX;
    }
    let n = c.subtypes.iter().filter(|s| s.is_creature_type()).count();
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Whether a filter looks at power or toughness.
fn filter_reads_pt(f: &ObjFilter) -> bool {
    f.power.is_some()
        || f.toughness.is_some()
        || f.status.toughness_over_power
        || f.status.pt_equal.is_some()
        || f.or.as_deref().is_some_and(filter_reads_pt)
}

/// Whether a condition looks at power or toughness, or at the source's
/// keywords: final only after a later layer than its own.
fn condition_reads_pt(cond: &StaticCondition) -> bool {
    match cond {
        // "This creature has indestructible as long as it has defender."
        // (Manor Gargoyle): its keywords are final only after layer 6.
        StaticCondition::SourceIs(f) if !f.keywords.is_empty() || !f.not_keywords.is_empty() => {
            true
        }
        StaticCondition::SourceIs(f)
        | StaticCondition::AttachedIs(f)
        | StaticCondition::AttachedInCombatWith(f)
        | StaticCondition::YouControlNone(f)
        | StaticCondition::PlayerControlsNone(f)
        | StaticCondition::YouControl { filter: f, .. }
        | StaticCondition::OpponentControls { filter: f, .. }
        | StaticCondition::OnBattlefield { filter: f, .. }
        | StaticCondition::YouControlAtMost { filter: f, .. } => filter_reads_pt(f),
        StaticCondition::YouControlEach(fs) => fs.iter().any(filter_reads_pt),
        StaticCondition::TotalPower(_)
        | StaticCondition::DifferentPowers(_)
        | StaticCondition::TotalToughness(_) => true,
        StaticCondition::And(a, b) | StaticCondition::Or(a, b) => {
            condition_reads_pt(a) || condition_reads_pt(b)
        }
        StaticCondition::Not(a) => condition_reads_pt(a),
        _ => false,
    }
}

/// Stored effects (from resolved spells and abilities) as live effects.
fn stored_effects(state: &GameState) -> Vec<Live> {
    state
        .effects
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let (affected, filter, controller) = match &e.affected {
                Affected::Objects(set) => (Some(set.iter().copied().collect()), None, None),
                Affected::Filter { filter, controller } => {
                    (None, Some(filter.clone()), Some(*controller))
                }
            };
            Live {
                origin: Origin::Stored(i),
                source: e.source,
                controller: Some(controller.unwrap_or(e.controller)),
                timestamp: e.timestamp,
                affected,
                filter,
                parts: e.parts.clone(),
                started: false,
                dead: false,
            }
        })
        .collect()
}

/// For a condition counting permanents: "an Equipment named Bride's Gown
/// is attached to a creature you control" (Groom's Finery: what it is
/// attached to, with the working characteristics) and "you control five
/// or more modified creatures" (Jugan Defends the Temple, CR 700.9).
fn condition_attach_ok(
    work: &Work<'_>,
    chars: &[Characteristics],
    filter: &ObjFilter,
    id: ObjId,
    you: PlayerId,
) -> bool {
    if let Some(on) = filter.status.on {
        let Some(h) = work.state.objects[id].attached_to else {
            return false;
        };
        let Some(hc) = work.index.get(&h).map(|wi| &chars[*wi]) else {
            return false;
        };
        let ok = work.on_battlefield(h)
            && match on {
                crate::card::OnHost::Creature => hc.is_creature(),
                crate::card::OnHost::Land => hc.is_land(),
                crate::card::OnHost::CreatureYouControl => {
                    hc.is_creature() && work.controller_of(h) == you
                }
            };
        if !ok {
            return false;
        }
    }
    !filter.status.modified
        || work.attached_ok(
            &ObjFilter {
                status: crate::card::StatusQuals {
                    modified: true,
                    ..crate::card::StatusQuals::default()
                },
                ..ObjFilter::default()
            },
            id,
            Some(you),
        )
}

/// Whether a conditional static ability's condition holds (CR 611.3a),
/// judged from its source's controller with the characteristics worked
/// out so far.
#[allow(clippy::too_many_lines)] // one arm per condition
fn static_condition_holds(work: &Work<'_>, cond: &StaticCondition, source: ObjId) -> bool {
    let state = work.state;
    let you = work.controller_of(source);
    let chars: &[Characteristics] = match &work.settled {
        Some(s) if work.use_settled.get() => s,
        _ => &work.chars,
    };
    match cond {
        // A token waiting on the state-based check is not a card (CR
        // 111.8, 704.5d).
        StaticCondition::CardsInGraveyard(n) => state.cards_in_graveyard(you) >= *n as usize,
        StaticCondition::CardsInExile(n) => state.cards_in_exile() >= *n as usize,
        StaticCondition::UnlockedDoors(n) => state.unlocked_doors(you) >= *n,
        StaticCondition::UnlockedDoorNames(n) => state.unlocked_door_names(you) >= *n as usize,
        StaticCondition::ExiledWith(n) => state.count_exiled_with(source, None, you) >= *n as usize,
        StaticCondition::TypesExiledWith(n) => state.types_exiled_with(source) >= *n,
        StaticCondition::ExiledWithShareType => state.exiled_with_share_type(source),
        // Permanents still on the battlefield are judged with the
        // characteristics worked out so far, the rest as they last existed.
        StaticCondition::Happened { count, cmp, n }
            if count.who == crate::card::TurnWho::You
                && matches!(
                    count.kind,
                    crate::card::TurnEvent::Entered | crate::card::TurnEvent::Attacked
                ) =>
        {
            match &count.filter {
                Some(f) => cmp.holds(listed(work, chars, count.kind, f, you, source), *n),
                None => state.condition_history(cond, you, source),
            }
        }
        StaticCondition::CardTypesInGraveyard(n) => {
            let mut types = crate::card::TypeSet::default();
            for g in &state.player(you).graveyard {
                types = types.union(state.pool.get(state.objects[*g].def).types);
            }
            types.len() >= *n
        }
        StaticCondition::YouControl { filter, at_least } => {
            // "As long as you control eight or more permanents named Phoenix
            // Fleet Airship": "named ~" filled in from the source's
            // definition (its name, which no layer here changes).
            let filled;
            let filter = if let Some(crate::card::Same {
                of: crate::card::SameOf::Source,
                what: crate::card::SameWhat::Name | crate::card::SameWhat::NotName,
            }) = filter.same
                && let Some(o) = state.objects.get(source)
            {
                filled = filter.with_same(
                    Some(o.def),
                    crate::mana::ColorSet::default(),
                    None,
                    crate::card::TypeSet::EMPTY,
                );
                &filled
            } else {
                filter
            };
            let n = work
                .ids
                .iter()
                .filter(|id| {
                    work.on_battlefield(**id)
                        && filter.matches(
                            **id,
                            work.controller_of(**id),
                            &chars[work.index[*id]],
                            Some(source),
                            Some(you),
                        )
                        // "a creature with three or more level counters
                        // on it".
                        && filter
                            .status
                            .counter
                            .is_none_or(|q| state.objects[**id].counters_match(q))
                        // "As long as you control a transformed permanent".
                        && (!filter.status.transformed
                            || state.is_transformed(&state.objects[**id]))
                        // "As long as you control a token" (Druid of the
                        // Spade).
                        && is_token_ok(state, filter, **id)
                        && condition_attach_ok(work, chars, filter, **id, you)
                })
                .count();
            n >= *at_least as usize
        }
        StaticCondition::YourTurn => state.active_player == you,
        StaticCondition::TopCard(_) | StaticCondition::UnspentMana(_) => {
            state.condition_now(cond, you, source)
        }
        StaticCondition::CountAtLeast(c, n) => {
            per_count(work, Some(source), None, c) >= i32::try_from(*n).unwrap_or(i32::MAX)
        }
        StaticCondition::SourceAttackedBattle => state.battle_attackers_this_turn.contains(&source),
        StaticCondition::NotYourTurn => state.active_player != you,
        StaticCondition::YourMainPhase => state.active_player == you && state.step.is_main(),
        StaticCondition::YourCombatPhase => {
            state.active_player == you && state.step.phase() == crate::turn::Phase::Combat
        }
        StaticCondition::FirstCombatPhase => {
            state.step.phase() == crate::turn::Phase::Combat && state.combats_this_turn <= 1
        }
        StaticCondition::FirstEndStep => {
            state.step == crate::turn::Step::End && state.end_steps_this_turn <= 1
        }
        StaticCondition::FirstUpkeep => {
            state.step == crate::turn::Step::Upkeep && state.upkeeps_this_turn <= 1
        }
        StaticCondition::SourceAttacking => state
            .combat
            .as_ref()
            .is_some_and(|c| c.attackers.iter().any(|a| a.id == source)),
        StaticCondition::SourceMonstrous => state
            .objects
            .get(source)
            .is_some_and(super::state::GameObject::monstrous),
        StaticCondition::SourceRenowned => state
            .objects
            .get(source)
            .is_some_and(super::state::GameObject::renowned),
        StaticCondition::SourceSuspected(want) => {
            state
                .objects
                .get(source)
                .is_some_and(super::state::GameObject::suspected)
                == *want
        }
        StaticCondition::SourceEnchanted | StaticCondition::SourceEquipped => {
            let want = if *cond == StaticCondition::SourceEnchanted {
                crate::card::Subtype::AURA
            } else {
                crate::card::Subtype::EQUIPMENT
            };
            work.ids.iter().any(|id| {
                work.on_battlefield(*id)
                    && state.objects[*id].attached_to == Some(source)
                    && chars[work.index[id]].has_subtype(want)
            })
        }
        StaticCondition::OpponentLifeAtMost(n) => state
            .players_in_game()
            .any(|p| p != you && state.player(p).life <= *n),
        StaticCondition::YourLife { n, at_least } => {
            let l = state.player(you).life;
            if *at_least { l >= *n } else { l <= *n }
        }
        StaticCondition::YourLifeExactly(n) => state.player(you).life == *n,
        // CR 103.4: the starting life total.
        StaticCondition::LifeVsStarting { at_least, below } => {
            let d = state.player(you).life - state.starting_life;
            if *below { d < 0 } else { d >= *at_least }
        }
        StaticCondition::LifeAtMostHalfStarting => {
            2 * state.player(you).life <= state.starting_life
        }
        StaticCondition::AnyPlayerLifeAtMost(n) => {
            state.players_in_game().any(|p| state.player(p).life <= *n)
        }
        StaticCondition::MoreLifeThanOpponent => {
            let l = state.player(you).life;
            state
                .players_in_game()
                .any(|p| p != you && state.player(p).life < l)
        }
        StaticCondition::BasicLandTypes(n) => {
            let mut seen = crate::mana::ColorSet::default();
            for id in &work.ids {
                let c = &chars[work.index[id]];
                if work.on_battlefield(*id) && work.controller_of(*id) == you && c.is_land() {
                    for s in &c.subtypes {
                        if let Some(col) = s.basic_color() {
                            seen = seen.with(col);
                        }
                    }
                }
            }
            seen.iter().count() >= *n as usize
        }
        StaticCondition::SourceCounters { kind, n, at_least } => {
            let have = state.objects.get(source).map_or(0, |o| o.counters(*kind));
            if *at_least { have >= *n } else { have <= *n }
        }
        StaticCondition::SourceCounterParity { even } => {
            let have = state
                .objects
                .get(source)
                .map_or(0, |o| o.counters(crate::card::CounterKind::Any));
            have.is_multiple_of(2) == *even
        }
        // CR 702.176a: cast for its impending cost, with a time counter.
        StaticCondition::Impending => state.objects.get(source).is_some_and(|o| {
            o.alt == crate::state::AltCast::Impending
                && o.counters(crate::card::CounterKind::Time) > 0
        }),
        StaticCondition::OpponentPoisonAtLeast(n) => state
            .players_in_game()
            .any(|p| p != you && state.player(p).poison >= *n),
        StaticCondition::Or(a, b) => {
            static_condition_holds(work, a, source) || static_condition_holds(work, b, source)
        }
        StaticCondition::Not(a) => !static_condition_holds(work, a, source),
        StaticCondition::YouControlEach(filters) => filters.iter().all(|filter| {
            work.ids.iter().any(|id| {
                work.on_battlefield(*id)
                    && filter.matches(
                        *id,
                        work.controller_of(*id),
                        &chars[work.index[id]],
                        Some(source),
                        Some(you),
                    )
            })
        }),
        // "as long as any player controls a black permanent": the filter
        // names no controller.
        StaticCondition::OnBattlefield { filter, at_least } => {
            work.ids
                .iter()
                .filter(|id| {
                    work.on_battlefield(**id)
                        && filter.matches(
                            **id,
                            work.controller_of(**id),
                            &chars[work.index[*id]],
                            Some(source),
                            Some(you),
                        )
                        // "As long as a creature has a -1/-1 counter on
                        // it" (Tenacious Hunter), as for `YouControl`.
                        && filter
                            .status
                            .counter
                            .is_none_or(|q| state.objects[**id].counters_match(q))
                        && is_token_ok(state, filter, **id)
                        && condition_attach_ok(work, chars, filter, **id, you)
                })
                .count()
                >= *at_least as usize
        }
        StaticCondition::YouControlAtMost { filter, n } => {
            work.ids
                .iter()
                .filter(|id| {
                    work.on_battlefield(**id)
                        && filter.matches(
                            **id,
                            work.controller_of(**id),
                            &chars[work.index[*id]],
                            Some(source),
                            Some(you),
                        )
                })
                .count()
                <= *n as usize
        }
        StaticCondition::YouControlNone(filter) => !work.ids.iter().any(|id| {
            work.on_battlefield(*id)
                && filter
                    .tapped
                    .is_none_or(|t| work.state.objects[*id].tapped == t)
                && filter.matches(
                    *id,
                    work.controller_of(*id),
                    &chars[work.index[id]],
                    Some(source),
                    Some(you),
                )
        }),
        // "This creature can't be blocked as long as defending player
        // controls an untapped land" (Hazy Homunculus): the player the
        // source attacks (CR 506.2); while it isn't attacking, there is
        // none and the condition doesn't hold.
        StaticCondition::DefenderControls { filter, at_least } => {
            // "Each creature you control has 'can't be blocked as long as
            // defending player controls an artifact land'" (Tanglewalker):
            // the source need not attack itself; the player one of your
            // attackers attacks (two players: the opponent).
            let Some(d) = state.defending_player_of(source, you).or_else(|| {
                state.combat.as_ref().and_then(|c| {
                    c.attackers
                        .iter()
                        .find(|a| state.objects.get(a.id).is_some_and(|o| o.controller == you))
                        .and_then(|a| state.defending_player_of(a.id, you))
                })
            }) else {
                return false;
            };
            let n = work
                .ids
                .iter()
                .filter(|id| {
                    work.on_battlefield(**id)
                        && work.controller_of(**id) == d
                        && filter
                            .tapped
                            .is_none_or(|t| state.objects[**id].tapped == t)
                        // The filter's "you" is the defending player
                        // ("defending player controls").
                        && filter.matches(
                            **id,
                            d,
                            &chars[work.index[*id]],
                            Some(source),
                            Some(d),
                        )
                })
                .count();
            if *at_least == 0 {
                n == 0
            } else {
                n >= *at_least as usize
            }
        }
        // Judged as attackers are declared, or as a permanent enters; not
        // by a static ability. A static ability has no "they" or
        // triggering object, and doesn't read who is attacking.
        StaticCondition::DefenderPoisoned
        | StaticCondition::OthersInCombat { .. }
        | StaticCondition::MoreCreaturesThanOpponent { .. }
        | StaticCondition::Escaped
        | StaticCondition::NotTheirTurn
        | StaticCondition::ThatLife { .. }
        | StaticCondition::ThatCompared { .. }
        | StaticCondition::ThatFewerLands
        | StaticCondition::ThatIsOpponent
        | StaticCondition::TargetControllerNoOtherCreatures
        | StaticCondition::TriggerHadYourAura
        | StaticCondition::Attacking { .. }
        | StaticCondition::ItEnteredUnderYourControl
        | StaticCondition::HostCombatDamagedCreature
        | StaticCondition::NotBeingDeclaredAttacker
        | StaticCondition::SourceDamagedThatPlayer(_)
        | StaticCondition::TriggerIs(_) => false,
        StaticCondition::AttackedLastTurn => state.attacked_last_turn.contains(&(you, source)),
        // Fixed as the permanent enters (CR 702.33c), so no cache bump.
        StaticCondition::Kicked => state.objects.get(source).is_some_and(|o| o.cast.kicked()),
        StaticCondition::Bargained => state
            .objects
            .get(source)
            .is_some_and(|o| o.cast.bargained()),
        StaticCondition::Saddled => state.saddled.contains(&source),
        StaticCondition::Teamwork => state.objects.get(source).is_some_and(|o| o.cast.teamwork()),
        StaticCondition::Beheld => state.objects.get(source).is_some_and(|o| o.cast.beheld()),
        StaticCondition::OptionalCostPaid => state
            .objects
            .get(source)
            .is_some_and(|o| o.cast.optional_paid()),
        StaticCondition::OffspringPaid => state
            .objects
            .get(source)
            .is_some_and(|o| o.cast.offspring()),
        StaticCondition::ActivatedThisTurn(n) => {
            state
                .activated_once
                .iter()
                .filter(|(id, _)| *id == source)
                .count()
                >= *n as usize
        }
        StaticCondition::EachHandEmpty => state
            .players_in_game()
            .all(|p| state.player(p).hand.is_empty()),
        StaticCondition::LibraryAtMost(n) => state
            .players_in_game()
            .any(|p| state.player(p).library.len() <= *n as usize),
        StaticCondition::HandExactly(n) => state.player(you).hand.len() == *n as usize,
        StaticCondition::CardsInHand { n, at_most } => {
            let h = state.player(you).hand.len();
            if *at_most {
                h <= *n as usize
            } else {
                h >= *n as usize
            }
        }
        StaticCondition::PlayerControlsNone(filter) => !state.players_in_game().all(|p| {
            work.ids.iter().any(|id| {
                work.on_battlefield(*id)
                    && work.controller_of(*id) == p
                    && filter.matches(*id, p, &chars[work.index[id]], Some(source), Some(p))
            })
        }),
        StaticCondition::OpponentControls { filter, at_least } => {
            state.players_in_game().filter(|p| *p != you).any(|p| {
                let n = work
                    .ids
                    .iter()
                    .filter(|id| {
                        work.on_battlefield(**id)
                            && work.controller_of(**id) == p
                            && filter.matches(
                                **id,
                                p,
                                &chars[work.index[*id]],
                                Some(source),
                                Some(p),
                            )
                            && filter
                                .tapped
                                .is_none_or(|t| state.objects[**id].tapped == t)
                            && is_token_ok(state, filter, **id)
                    })
                    .count();
                // "an opponent controls no basic lands": 0 is none.
                if *at_least == 0 {
                    n == 0
                } else {
                    n >= *at_least as usize
                }
            })
        }
        StaticCondition::SourceIs(filter) => work.index.get(&source).is_some_and(|i| {
            filter.matches(
                source,
                work.controller_of(source),
                &chars[*i],
                Some(source),
                Some(you),
            ) && filter
                .tapped
                .is_none_or(|t| state.objects[source].tapped == t)
                // "As long as this creature has a counter on it" (Demon
                // Wall, CR 122.1).
                && filter
                    .status
                    .counter
                    .is_none_or(|q| state.objects[source].counters_match(q))
                // "As long as this creature entered this turn": a new turn
                // bumps `cversion`.
                && (!filter.status.entered_this_turn
                    || state.objects[source].timestamp >= state.turn_started_at)
                && is_token_ok(state, filter, source)
        }),
        StaticCondition::AttachedInCombatWith(filter) => {
            let Some(host) = state.objects[source].attached_to else {
                return false;
            };
            let Some(c) = state.combat.as_ref() else {
                return false;
            };
            c.attackers
                .iter()
                .flat_map(|a| {
                    let theirs: &[ObjId] = if a.id == host { &a.blockers } else { &[] };
                    let attacker = a.blockers.contains(&host).then_some(a.id);
                    theirs.iter().copied().chain(attacker)
                })
                .any(|other| {
                    work.index.get(&other).is_some_and(|i| {
                        filter.matches(
                            other,
                            work.controller_of(other),
                            &chars[*i],
                            Some(source),
                            Some(you),
                        )
                    })
                })
        }
        StaticCondition::AttachedIs(filter) => state.objects[source]
            .attached_to
            .and_then(|host| work.index.get(&host).map(|i| (host, *i)))
            .is_some_and(|(host, i)| {
                work.on_battlefield(host)
                    && filter.matches(
                        host,
                        work.controller_of(host),
                        &chars[i],
                        Some(source),
                        Some(you),
                    )
                    && filter
                        .tapped
                        .is_none_or(|t| state.objects[host].tapped == t)
                    // "if it has a sleep counter on it" (Venarian Gold).
                    && filter
                        .status
                        .counter
                        .is_none_or(|q| state.objects[host].counters_match(q))
                    && is_token_ok(state, filter, host)
                    // "As long as enchanted creature is attacking alone"
                    // (Security Bypass, CR 506.5): declaring attackers
                    // bumps the cache (`combat_bump`).
                    && (!filter.status.attacking_alone
                        || state
                            .combat
                            .as_ref()
                            .is_some_and(|c| c.attackers.len() == 1 && c.attackers[0].id == host))
                    // "As long as enchanted creature has toxic" (CR 702.164).
                    && (!filter.status.toxic
                        || chars[i].abilities.iter().any(|a| {
                            matches!(state.pool.ability(*a), AbilityDef::Toxic(_))
                        }))
            }),
        StaticCondition::SourceOnBattlefield => work.index.get(&source).is_some(),
        StaticCondition::SourceModified => {
            let has = |id: ObjId, sub: crate::card::Subtype| {
                work.index
                    .get(&id)
                    .is_some_and(|i| chars[*i].has_subtype(sub))
            };
            state.modified(
                source,
                |id| has(id, crate::card::Subtype::EQUIPMENT),
                |id| has(id, crate::card::Subtype::AURA),
            )
        }
        StaticCondition::TotalPower(_) | StaticCondition::DifferentPowers(_) => {
            let powers = work.ids.iter().filter_map(|id| {
                let c = &chars[work.index[id]];
                (work.on_battlefield(*id) && work.controller_of(*id) == you && c.is_creature())
                    .then(|| c.power())
            });
            match cond {
                StaticCondition::TotalPower(n) => {
                    powers.map(|p| p.max(0)).sum::<i32>() >= i32::try_from(*n).unwrap_or(i32::MAX)
                }
                StaticCondition::DifferentPowers(n) => {
                    let mut v: Vec<i32> = powers.collect();
                    v.sort_unstable();
                    v.dedup();
                    v.len() >= *n as usize
                }
                _ => unreachable!(),
            }
        }
        StaticCondition::And(a, b) => {
            static_condition_holds(work, a, source) && static_condition_holds(work, b, source)
        }
        StaticCondition::TotalToughness(n) => {
            work.ids
                .iter()
                .filter_map(|id| {
                    let c = &chars[work.index[id]];
                    (work.on_battlefield(*id) && work.controller_of(*id) == you && c.is_creature())
                        .then(|| c.toughness().max(0))
                })
                .sum::<i32>()
                >= i32::try_from(*n).unwrap_or(i32::MAX)
        }
        StaticCondition::OpponentHasMore(what) => {
            let n = |p: crate::ids::PlayerId| -> i64 {
                match what {
                    crate::card::MoreWhat::Creatures => i64::try_from(
                        work.ids
                            .iter()
                            .filter(|id| {
                                work.on_battlefield(**id)
                                    && work.controller_of(**id) == p
                                    && work.chars[work.index[*id]].is_creature()
                            })
                            .count(),
                    )
                    .unwrap_or(i64::MAX),
                    crate::card::MoreWhat::Life => i64::from(state.player(p).life),
                    crate::card::MoreWhat::CardsInHand => {
                        i64::try_from(state.player(p).hand.len()).unwrap_or(i64::MAX)
                    }
                }
            };
            let mine = n(you);
            state.players_in_game().any(|p| p != you && n(p) > mine)
        }
        StaticCondition::OpponentMoreLands => {
            let lands = |p: crate::ids::PlayerId| {
                work.ids
                    .iter()
                    .filter(|id| {
                        work.on_battlefield(**id)
                            && work.controller_of(**id) == p
                            && chars[work.index[*id]].is_land()
                    })
                    .count()
            };
            let mine = lands(you);
            state.players_in_game().any(|p| p != you && lands(p) > mine)
        }
        _ => state.condition_history(cond, you, source),
    }
}

/// `GameState::listed` for the layer system: your attackers, or the
/// permanents that entered under your control, this turn matching the
/// filter, judged with the characteristics worked out so far if they are
/// still on the battlefield (asking `characteristics` here would compute
/// them again), or as they last existed.
fn listed(
    work: &Work<'_>,
    chars: &[Characteristics],
    kind: crate::card::TurnEvent,
    f: &crate::card::ObjFilter,
    you: crate::ids::PlayerId,
    source: ObjId,
) -> u32 {
    let state = work.state;
    let n = if kind == crate::card::TurnEvent::Attacked {
        state
            .attackers_this_turn
            .iter()
            .filter(|id| {
                let (controller, c) = match work.index.get(id) {
                    Some(wi) if work.on_battlefield(**id) => (work.controller_of(**id), chars[*wi]),
                    _ => match state.lki.get(*id) {
                        Some(l) => (l.object.controller, l.characteristics),
                        None => return false,
                    },
                };
                controller == you && f.matches(**id, controller, &c, None, Some(you))
            })
            .count()
    } else {
        state
            .entered_this_turn
            .iter()
            .filter(|&&(controller, id)| {
                let c = match work.get(id) {
                    Some(c) => Some(*c),
                    None if state.objects.get(id).is_some() => None,
                    None => state.lki.get(&id).map(|l| l.characteristics),
                };
                controller == you
                    && c.is_some_and(|c| f.matches(id, controller, &c, Some(source), Some(you)))
            })
            .count()
    };
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Static abilities of battlefield permanents whose ability currently exists
/// become live effects (CR 611.3); already-live ones persist (CR 613.6).
fn gather_statics(work: &Work<'_>, live: &mut Vec<Live>, layer: Layer, masks: Option<&Masks>) {
    // `ids` and `chars` are in step; with no object listed twice (the
    // index then has one entry per id) the working characteristics are
    // read by position rather than looked up.
    let in_step = work.index.len() == work.ids.len();
    let bit = layer.bit();
    if masks.is_some_and(|m| m.iter().all(|m| m & bit == 0)) {
        return;
    }
    for (i, id) in work.ids.iter().enumerate() {
        if masks.is_some_and(|m| m[i] & bit == 0) {
            continue;
        }
        let c = if in_step {
            &work.chars[i]
        } else {
            let Some(c) = work.get(*id) else {
                continue;
            };
            c
        };
        // This runs for every object in every layer of every pass: the
        // pool's per-ability layer bits skip what has no part here.
        if !c
            .abilities
            .iter()
            .any(|a| work.state.pool.static_layers(*a) & bit != 0)
        {
            continue;
        }
        let obj = &work.state.objects[*id];
        // A copy of the (inline, `Copy`) set, not a collected vector.
        let abilities = c.abilities;
        for ability in abilities.iter().copied() {
            if work.state.pool.static_layers(ability) & bit == 0 {
                continue;
            }
            let AbilityDef::Static(sa) = work.state.pool.ability(ability) else {
                continue;
            };
            if let Some(cond) = &sa.condition {
                // Power and toughness are final only after the last
                // layers: an earlier layer's condition on them waits for
                // a second pass.
                let late = layer < Layer::L7aCda && condition_reads_pt(cond);
                if late {
                    work.needs_settled.set(true);
                }
                work.use_settled.set(late);
                let holds = static_condition_holds(work, cond, *id);
                work.use_settled.set(false);
                if !holds {
                    continue;
                }
            }
            let origin = Origin::Static {
                source: *id,
                ability,
            };
            if live.iter().any(|l| l.origin == origin) {
                continue;
            }
            // CR 604.3a: a "power is equal to ..." the object has only by a
            // grant isn't a characteristic-defining ability: it sets base
            // power in layer 7b, timestamped as the later of the object and
            // the grant (CR 613.7a).
            let granted_cda = sa
                .parts
                .iter()
                .any(|p| matches!(p, Modification::CdaPt { .. }))
                && !work
                    .state
                    .base_characteristics(obj)
                    .abilities
                    .contains(&ability);
            // CR 613.2: characteristic-defining abilities apply before
            // other effects in their layer.
            let timestamp = if granted_cda {
                grant_timestamp(live, ability, *id, obj.timestamp)
            } else if sa.parts.iter().all(Modification::is_cda) {
                0
            } else if sa
                .parts
                .iter()
                .any(|p| matches!(p, Modification::CantHaveKeywords(_)))
            {
                // "can't have or gain": after every other ability effect.
                Timestamp::MAX
            } else {
                obj.timestamp
            };
            live.push(Live {
                origin,
                source: Some(*id),
                controller: Some(work.controller_of(*id)),
                timestamp,
                affected: None,
                // "Creatures of the chosen type": the source's choice
                // (CR 607.2a).
                // "Other creatures named ~ get +1/+1": the source's name.
                filter: Some(if sa.affected.enchanted_player {
                    // "Creatures enchanted player controls" (CR 303.4).
                    sa.affected
                        .with_enchanted_player(work.state.attached_player_of(*id))
                } else if sa.affected.chosen {
                    sa.affected.with_chosen(obj.chosen)
                } else if sa.affected.same.is_some() {
                    same_filled(work, &sa.affected, Some(*id)).into_owned()
                } else {
                    sa.affected.clone()
                }),
                // "the chosen color" is the source's (CR 607.2a); with none
                // chosen, that part does nothing.
                parts: exiled_keyword_parts(
                    work,
                    *id,
                    live_parts(obj.chosen, &sa.parts, granted_cda),
                ),
                started: false,
                dead: false,
            });
        }
    }
}

/// Per entry of `Work::ids`, the layers its static abilities have parts in
/// (`CardPool::static_layers`), with its working characteristics as
/// `gather_statics` finds them.
type Masks = SmallVec<[u16; 64]>;

fn static_masks(work: &Work<'_>) -> Masks {
    let in_step = work.index.len() == work.ids.len();
    work.ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let c = if in_step {
                Some(&work.chars[i])
            } else {
                work.get(*id)
            };
            c.map_or(0, |c| {
                c.abilities
                    .iter()
                    .fold(0, |m, a| m | work.state.pool.static_layers(*a))
            })
        })
        .collect()
}

/// "as long as a card exiled with it has flying" (Urborg Scavengers; CR
/// 607.2a): `Modification::ExiledKeywords` as the keywords of the cards the
/// source exiled.
fn exiled_keyword_parts(
    work: &Work<'_>,
    source: ObjId,
    mut parts: SmallVec<[Modification; 2]>,
) -> SmallVec<[Modification; 2]> {
    for p in &mut parts {
        if let Modification::ExiledKeywords(set) = p {
            let had = work.state.exiled_with_keywords(source);
            *p = Modification::AddKeywords(set.difference(set.difference(had)));
        }
    }
    parts
}

/// A static ability's parts as they apply: "the chosen color" or type is
/// the source's `chosen`; with none chosen, that part does nothing. A
/// granted "power is equal to ..." applies in layer 7b (`granted_cda`).
fn live_parts(
    chosen: crate::state::Chosen,
    parts: &[Modification],
    granted_cda: bool,
) -> SmallVec<[Modification; 2]> {
    parts
        .iter()
        .filter_map(|p| match p {
            Modification::ChosenColor => chosen
                .color()
                .map(|c| Modification::SetColors(crate::mana::ColorSet::of([c]))),
            Modification::ProtectionFromChosenParity(a) => match chosen {
                crate::state::Chosen::Parity(odd) => {
                    Some(Modification::AddAbility(a[usize::from(odd)]))
                }
                _ => None,
            },
            Modification::ProtectionFromChosen => chosen.color().map(|c| {
                Modification::AddKeywords(crate::card::KeywordSet::of([
                    crate::card::Keyword::protection_from(c),
                ]))
            }),
            // "Enchanted land is the chosen type."
            Modification::ChosenLandType => match chosen {
                crate::state::Chosen::Subtype(s) => s.basic_color().map(Modification::SetLandType),
                _ => None,
            },
            // "is the chosen type in addition to its other types".
            Modification::AddChosenType => match chosen {
                crate::state::Chosen::Subtype(s) => Some(Modification::AddSubtype(s)),
                _ => None,
            },
            Modification::CdaPt {
                count,
                sets,
                plus_toughness,
                ..
            } if granted_cda => Some(Modification::CdaPt {
                count: count.clone(),
                sets: *sets,
                plus_toughness: *plus_toughness,
                granted: true,
            }),
            p => Some(p.clone()),
        })
        .collect()
}

/// CR 613.7a: a granted static ability's effect is timestamped as the later
/// of its object (`own`) and the effect that granted it to `id`.
fn grant_timestamp(live: &[Live], ability: AbilityId, id: ObjId, own: Timestamp) -> Timestamp {
    live.iter()
        .filter(|l| {
            l.parts.contains(&Modification::AddAbility(ability))
                && l.affected.as_ref().is_some_and(|a| a.contains(&id))
        })
        .map(|l| l.timestamp)
        .fold(own, std::cmp::max)
}

/// CR 613.8: order `here` (already in timestamp order) so that an effect
/// applies after any effect it depends on. Cycles fall back to timestamps
/// (CR 613.8c).
/// Also the effects that depend on another (whose affected sets are found
/// again once those have applied).
fn dependency_order(
    work: &Work<'_>,
    live: &[Live],
    here: &[usize],
    layer: Layer,
) -> (Vec<usize>, Vec<usize>) {
    let n = here.len();
    if n < 2 {
        return (here.to_vec(), Vec::new());
    }
    // deps[a] = set of b such that here[a] depends on here[b].
    let mut deps: Vec<Vec<usize>> = vec![Vec::new(); n];
    for a in 0..n {
        for b in 0..n {
            if a != b && depends(work, live, &live[here[a]], &live[here[b]], layer) {
                deps[a].push(b);
            }
        }
    }
    let waited: Vec<usize> = (0..n)
        .filter(|a| !deps[*a].is_empty())
        .map(|a| here[a])
        .collect();
    // Kahn's algorithm with timestamp (= input order) tiebreak.
    let mut done = vec![false; n];
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let next = (0..n).find(|a| !done[*a] && deps[*a].iter().all(|b| done[*b]));
        match next {
            Some(a) => {
                done[a] = true;
                out.push(here[a]);
            }
            None => {
                // Cycle: take the remaining in timestamp order.
                for a in 0..n {
                    if !done[a] {
                        done[a] = true;
                        out.push(here[a]);
                    }
                }
            }
        }
    }
    (out, waited)
}

/// Whether `a` depends on `b` in `layer` (CR 613.8a): applying `b` would
/// change what `a` applies to or whether `a` exists.
fn depends(work: &Work<'_>, _live: &[Live], a: &Live, b: &Live, layer: Layer) -> bool {
    let b_targets = b.affected.clone().unwrap_or_default();
    let b_parts: Vec<&Modification> = b.parts.iter().filter(|p| p.layer() == layer).collect();
    if b_parts.is_empty() {
        return false;
    }
    // "has all activated abilities of creatures you control" waits for
    // what gives those creatures abilities or takes them away (CR 613.8a:
    // b changes what a does). Two such effects depend on each other and
    // fall back to timestamp order.
    if layer == Layer::L6Ability
        && a.parts.iter().any(|p| {
            matches!(p, Modification::AddActivatedOf(f) | Modification::AddNonmanaActivatedOf(f)
                if matches!(**f, crate::card::CountExpr::Permanents(_)))
        })
        && b_parts.iter().any(|p| {
            matches!(
                p,
                Modification::AddAbility(_)
                    | Modification::AddActivatedOf(_)
                    | Modification::AddNonmanaActivatedOf(_)
                    | Modification::RemoveAllAbilities
                    | Modification::RemoveAllButManaAbilities
            )
        })
    {
        return true;
    }
    // Existence: b removes the ability generating a from a's source. An
    // effect that already applied in an earlier layer keeps existing
    // whatever b does (CR 613.6), so it doesn't depend on b and the two
    // apply in timestamp order: Kaito, Bane of Nightmares is a creature
    // with hexproof on his turn, and a later "loses all abilities" takes
    // the hexproof but leaves him a creature.
    if let (Origin::Static { source, .. }, true, false) = (
        a.origin,
        b_targets.contains(&a.source.unwrap_or_default()),
        a.started,
    ) {
        let removes = b.parts.iter().any(|p| {
            matches!(
                p,
                Modification::RemoveAllAbilities
                    | Modification::RemoveAllButManaAbilities
                    | Modification::SetLandType(_)
            )
        });
        if removes && work.on_battlefield(source) {
            return true;
        }
    }
    // Applies-to: a's filter evaluates differently once b is applied. Only
    // parts that change something a filter can test need checking.
    let Some(filter) = &a.filter else {
        return false;
    };
    let relevant = match layer {
        Layer::L4Type => {
            filter.types != crate::card::TypeSet::default()
                || filter.not_types != crate::card::TypeSet::default()
                || !filter.not_subtypes.is_empty()
                || !filter.subtypes.is_empty()
        }
        Layer::L5Color => filter.colors.is_some(),
        Layer::L6Ability => filter.no_abilities,
        _ => false,
    };
    if !relevant {
        return false;
    }
    let before = work.matching(filter, a.source, a.controller);
    let mut scratch_chars = work.chars.clone();
    for t in &b_targets {
        if let Some(&wi) = work.index.get(t) {
            for part in &b_parts {
                apply_to(&mut scratch_chars[wi], part, work.state, work.ids[wi]);
            }
        }
    }
    let scratch = Work {
        state: work.state,
        ids: work.ids.clone(),
        index: work.index.clone(),
        chars: scratch_chars,
        lost_printed: work.lost_printed.clone(),
        entering: work.entering,
        settled: None,
        use_settled: std::cell::Cell::new(false),
        needs_settled: std::cell::Cell::new(false),
        abilities_changed: false,
    };
    let after = scratch.matching(filter, a.source, a.controller);
    before != after
}

fn apply(work: &mut Work<'_>, wi: usize, part: &Modification) {
    if matches!(part, Modification::SetLandType(_)) {
        work.lost_printed[wi] = true;
    }
    let id = work.ids[wi];
    if let Modification::CdaPt {
        count,
        sets,
        plus_toughness,
        ..
    } = part
    {
        // CR 604.3: evaluated against the characteristics as they are
        // after layer 6 (this is layer 7a), from the source's controller.
        let n = per_count(work, Some(id), None, count);
        let c = &mut work.chars[wi];
        if sets.power() {
            c.power = pt16(n);
        }
        if sets.toughness() {
            c.toughness = pt16(n.saturating_add(*plus_toughness));
        }
        return;
    }
    if matches!(
        part,
        Modification::AddAbility(_)
            | Modification::RemoveAllAbilities
            | Modification::RemoveAllButManaAbilities
    ) {
        work.abilities_changed = true;
    }
    apply_to(&mut work.chars[wi], part, work.state, id);
}

/// A "for each" count for a static ability of `source`.
#[allow(clippy::too_many_lines)] // one arm per count
fn per_count(
    work: &Work<'_>,
    source: Option<ObjId>,
    controller: Option<PlayerId>,
    count: &crate::card::CountExpr,
) -> i32 {
    use crate::card::CountExpr;
    let state = work.state;
    let Some(you) = controller.or_else(|| source.map(|s| work.controller_of(s))) else {
        return 0;
    };
    let n = match count {
        CountExpr::ExiledWith(f) => {
            source.map_or(0, |s| state.count_exiled_with(s, f.as_ref(), you))
        }
        CountExpr::LastChosen
        | CountExpr::ThoseStillExiled
        | CountExpr::Players { .. }
        | CountExpr::MostControlled(_)
        | CountExpr::MostThisWay(_)
        | CountExpr::CreatedStat(_)
        | CountExpr::DifferentManaCosts(_)
        | CountExpr::AttachedToEnchantedPlayer(_)
        | CountExpr::CardsInLibrary => return 0,
        CountExpr::ExiledStat(_) | CountExpr::ExiledColors => {
            return source.map_or(0, |s| {
                i32::try_from(state.exiled_with_count(s, count)).unwrap_or(i32::MAX)
            });
        }
        CountExpr::CardsInExile {
            filter,
            graveyard,
            mana_value: false,
        } => state.owned_in_exile(you, filter.as_ref(), *graveyard, source),
        CountExpr::CardsInExile {
            filter,
            graveyard,
            mana_value: true,
        } => usize::try_from(state.owned_in_exile_mana_value(
            you,
            filter.as_ref(),
            *graveyard,
            source,
        ))
        .unwrap_or(usize::MAX),
        // "for each Aura and Equipment attached to it": judged from the
        // characteristics computed so far ("Aura or Equipment" needs no
        // state, and asking for it here would compute them again).
        CountExpr::Permanents(f) if f.attached_to.is_some() => {
            let host = match f.attached_to {
                Some(crate::card::AttachedTo::Source) => source,
                Some(crate::card::AttachedTo::SourceHost) => {
                    source.and_then(|s| state.objects.get(s)?.attached_to)
                }
                _ => None,
            };
            work.ids
                .iter()
                .filter(|id| {
                    let o = &state.objects[**id];
                    host.is_some()
                        && o.attached_to == host
                        && o.zone == Zone::Battlefield
                        && f.matches(
                            **id,
                            work.controller_of(**id),
                            &work.chars[work.index[*id]],
                            source,
                            Some(you),
                        )
                })
                .count()
        }
        CountExpr::Permanents(f) => work
            .matching(&same_filled(work, f, source), source, Some(you))
            .len(),
        CountExpr::Domain => {
            let mut seen = crate::mana::ColorSet::default();
            for id in &work.ids {
                if work.on_battlefield(*id) && work.controller_of(*id) == you {
                    let c = &work.chars[work.index[id]];
                    if c.is_land() {
                        for s in &c.subtypes {
                            if let Some(col) = s.basic_color() {
                                seen = seen.with(col);
                            }
                        }
                    }
                }
            }
            seen.iter().count()
        }
        // Vivid: "the number of colors among permanents you control"
        // (Squawkroaster's power).
        CountExpr::ColorsAmongPermanents => {
            let mut seen = crate::mana::ColorSet::default();
            for id in &work.ids {
                if work.on_battlefield(*id) && work.controller_of(*id) == you {
                    for col in work.chars[work.index[id]].colors.iter() {
                        seen = seen.with(col);
                    }
                }
            }
            seen.iter().count()
        }
        CountExpr::CardsInGraveyard(f)
        | CountExpr::CardsInAllGraveyards(f)
        | CountExpr::CardsInOpponentsGraveyards(f) => {
            let f = f.as_ref().map(|f| same_filled(work, f, source));
            let all = matches!(count, CountExpr::CardsInAllGraveyards(_));
            let theirs = matches!(count, CountExpr::CardsInOpponentsGraveyards(_));
            // Tokens in a graveyard (gone at the next state-based check,
            // CR 704.5d) are not cards.
            state
                .players
                .iter()
                .enumerate()
                .filter(|(i, _)| all || (usize::from(you.0) == *i) != theirs)
                .flat_map(|(_, p)| p.graveyard.iter())
                .filter(|id| state.objects[**id].kind != crate::state::ObjKind::Token)
                .filter(|id| {
                    f.as_ref().is_none_or(|f| {
                        let o = &state.objects[**id];
                        let c = state.base_characteristics(o);
                        f.matches(**id, o.owner, &c, None, Some(you))
                            // "for each card with cycling in your
                            // graveyard": qualities of the card.
                            && GameState::card_quals_ok(&f.status, state.pool.get(o.def))
                    })
                })
                .count()
        }
        // "for each scream counter on this Aura": a counter put on or
        // removed from a permanent invalidates the characteristics.
        CountExpr::SourceCounters(kind) => source
            .and_then(|s| state.objects.get(s))
            .map_or(0, |o| o.counters(*kind) as usize),
        CountExpr::HostControllerOthers(f) => {
            let Some(host) = source
                .and_then(|s| state.objects.get(s)?.attached_to)
                .filter(|h| state.objects.contains_key(*h))
            else {
                return 0;
            };
            let p = work.controller_of(host);
            work.ids
                .iter()
                .filter(|id| {
                    **id != host
                        && work.on_battlefield(**id)
                        && work.controller_of(**id) == p
                        && f.matches(**id, p, &work.chars[work.index[*id]], source, Some(you))
                })
                .count()
        }
        CountExpr::HostGraveyard(f) => {
            // Unattached, or attached to what has left (an Aura waiting on
            // the state-based check, CR 704.5m): nothing.
            let Some(host) = source
                .and_then(|s| state.objects.get(s)?.attached_to)
                .filter(|h| state.objects.contains_key(*h))
            else {
                return 0;
            };
            let owner = work.controller_of(host);
            let f = f.as_ref().map(|f| same_filled(work, f, source));
            state
                .player(owner)
                .graveyard
                .iter()
                .filter(|id| state.objects[**id].kind != crate::state::ObjKind::Token)
                .filter(|id| {
                    f.as_ref().is_none_or(|f| {
                        let o = &state.objects[**id];
                        let c = state.base_characteristics(o);
                        f.matches(**id, o.owner, &c, None, Some(you))
                            // "for each card with cycling in your
                            // graveyard": qualities of the card.
                            && GameState::card_quals_ok(&f.status, state.pool.get(o.def))
                    })
                })
                .count()
        }
        // "the number of counters on this creature": every kind.
        CountExpr::SourceAllCounters => source
            .and_then(|s| state.objects.get(s))
            .map_or(0, |o| o.counters.iter().map(|(_, n)| *n as usize).sum()),
        CountExpr::Happened(c) => state.turn_count(c, you, source.unwrap_or_default()) as usize,
        CountExpr::OpponentsHandAtMost(n) => state
            .players_in_game()
            .filter(|p| *p != you && state.player(*p).hand.len() <= *n as usize)
            .count(),
        CountExpr::OpponentsMoreCards => {
            let mine = state.player(you).hand.len();
            state
                .players_in_game()
                .filter(|p| *p != you && state.player(*p).hand.len() > mine)
                .count()
        }
        CountExpr::TwoToX => {
            let x = source.map_or(0, |s| state.x_of(s));
            return 1i32 << x.min(30);
        }
        // From the mana costs as the layers have them so far, like
        // `GreatestManaValue`.
        CountExpr::Total(crate::card::Stat::ManaValue, f) => {
            let f = same_filled(work, f, source);
            work.matching(&f, source, Some(you))
                .iter()
                .map(|id| state.mana_value(&state.objects[*id]) as usize)
                .sum()
        }
        CountExpr::CardTypesInGraveyard => state
            .player(you)
            .graveyard
            .iter()
            .map(|id| &state.objects[*id])
            .filter(|o| o.kind != crate::state::ObjKind::Token)
            .fold(crate::card::TypeSet::default(), |acc, o| {
                acc.union(state.pool.get(o.def).types)
            })
            .len() as usize,
        CountExpr::CardTypesInAllGraveyards => state
            .players
            .iter()
            .flat_map(|p| p.graveyard.iter())
            .map(|id| &state.objects[*id])
            .filter(|o| o.kind != crate::state::ObjKind::Token)
            .fold(crate::card::TypeSet::default(), |acc, o| {
                acc.union(state.pool.get(o.def).types)
            })
            .len() as usize,
        CountExpr::Sum(a, b) => {
            return per_count(work, source, controller, a)
                .saturating_add(per_count(work, source, controller, b));
        }
        // Power and toughness may go below 0 (Scourge of the Skyclaves'
        // ruling); `Modification::CdaPt` keeps the sign.
        CountExpr::Minus(a, b) => {
            return per_count(work, source, controller, a)
                .saturating_sub(per_count(work, source, controller, b));
        }
        CountExpr::Const(n) => return i32::try_from(*n).unwrap_or(i32::MAX),
        CountExpr::HighestLife => {
            return state
                .players
                .iter()
                .map(|p| p.life)
                .max()
                .unwrap_or(0)
                .max(0);
        }
        CountExpr::CardsInOpponentsHands => state
            .players
            .iter()
            .enumerate()
            .filter(|(i, _)| usize::from(you.0) != *i)
            .map(|(_, p)| p.hand.len())
            .sum(),
        CountExpr::CardTypesInOpponentsGraveyards => state
            .players
            .iter()
            .enumerate()
            .filter(|(i, _)| usize::from(you.0) != *i)
            .flat_map(|(_, p)| p.graveyard.iter())
            .map(|id| &state.objects[*id])
            .filter(|o| o.kind != crate::state::ObjKind::Token)
            .fold(crate::card::TypeSet::default(), |acc, o| {
                acc.union(state.pool.get(o.def).types)
            })
            .len() as usize,
        CountExpr::Plus(k, inner) => {
            return i32::try_from(*k)
                .unwrap_or(0)
                .saturating_add(per_count(work, source, controller, inner));
        }
        CountExpr::Difference(k, inner) => {
            return i32::try_from(*k)
                .unwrap_or(0)
                .saturating_sub(per_count(work, source, controller, inner))
                .max(0);
        }
        CountExpr::Less(k, inner) => {
            return per_count(work, source, controller, inner)
                .saturating_sub(i32::try_from(*k).unwrap_or(0))
                .max(0);
        }
        CountExpr::Divided { by, up, inner } => {
            let n = u32::try_from(per_count(work, source, controller, inner).max(0)).unwrap_or(0);
            return i32::try_from(CountExpr::divide(n, *by, *up)).unwrap_or(i32::MAX);
        }
        CountExpr::GreatestPowerInGraveyard(f) => {
            return state.greatest_power_in_graveyard(you, f);
        }
        CountExpr::GreatestManaValueInGraveyard(f) => {
            return i32::try_from(state.greatest_mana_value_in_graveyard(you, f.as_ref()))
                .unwrap_or(i32::MAX);
        }
        CountExpr::AtLeast(k, inner) => {
            return i32::try_from(*k)
                .unwrap_or(0)
                .max(per_count(work, source, controller, inner));
        }
        // From the mana costs as the layers have them so far, like
        // `GreatestManaValue`.
        CountExpr::GreatestManaValueOf(f) => {
            let f = same_filled(work, f, source);
            work.matching(&f, source, Some(you))
                .iter()
                .map(|id| state.mana_value(&state.objects[*id]) as usize)
                .max()
                .unwrap_or(0)
        }
        // "the greatest mana value among permanents you control" (Kraven,
        // Proud Predator), devotion (CR 700.5): from the mana costs of
        // the permanents as the layers have them so far (a copy effect,
        // layer 1, gives the copy's cost).
        CountExpr::GreatestManaValue => work
            .ids
            .iter()
            .filter(|id| {
                state.objects[**id].zone == Zone::Battlefield && work.controller_of(**id) == you
            })
            .map(|id| state.mana_value(&state.objects[*id]) as usize)
            .max()
            .unwrap_or(0),
        CountExpr::UnspentMana(c) => state.unspent_mana_of(you, *c) as usize,
        CountExpr::Devotion(colors) => work
            .ids
            .iter()
            .filter(|id| {
                state.objects[**id].zone == Zone::Battlefield && work.controller_of(**id) == you
            })
            .map(|id| state.mana_cost_of(&state.objects[*id]).devotion(*colors) as usize)
            .sum(),
        // From the characteristics worked out so far (colors, types and
        // creature types are set before power and toughness, CR 613.4).
        CountExpr::ColorsAmong(f)
        | CountExpr::CardTypesAmong(f)
        | CountExpr::CreatureTypesAmong(f)
        | CountExpr::PlaneswalkerTypesAmong(f)
        | CountExpr::ColorPairsAmong(f)
        | CountExpr::CountersAmong(_, f)
        | CountExpr::CounterKindsAmong(f)
        | CountExpr::SharingCreatureType(f) => {
            let f = same_filled(work, f, source);
            let group: Vec<(ObjId, Characteristics)> = work
                .matching(&f, source, Some(you))
                .iter()
                .map(|id| (*id, work.chars[work.index[id]]))
                .collect();
            return i32::try_from(state.group_count(count, &group)).unwrap_or(i32::MAX);
        }
        // "the number of differently named lands you control" (Captain
        // Pike, Fullness of Time): names as layer 1 left them (copiable
        // values, CR 613.2), each counted once.
        CountExpr::DifferentlyNamed(f) => {
            let f = same_filled(work, f, source);
            let mut names: SmallVec<[&str; 8]> = SmallVec::new();
            for id in work.matching(&f, source, Some(you)) {
                let c = &work.chars[work.index[&id]];
                let name = c.name.map_or_else(
                    || state.obj_name(&state.objects[id]),
                    |n| state.pool.name_text(n),
                );
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
            names.len()
        }
        CountExpr::MostSameNamed(f) => {
            let f = same_filled(work, f, source);
            let mut names: SmallVec<[(&str, usize); 8]> = SmallVec::new();
            for id in work.matching(&f, source, Some(you)) {
                let c = &work.chars[work.index[&id]];
                let name = c.name.map_or_else(
                    || state.obj_name(&state.objects[id]),
                    |n| state.pool.name_text(n),
                );
                if name.is_empty() {
                    continue;
                }
                match names.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, k)) => *k += 1,
                    None => names.push((name, 1)),
                }
            }
            names.iter().map(|(_, k)| *k).max().unwrap_or(0)
        }
        CountExpr::PermanentTypesInGraveyard => state.permanent_types_in_graveyard(you) as usize,
        CountExpr::UnlockedDoors => state.unlocked_doors(you) as usize,
        CountExpr::Prime(inner) => {
            let n = u32::try_from(per_count(work, source, controller, inner).max(0)).unwrap_or(0);
            return i32::try_from(CountExpr::prime_or_zero(n)).unwrap_or(0);
        }
        // "for each of its creature types, to a maximum of 10": the
        // creature's types as layer 4 left them.
        CountExpr::ItsCreatureTypes(max) => {
            return source.and_then(|s| work.index.get(&s)).map_or(0, |wi| {
                i32::try_from(creature_type_count(&work.chars[*wi]).min(*max)).unwrap_or(0)
            });
        }
        CountExpr::GraveyardsWithAtLeast(n) => state.graveyards_with_at_least(*n) as usize,
        CountExpr::CardsInHand => state.player(you).hand.len(),
        // "for each card in the chosen player's hand" (Nyxathid).
        CountExpr::ChosenHand { .. } => source
            .and_then(|s| state.objects.get(s))
            .and_then(|o| o.chosen.player())
            .map_or(0, |p| state.player(p).hand.len()),
        CountExpr::OpponentMostCards => state
            .players_in_game()
            .filter(|p| *p != you)
            .map(|p| state.player(p).hand.len())
            .max()
            .unwrap_or(0),
        CountExpr::HighestOpponentLife => {
            return state
                .players_in_game()
                .filter(|p| *p != you)
                .map(|p| state.player(p).life)
                .max()
                .unwrap_or(0)
                .max(0);
        }
        CountExpr::GraveyardSymbols(colors) => state
            .player(you)
            .graveyard
            .iter()
            .map(|id| state.mana_cost_of(&state.objects[*id]).devotion(*colors) as usize)
            .sum(),
        CountExpr::OpponentsPoison => state
            .players_in_game()
            .filter(|p| *p != you)
            .fold(0usize, |a, p| a.saturating_add(state.player(p).poison as usize)),
        // "for each of its colors": the colors as layer 5 left them (CR
        // 613.4: colors come before power and toughness).
        CountExpr::ItsColors => {
            return source.and_then(|s| work.index.get(&s)).map_or(0, |wi| {
                i32::try_from(work.chars[*wi].colors.iter().count()).unwrap_or(0)
            });
        }
        CountExpr::ItsManaValue => source
            .and_then(|s| state.objects.get(s))
            .map_or(0, |o| state.mana_value(o) as usize),
        CountExpr::ItsCounters(kind) => source
            .and_then(|s| state.objects.get(s))
            .map_or(0, |o| o.counters(*kind) as usize),
        CountExpr::ItsSymbols(colors) => source
            .and_then(|s| state.objects.get(s))
            .map_or(0, |o| state.mana_cost_of(o).devotion(*colors) as usize),
        // CR 205.3m: the creature types as layer 4 left them.
        CountExpr::SharesTypeWithIt(f) => {
            let Some(s) = source else { return 0 };
            let Some(&si) = work.index.get(&s) else {
                return 0;
            };
            let me = work.chars[si];
            let f = same_filled(work, f, source);
            work.matching(&f, source, Some(you))
                .iter()
                .filter(|id| **id != s && work.chars[work.index[*id]].shares_creature_type(&me))
                .count()
        }
        CountExpr::Life => usize::try_from(state.player(you).life.max(0)).unwrap_or(0),
        // CR 700.8: the largest set of creatures you control filling
        // distinct roles, by the creature types layer 4 left them (as
        // `GameState::count` does for a resolving effect).
        CountExpr::Party(roles) => {
            let mut masks: SmallVec<[(ObjId, u8); 8]> = SmallVec::new();
            for (r, f) in roles.iter().enumerate() {
                for id in work.matching(f, source, Some(you)) {
                    if state.objects[id].controller != you {
                        continue;
                    }
                    match masks.iter_mut().find(|(x, _)| *x == id) {
                        Some((_, m)) => *m |= 1 << r,
                        None => masks.push((id, 1 << r)),
                    }
                }
            }
            let mut reachable: u16 = 1;
            for (_, mask) in masks {
                let mut next = reachable;
                for s in 0..16u16 {
                    if reachable & (1 << s) != 0 {
                        for r in 0..4u16 {
                            if mask & (1 << r) != 0 && s & (1 << r) == 0 {
                                next |= 1 << (s | (1 << r));
                            }
                        }
                    }
                }
                reachable = next;
            }
            (0..16u16)
                .filter(|s| reachable & (1 << s) != 0)
                .map(|s| s.count_ones() as usize)
                .max()
                .unwrap_or(0)
        }
        CountExpr::Speed => usize::from(state.desig.speed(you)),
        CountExpr::Times(k, inner) => {
            return i32::try_from(*k)
                .unwrap_or(0)
                .saturating_mul(per_count(work, source, controller, inner));
        }
        // Resolution-only counts: nothing in a static ability (they would
        // read the characteristics being computed, or a resolving spell's
        // targets). The card language rejects them in a static ability
        // (`CountExpr::in_static`), so none reaches here from a card.
        CountExpr::SourcePower
        | CountExpr::TargetStat { .. }
        | CountExpr::TargetLoyalty(_)
        | CountExpr::TargetCounters(_)
        | CountExpr::ThisWay(..)
        | CountExpr::LifeLostThisWay
        | CountExpr::ChosenNumber
        | CountExpr::ThoseObjects
        | CountExpr::TriggerCounters(_)
        | CountExpr::Votes(_)
        | CountExpr::BlockingIt { .. }
        | CountExpr::TargetManaValue(_)
        | CountExpr::CardManaValue
        | CountExpr::CardStat(_)
        | CountExpr::ExiledCardManaValue
        | CountExpr::GreatestPower(_)
        | CountExpr::Devoured(_)
        | CountExpr::SourceToughness
        | CountExpr::OtherInstantSorceryCast { .. }
        | CountExpr::InstantSorceryCastThisTurn
        | CountExpr::OpponentsAttacked
        | CountExpr::SpentColors
        | CountExpr::Convoked
        | CountExpr::TimesKicked
        | CountExpr::TimesMutated
        | CountExpr::EnergyPaid
        | CountExpr::SpentTreasure
        | CountExpr::SpentCave
        | CountExpr::SpentSnow
        | CountExpr::SpentPairs(_)
        | CountExpr::DevotionChosen
        | CountExpr::SpentTotal
        | CountExpr::ThatSpellSpent
        | CountExpr::ThatSpellKicks
        | CountExpr::ThatSpellSpentColors
        | CountExpr::ThatSpellX
        | CountExpr::ModesChosen
        | CountExpr::TimesResolved
        | CountExpr::ThatSpellSymbols(_)
        | CountExpr::TriggerStat(_)
        | CountExpr::DefendingGraveyard(_)
        | CountExpr::AttachedStat(_)
        | CountExpr::MovedStat { .. }
        | CountExpr::MovedSymbols { .. }
        | CountExpr::RevealedSymbols(_)
        | CountExpr::TargetHand(_)
        | CountExpr::GreatestToughness(_)
        | CountExpr::GreatestPowerOrToughness(_)
        | CountExpr::TargetLibrary(_)
        | CountExpr::ThatSpellColors
        | CountExpr::SourceDamage
        | CountExpr::TriggerAmount
        | CountExpr::TargetColors(_)
        | CountExpr::TargetSpent(_)
        | CountExpr::Their(_)
        | CountExpr::TheirPermanents(_)
        | CountExpr::OpponentsControlling(_)
        | CountExpr::PlayersDidntDiscard { .. }
        | CountExpr::OpponentsControlledThisWay { .. }
        | CountExpr::LibraryTop
        | CountExpr::CardTypesCastThisTurn
        | CountExpr::CardTypesThisWay(_)
        | CountExpr::DifferentPowers(_)
        | CountExpr::HappenedTo { .. }
        | CountExpr::DifferentManaValues { .. }
        | CountExpr::TriggerPtDifference
        | CountExpr::PowerOverBase
        | CountExpr::ChosenPowerDifference
        | CountExpr::CoinsHeads
        | CountExpr::X
        | CountExpr::TargetPlayerCards { .. }
        // Power and toughness are what the layers are computing.
        | CountExpr::Total(..)
        | CountExpr::DamageThisWay { .. }
        | CountExpr::DiscoveredMv
        | CountExpr::CounteredThisWay => 0,
    };
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// A static ability's filter with "named ~" filled in from its source as
/// the layers have it so far (a copy effect, layer 1, gives the copy's
/// name); other filters as they are.
fn same_filled<'f>(
    work: &Work<'_>,
    f: &'f ObjFilter,
    source: Option<ObjId>,
) -> std::borrow::Cow<'f, ObjFilter> {
    if f.same.is_none() {
        return std::borrow::Cow::Borrowed(f);
    }
    // "for each land on the battlefield with the same name as the exiled
    // card": the cards in exile, which no layer changes.
    if f.same
        .is_some_and(|s| matches!(s.of, crate::card::SameOf::Exiled(_)))
    {
        return std::borrow::Cow::Owned(work.state.with_same_of(f, source));
    }
    let c = source.and_then(|s| work.index.get(&s).map(|wi| work.chars[*wi]));
    let def = c.map(|c| c.def).filter(|d| {
        *d != work.state.pool.face_down(false) && *d != work.state.pool.face_down(true)
    });
    std::borrow::Cow::Owned(f.with_same(
        def,
        c.map(|c| c.colors).unwrap_or_default(),
        c.map(|c| c.power),
        c.map(|c| c.types).unwrap_or_default(),
    ))
}

/// The activated abilities `from` names for "has all activated abilities
/// of ..." (`Modification::AddActivatedOf`) from a static ability of
/// `source`: a permanent's as worked out so far in this pass (they may be
/// granted ones), a card's in another zone as printed. Basic land types'
/// mana abilities (CR 305.6) are among them though not listed; abilities
/// that work only from a hand or a graveyard are not.
fn activated_of(
    work: &Work<'_>,
    source: Option<ObjId>,
    controller: Option<PlayerId>,
    from: &crate::card::CountExpr,
) -> SmallVec<[AbilityId; 8]> {
    use crate::card::CountExpr;
    let state = work.state;
    let mut out: SmallVec<[AbilityId; 8]> = SmallVec::new();
    let Some(you) = controller.or_else(|| source.map(|s| work.controller_of(s))) else {
        return out;
    };
    let mut take = |c: &Characteristics, triggered: bool| {
        if c.is_land() {
            for s in &c.subtypes {
                if let Some(color) = s.basic_color() {
                    let a = state.pool.basic_mana(color);
                    if !out.contains(&a) {
                        out.push(a);
                    }
                }
            }
        }
        for a in c.abilities.iter().copied() {
            let activated = match state.pool.ability(a) {
                AbilityDef::Activated(ab) => !ab.from_hand && !ab.from_graveyard && !ab.from_exile,
                AbilityDef::TapForMana(_)
                | AbilityDef::SacForMana(_)
                | AbilityDef::RestrictedMana { .. } => true,
                AbilityDef::Triggered(_) => triggered,
                _ => false,
            };
            if activated && !out.contains(&a) {
                out.push(a);
            }
        }
    };
    // A card in another zone: its printed characteristics; a token there
    // (gone at the next state-based check, CR 704.5d) is not a card.
    let card_ok = |id: &ObjId, f: Option<&ObjFilter>| {
        let o = &state.objects[*id];
        o.kind != crate::state::ObjKind::Token
            && f.is_none_or(|f| {
                let c = state.base_characteristics(o);
                f.matches(*id, o.owner, &c, None, Some(you))
            })
    };
    match from {
        CountExpr::Permanents(f) => {
            for id in work.matching(&same_filled(work, f, source), source, Some(you)) {
                if let Some(c) = work.get(id) {
                    take(c, false);
                }
            }
        }
        CountExpr::CardsInGraveyard(f) | CountExpr::CardsInAllGraveyards(f) => {
            let all = matches!(from, CountExpr::CardsInAllGraveyards(_));
            let f = f.as_ref().map(|f| same_filled(work, f, source));
            for (i, p) in state.players.iter().enumerate() {
                if !all && usize::from(you.0) != i {
                    continue;
                }
                for id in &p.graveyard {
                    if card_ok(id, f.as_deref()) {
                        take(&state.base_characteristics(&state.objects[*id]), false);
                    }
                }
            }
        }
        CountExpr::ExiledWith(f) => {
            if let Some(s) = source {
                for id in state.exiled_with(s) {
                    if card_ok(&id, f.as_ref()) {
                        take(&state.base_characteristics(&state.objects[id]), false);
                    }
                }
            }
        }
        // "the last chosen card" (Koh): its activated and triggered
        // abilities, as printed.
        CountExpr::LastChosen => {
            if let Some(s) = source {
                for l in &state.linked_exiles {
                    if l.source == s
                        && l.chosen
                        && state
                            .objects
                            .get(l.card)
                            .is_some_and(|o| o.zone == Zone::Exile && !o.exiled_face_down())
                    {
                        take(&state.base_characteristics(&state.objects[l.card]), true);
                    }
                }
            }
        }
        // "this creature has all activated abilities of that card": the
        // top card of your library, as printed.
        CountExpr::LibraryTop => {
            if let Some(t) = state.player(you).library.last() {
                take(&state.base_characteristics(&state.objects[*t]), false);
            }
        }
        // The card language compiles no other source.
        _ => {}
    }
    out
}

/// CR 113.2c: an object given the same triggered ability twice has two
/// instances, and each triggers (two Snake Umbras on one creature draw two
/// cards). Other kinds gain nothing from a second copy, and an ability
/// that names its granter is told apart by granter where it triggers.
fn granted_twice(state: &GameState, a: crate::card::AbilityId) -> bool {
    matches!(state.pool.ability(a), crate::card::AbilityDef::Triggered(_))
        && !state.pool.ability_names_granter(a)
}

#[allow(clippy::too_many_lines)] // one arm per modification
fn apply_to(c: &mut Characteristics, part: &Modification, state: &GameState, id: ObjId) {
    match part {
        Modification::AddTypes(t) => c.types = c.types.union(*t),
        Modification::RemoveSubtype(s) => c.subtypes.retain(|x| x != s),
        Modification::BecomeTypes(t) => {
            use crate::card::{CardType, TypeSet};
            let land = c.types.contains(CardType::Land);
            c.types = *t;
            if land {
                c.types = c.types.union(TypeSet::of([CardType::Land]));
            }
            // CR 205.1a, 205.3d: an object that stops being a creature
            // (or kindred) loses its creature types ("It's an enchantment":
            // the Enduring cycle).
            if !t.contains(CardType::Creature) && !t.contains(CardType::Kindred) {
                c.subtypes.retain(|s| !s.is_creature_type());
            }
        }
        // CR 205.1a, 205.3d: an object losing a card type loses the
        // subtypes that go with it ("is a colorless land ... and loses all
        // other card types": a creature loses its creature types, a land
        // made an artifact its land types).
        Modification::SetTypes(t) => {
            use crate::card::CardType;
            c.types = *t;
            if !t.contains(CardType::Creature) && !t.contains(CardType::Kindred) {
                c.subtypes.retain(|s| !s.is_creature_type());
            }
            if !t.contains(CardType::Land) {
                c.subtypes.retain(|s| s.basic_color().is_none());
            }
        }
        // "Purphoros isn't a creature": CR 205.3d as for `SetTypes`.
        Modification::RemoveTypes(t) => {
            use crate::card::{CardType, TypeSet};
            c.types = TypeSet::of(c.types.iter().filter(|x| !t.contains(*x)));
            if !c.types.contains(CardType::Creature) && !c.types.contains(CardType::Kindred) {
                c.subtypes.retain(|s| !s.is_creature_type());
            }
            if !c.types.contains(CardType::Land) {
                c.subtypes.retain(|s| s.basic_color().is_none());
            }
        }
        Modification::AddSupertype(s) => c.supertypes = c.supertypes.with(*s),
        Modification::RemoveSupertype(s) => c.supertypes = c.supertypes.without(*s),
        Modification::SetName(n) => c.name = Some(*n),
        Modification::AddLandType(color) => {
            let s = Subtype::basic(*color);
            if !c.subtypes.contains(&s) {
                c.subtypes.push(s);
            }
        }
        Modification::SetLandType(color) => {
            c.subtypes.retain(|s| s.basic_color().is_none());
            c.subtypes.push(Subtype::basic(*color));
        }
        // A permanent keeps at most six subtypes: a seventh given by an
        // effect is dropped (Mistform Sliver activated over and over).
        Modification::AddSubtype(s) => {
            if !c.subtypes.contains(s) && !c.subtypes.is_full() {
                c.subtypes.push(*s);
            }
        }
        // CR 205.1b: the new creature type replaces the old ones; a
        // changeling's every-type (CR 702.73a, applied earlier in layer 4)
        // goes too.
        Modification::SetCreatureType(s) => {
            c.subtypes.retain(|x| !x.is_creature_type());
            c.subtypes.push(*s);
            c.keywords = c.keywords.difference(crate::card::KeywordSet::of([
                crate::card::Keyword::Changeling,
            ]));
        }
        // "is every creature type": one entry stands for all of them.
        Modification::AllCreatureTypes => {
            c.subtypes.retain(|x| !x.is_creature_type());
            c.subtypes.push(Subtype::ALL_CREATURE_TYPES);
        }
        Modification::NoLandTypes => c.subtypes.retain(|s| !s.is_land_type()),
        Modification::NoCreatureTypes => {
            c.subtypes.retain(|x| !x.is_creature_type());
            c.keywords = c.keywords.difference(crate::card::KeywordSet::of([
                crate::card::Keyword::Changeling,
            ]));
        }
        // Control is not a characteristic; `GameState::sync_control`
        // applies layer 2 to `GameObject::controller`. A P/T-defining
        // ability needs the working characteristics of other objects;
        // `apply` handles it, and a dependency probe never reaches layer
        // 7a (it has no filter-relevant parts). "The chosen color" is
        // resolved against the source as the static ability goes live
        // (`gather_statics`).
        Modification::Control
        | Modification::CdaPt { .. }
        | Modification::ModifyPtPer { .. }
        | Modification::AddActivatedOf(_)
        | Modification::AddNonmanaActivatedOf(_)
        | Modification::ChosenColor
        | Modification::ExiledKeywords(_)
        | Modification::ProtectionFromChosen
        | Modification::ProtectionFromChosenParity(_)
        | Modification::ProtectionFromColorsYouControl
        | Modification::ChosenLandType
        | Modification::AddChosenType
        // Off the battlefield only (`GameState::add_zone_types`).
        | Modification::OffBattlefieldToo => {}
        Modification::AddColors(cs) => c.colors = c.colors.union(*cs),
        Modification::SetColors(cs) | Modification::CdaColors(cs) => c.colors = *cs,
        Modification::AddKeywords(k) => c.keywords = c.keywords.union(*k),
        Modification::AddAbility(a) => {
            if granted_twice(state, *a) || !c.abilities.contains(a) {
                c.abilities.push(*a);
            }
            // A granted protection from a quality (CR 702.16): the keyword
            // `protected_from` checks before looking for it.
            if matches!(
                state.pool.ability(*a),
                crate::card::AbilityDef::Protection(_)
            ) {
                c.keywords = c.keywords.with(crate::card::Keyword::ProtectionFromFilter);
            }
            if matches!(
                state.pool.ability(*a),
                crate::card::AbilityDef::HexproofFrom(_) | crate::card::AbilityDef::Untargetable(_)
            ) {
                c.keywords = c.keywords.with(crate::card::Keyword::HexproofFromFilter);
            }
            if matches!(state.pool.ability(*a), crate::card::AbilityDef::Landwalk(_)) {
                c.keywords = c.keywords.with(crate::card::Keyword::LandwalkFilter);
            }
        }
        Modification::RemoveKeywords(k) | Modification::CantHaveKeywords(k) => {
            c.keywords = c.keywords.difference(*k);
        }
        Modification::RemoveAllAbilities => {
            c.keywords = crate::card::KeywordSet::NONE;
            c.abilities.clear();
        }
        // CR 605.1a-b: activated abilities that add mana with no target
        // (not loyalty abilities), and triggered mana abilities, stay.
        Modification::RemoveAllButManaAbilities => {
            use crate::card::AbilityDef as A;
            c.keywords = crate::card::KeywordSet::NONE;
            c.abilities.retain(|a| match state.pool.ability(*a) {
                A::TapForMana(_)
                | A::ManaTrigger { .. }
                | A::SacForMana(_)
                | A::RestrictedMana { .. } => true,
                A::Activated(x) => x.is_mana_ability(),
                _ => false,
            });
        }
        Modification::SetPt { power, toughness } => {
            let mv = i32::try_from(state.mana_value(&state.objects[id])).unwrap_or(0);
            let v = |p: &PtValue, cur: i32| match p {
                PtValue::Fixed(n) => *n,
                PtValue::ManaValue => mv,
                PtValue::Unchanged => cur,
            };
            c.power = pt16(v(power, c.power()));
            c.toughness = pt16(v(toughness, c.toughness()));
        }
        Modification::ModifyPt { power, toughness } => {
            c.power = pt16(c.power() + power);
            c.toughness = pt16(c.toughness() + toughness);
        }
        Modification::SwitchPt => std::mem::swap(&mut c.power, &mut c.toughness),
    }
    let _ = id;
}

/// CR 613.4c: +1/+1 and -1/-1 counters apply in layer 7c; keyword
/// counters (CR 122.1b) in layer 6.
fn apply_counters(work: &mut Work<'_>, layer: Layer) {
    if layer == Layer::L6Ability {
        for (i, id) in work.ids.iter().enumerate() {
            let o = &work.state.objects[*id];
            if o.zone != Zone::Battlefield {
                continue;
            }
            for (k, n) in &o.counters {
                if *n > 0
                    && let Some(kw) = k.keyword()
                {
                    work.chars[i].keywords = work.chars[i].keywords.with(kw);
                }
            }
            // CR 702.62a: a creature cast by suspend has haste; CR
            // 702.109a: so does a dashed one; CR 702.136a: and one that
            // entered with riot's haste.
            if o.riot_haste()
                || matches!(
                    o.alt,
                    crate::state::AltCast::Suspend
                        | crate::state::AltCast::Dash
                        | crate::state::AltCast::Blitz
                )
            {
                work.chars[i].keywords = work.chars[i].keywords.with(crate::card::Keyword::Haste);
            }
            // CR 701.60c: a suspected creature has menace and "This
            // creature can't block."
            if o.suspected() {
                work.chars[i].keywords = work.chars[i]
                    .keywords
                    .with(crate::card::Keyword::Menace)
                    .with(crate::card::Keyword::CantBlock);
            }
        }
        return;
    }
    if layer != Layer::L7cModifyPt {
        return;
    }
    let mut hone: SmallVec<[(ObjId, u32); 2]> = SmallVec::new();
    for (i, id) in work.ids.iter().enumerate() {
        let o = &work.state.objects[*id];
        if o.zone != Zone::Battlefield {
            continue;
        }
        // CR 613.4c: every power/toughness counter, +1/+1 and -1/-1 and
        // the rarer kinds alike.
        let (mut dp, mut dt) = (0i32, 0i32);
        for (k, n) in &o.counters {
            if let Some((p, t)) = k.pt() {
                let n = i32::try_from(*n).unwrap_or(i32::MAX / 4);
                dp = dp.saturating_add(p.saturating_mul(n));
                dt = dt.saturating_add(t.saturating_mul(n));
            } else if *k == crate::card::CounterKind::Hone
                && let Some(to) = o.attached_to
            {
                hone.push((to, *n));
            }
        }
        if dp == 0 && dt == 0 {
            continue;
        }
        let c = &mut work.chars[i];
        c.power = pt16(c.power() + dp);
        c.toughness = pt16(c.toughness() + dt);
    }
    // Hone counters (Dwalin, Weaponmaster): "Each hone counter on an
    // Equipment grants +1/+0 to equipped creature."
    for (to, n) in hone {
        if let Some(&i) = work.index.get(&to)
            && work.state.objects[to].zone == Zone::Battlefield
        {
            let c = &mut work.chars[i];
            c.power = pt16(c.power() + i32::try_from(n).unwrap_or(i32::MAX / 4));
        }
    }
}

/// A filter's "token" / "nontoken" for a static ability's condition (CR
/// 111.1): whether the object is a token is its own state, not a
/// characteristic.
fn is_token_ok(state: &GameState, filter: &crate::card::ObjFilter, id: ObjId) -> bool {
    filter
        .status
        .token
        .is_none_or(|t| (state.objects[id].kind == crate::state::ObjKind::Token) == t)
}
