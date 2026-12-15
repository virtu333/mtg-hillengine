//! Slot ids for cards a viewer cannot identify.
//!
//! CR 400.2: libraries and hands are hidden zones, and CR 401.2 keeps the order
//! of a library secret even from its owner. The rules state keeps one
//! [`ObjectId`] per card for its whole life (CR 400.7 is modelled by
//! `GameObject::incarnation`, not by a new id), and a viewer projection
//! ([`filter_state_for_viewer`](super::visibility::filter_state_for_viewer))
//! already removes what a hidden card is. Its id is what was left: a card seen in
//! a graveyard, shuffled into a library and drawn reached the hand under the id
//! it had in the graveyard, and a card put back from a hand reached the library
//! under its hand id, so an observer could follow it through every hidden zone.
//!
//! Concealment relabels, by slot, every card of a hidden pile (a library, a
//! hand, a supplementary deck, face-down exile) that the viewer cannot identify.
//! The k-th such card of a pile is written as the same slot id whatever card it
//! is, so the ids of a pile say only how many unidentified cards it holds. Every
//! other mention of a relabelled card's rules id (a turn journal, a trigger's
//! event, a link) is written as [`CONCEALED_REFERENCE`] when the projection is
//! serialized, so nothing ties the card back to where it was seen.
//!
//! Concealment is a transport step. It runs on a finished viewer projection,
//! after everything that reads that projection beside the authoritative state
//! (derived views, the interaction projection), and the projection it leaves is
//! only ever serialized: it is never fed back to the rules. Actions keep naming
//! the cards a player may act on by their rules ids, because concealment never
//! relabels a card the viewer can identify, and it leaves alone a hidden card the
//! viewer's own prompt names (a CR 401.4 arrangement made without looking names
//! its cards by id).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Serialize, Serializer};

use crate::game::derived_views::DerivedViews;
use crate::game::game_object::GameObject;
use crate::game::turn_control::is_authorized_submitter;
use crate::game::visibility::{
    project_card_back_seats, viewer_has_debug_identity_access, viewer_has_private_access_to_player,
    HIDDEN_CARD_NAME,
};
use crate::types::display_only::DisplayOnly;
use crate::types::game_state::GameState;
use crate::types::identifiers::{object_id_wire, CardId, ObjectId};
use crate::types::player::PlayerId;

/// First wire id of the slot range. Rules ids count up from 1
/// (`GameState::next_object_id`) and never come near it, and every slot id stays
/// below 2^53, so a JavaScript client reads each one exactly.
pub const SLOT_ID_BASE: u64 = 1 << 48;

/// What a serialized projection writes in place of a relabelled card's rules id
/// wherever that id is mentioned outside the card's slot. The allocator never
/// hands it out (it starts at 1), and viewer projections already write it for the
/// cards of a prompt they redact.
pub const CONCEALED_REFERENCE: ObjectId = ObjectId(0);

/// The hidden piles concealment relabels. The discriminant is part of each slot
/// id, so the same position in two piles never shares an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum HiddenPile {
    Library = 1,
    Hand = 2,
    Exile = 3,
    AttractionDeck = 4,
    ContraptionDeck = 5,
    PlanarDeck = 6,
    SchemeDeck = 7,
    BossDeck = 8,
}

/// The slot id of the `index`-th relabelled card that `seat` owns in `pile`.
fn slot_id(pile: HiddenPile, seat: PlayerId, index: u32) -> ObjectId {
    ObjectId(SLOT_ID_BASE | ((pile as u64) << 40) | (u64::from(seat.0) << 32) | u64::from(index))
}

/// Whether `id` is a slot id (an id only a concealed projection carries).
pub fn is_slot_id(id: ObjectId) -> bool {
    id.0 >= SLOT_ID_BASE && id.0 < SLOT_ID_BASE << 1
}

/// The relabelling of one concealed projection: each relabelled card's rules id
/// and the slot id it went out under.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Concealment {
    slots: BTreeMap<ObjectId, ObjectId>,
}

impl Concealment {
    /// The slot id a relabelled card went out under, or `None` if `id` was not
    /// relabelled.
    pub fn slot_of(&self, id: ObjectId) -> Option<ObjectId> {
        self.slots.get(&id).copied()
    }

    /// Whether the card with rules id `id` was relabelled.
    pub fn conceals(&self, id: ObjectId) -> bool {
        self.slots.contains_key(&id)
    }

    /// How `id` is written when it is mentioned outside a slot.
    pub fn mention(&self, id: ObjectId) -> ObjectId {
        if self.conceals(id) {
            CONCEALED_REFERENCE
        } else {
            id
        }
    }

    /// The rules ids that were relabelled.
    pub fn concealed_ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.slots.keys().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Runs `f` with every `ObjectId` it serializes written as [`Self::mention`]
    /// gives it.
    pub fn while_serializing<R>(self: &Arc<Self>, f: impl FnOnce() -> R) -> R {
        let concealment = Arc::clone(self);
        object_id_wire::with_rewrite(move |id| concealment.mention(id), f)
    }

    /// Relabels the members of `ids` that this concealment relabelled, for a
    /// presentation list that names cards where they now sit (the cards exiled
    /// with a permanent, say), so it matches the projection's piles.
    pub fn relabel_slots(&self, ids: &mut [ObjectId]) {
        for id in ids {
            if let Some(slot) = self.slot_of(*id) {
                *id = slot;
            }
        }
    }

    /// Relabels the presentation lists of `derived` that name cards where they
    /// sit, for views derived from the projection before it was concealed. A
    /// face-down card exiled with a permanent is shown under that permanent as
    /// its slot (a card back), not by the id it had before it was exiled.
    pub fn relabel_derived(&self, derived: &mut DerivedViews) {
        if self.is_empty() {
            return;
        }
        for exiled in derived.linked_exile_ids.values_mut() {
            self.relabel_slots(exiled);
        }
        for exiled in derived.visible_exile_object_ids.values_mut() {
            self.relabel_slots(exiled);
        }
        if derived
            .stack_library_pile_seats
            .keys()
            .any(|id| self.conceals(*id))
        {
            derived.stack_library_pile_seats =
                std::mem::take(&mut derived.stack_library_pile_seats)
                    .into_iter()
                    .map(|(id, seat)| (self.slot_of(id).unwrap_or(id), seat))
                    .collect();
        }
    }
}

/// Relabels the cards of `projection` its viewer cannot identify (see the module
/// documentation), records the relabelling on the projection so that
/// [`serialize_concealed`] can write every other mention of them, and returns
/// it.
///
/// `authoritative` is the state `projection` was filtered from, and `viewer` the
/// seat it was filtered for (`None` for an unseated observer). The function is
/// idempotent: a projection that is already concealed comes back unchanged.
pub fn conceal_hidden_identities(
    authoritative: &GameState,
    projection: &mut GameState,
    viewer: Option<PlayerId>,
) -> Arc<Concealment> {
    if let Some(existing) = projection.concealment.get() {
        return Arc::clone(existing);
    }
    let keep = identities_kept_by_id(authoritative, projection, viewer);
    let is_unidentified = |id: &ObjectId| {
        !keep.contains(id)
            && projection
                .objects
                .get(id)
                .is_some_and(|object| !object.display_visible_to_viewer)
    };

    let mut slots = BTreeMap::new();
    let mut assign = |pile: HiddenPile, members: &im::Vector<ObjectId>, seat: Option<PlayerId>| {
        let mut next: BTreeMap<PlayerId, u32> = BTreeMap::new();
        for id in members.iter().filter(|id| is_unidentified(id)) {
            let owner = seat.unwrap_or_else(|| projection.objects[id].owner);
            let index = next.entry(owner).or_insert(0);
            slots.insert(*id, slot_id(pile, owner, *index));
            *index += 1;
        }
    };
    for player in &projection.players {
        assign(HiddenPile::Library, &player.library, Some(player.id));
        assign(HiddenPile::Hand, &player.hand, Some(player.id));
        assign(
            HiddenPile::AttractionDeck,
            &player.attraction_deck,
            Some(player.id),
        );
        assign(
            HiddenPile::ContraptionDeck,
            &player.contraption_deck,
            Some(player.id),
        );
    }
    // Shared piles: each relabelled card is numbered among its owner's cards.
    assign(HiddenPile::Exile, &projection.exile, None);
    assign(HiddenPile::PlanarDeck, &projection.planar_deck, None);
    assign(HiddenPile::SchemeDeck, &projection.scheme_deck, None);
    assign(HiddenPile::BossDeck, &projection.boss_deck, None);

    let relabel = |pile: &mut im::Vector<ObjectId>| {
        if pile.iter().any(|id| slots.contains_key(id)) {
            *pile = pile
                .iter()
                .map(|id| slots.get(id).copied().unwrap_or(*id))
                .collect();
        }
    };
    for player in projection.players.iter_mut() {
        // allow-raw-zone: relabels the display ids of a viewer projection's library; no card changes zone (CR 400.2).
        relabel(&mut player.library);
        // allow-raw-zone: relabels the display ids of a viewer projection's hand; no card changes zone (CR 400.2).
        relabel(&mut player.hand);
        relabel(&mut player.attraction_deck);
        relabel(&mut player.contraption_deck);
    }
    // allow-raw-zone: relabels the display ids of a viewer projection's exile; no card changes zone (CR 406.3).
    relabel(&mut projection.exile);
    relabel(&mut projection.planar_deck);
    relabel(&mut projection.scheme_deck);
    relabel(&mut projection.boss_deck);

    for (&id, &slot) in &slots {
        if let Some(object) = projection.objects.remove(&id) {
            projection
                .objects
                .insert(slot, slot_placeholder(slot, &object));
        }
        projection.attribution.remove(&id);
    }
    projection.card_back_seats = DisplayOnly::new(project_card_back_seats(projection));

    let concealment = Arc::new(Concealment { slots });
    projection.concealment = DisplayOnly::new(Some(Arc::clone(&concealment)));
    concealment
}

/// The hidden cards this projection must keep naming by their rules ids:
///
/// - the cards of the viewer's own piles that the viewer's own live prompt
///   names. CR 401.4 lets a library's owner arrange cards they may not look at,
///   and the arrangement prompt names them by id
///   (`WaitingFor::DigRestSplitChoice`); the answer names the same ids. Another
///   player's prompt is not the viewer's, and a card of another player's pile is
///   relabelled whatever a prompt names.
/// - the viewer's own library under debug identity access, whose debug browser
///   picks cards by id (`DerivedViews::debug_library_cards`).
fn identities_kept_by_id(
    authoritative: &GameState,
    projection: &GameState,
    viewer: Option<PlayerId>,
) -> BTreeSet<ObjectId> {
    let Some(viewer) = viewer else {
        return BTreeSet::new();
    };
    let mut keep = BTreeSet::new();
    if is_authorized_submitter(authoritative, viewer) {
        keep.extend(
            object_id_wire::mentioned_ids(&projection.waiting_for)
                .into_iter()
                .filter(|id| {
                    authoritative.objects.get(id).is_some_and(|object| {
                        viewer_has_private_access_to_player(authoritative, viewer, object.owner)
                    })
                }),
        );
    }
    if viewer_has_debug_identity_access(authoritative, viewer) {
        if let Some(player) = projection.players.iter().find(|player| player.id == viewer) {
            keep.extend(player.library.iter().copied());
        }
    }
    keep
}

/// The object a slot id names: the card's pile and owner (its zone and owner,
/// both public, CR 400.2) and that it shows its back, and nothing that differs
/// between two cards of the same pile. A redacted copy of the card would still
/// carry its timestamp and incarnation, which count when it last changed zones.
fn slot_placeholder(slot: ObjectId, concealed: &GameObject) -> GameObject {
    let mut placeholder = GameObject::new(
        slot,
        CardId(0),
        concealed.owner,
        HIDDEN_CARD_NAME.to_string(),
        concealed.zone,
    );
    placeholder.controller = concealed.controller;
    placeholder.face_down = true;
    placeholder.in_attraction_deck = concealed.in_attraction_deck;
    placeholder.in_contraption_deck = concealed.in_contraption_deck;
    placeholder.display_visible_to_viewer = false;
    placeholder.display_known_to_every_seat = false;
    placeholder
}

/// `serialize_with` for a projection on the wire: writes `state` with every
/// mention of a card it relabelled as [`CONCEALED_REFERENCE`]. A state that was
/// not concealed is written unchanged.
pub fn serialize_concealed<S: Serializer>(
    state: &GameState,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match state.concealment.get() {
        Some(concealment) => concealment.while_serializing(|| state.serialize(serializer)),
        None => state.serialize(serializer),
    }
}

/// [`serialize_concealed`] into a JSON value, for a projection embedded in a
/// larger JSON document (a decision-log row, a terminal view).
pub fn concealed_json(state: &GameState) -> serde_json::Result<serde_json::Value> {
    match state.concealment.get() {
        Some(concealment) => concealment.while_serializing(|| serde_json::to_value(state)),
        None => serde_json::to_value(state),
    }
}
