use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CardId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(transparent)]
pub struct ObjectId(pub u64);

/// Serializes as the bare number (the same wire shape `#[serde(transparent)]`
/// gives), passed through the open [`object_id_wire`] scopes on this thread.
/// Outside every scope the number is written unchanged.
impl Serialize for ObjectId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        object_id_wire::apply(*self).0.serialize(serializer)
    }
}

/// Serialization-time scopes over [`ObjectId`].
///
/// CR 400.2: a viewer projection that goes out to a client must not name a card
/// the viewer cannot identify by the id it carries in the rules state, wherever
/// that id is mentioned. Rewriting every mention by hand would mean walking
/// every structure that can hold an id; a scope instead sees each id exactly as
/// serde writes it. Rules state never runs inside a scope: scopes are opened
/// only around writing a projection for one audience (or, in tests, around
/// collecting the ids a value mentions).
pub mod object_id_wire {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;
    use std::rc::Rc;

    use super::ObjectId;

    type Hook = Rc<dyn Fn(ObjectId) -> ObjectId>;

    thread_local! {
        static HOOKS: RefCell<Vec<Hook>> = const { RefCell::new(Vec::new()) };
        static ACTIVE: Cell<usize> = const { Cell::new(0) };
    }

    /// Pops the scope it pushed, also when the closure panics.
    struct ScopeGuard;

    impl Drop for ScopeGuard {
        fn drop(&mut self) {
            HOOKS.with(|hooks| {
                hooks.borrow_mut().pop();
            });
            ACTIVE.with(|active| active.set(active.get().saturating_sub(1)));
        }
    }

    /// The id as the open scopes write it: the innermost scope's rewrite
    /// first, then each enclosing one's. No borrow is held while a rewrite runs.
    pub(super) fn apply(id: ObjectId) -> ObjectId {
        let open = ACTIVE.with(Cell::get);
        if open == 0 {
            return id;
        }
        (0..open).rev().fold(id, |id, depth| {
            match HOOKS.with(|hooks| hooks.borrow().get(depth).cloned()) {
                Some(hook) => hook(id),
                None => id,
            }
        })
    }

    /// Runs `f` with every `ObjectId` it serializes on this thread passed
    /// through `rewrite`. Scopes nest: an inner scope's rewrite applies first,
    /// then this one's.
    pub fn with_rewrite<R>(
        rewrite: impl Fn(ObjectId) -> ObjectId + 'static,
        f: impl FnOnce() -> R,
    ) -> R {
        HOOKS.with(|hooks| hooks.borrow_mut().push(Rc::new(rewrite)));
        ACTIVE.with(|active| active.set(active.get() + 1));
        let _guard = ScopeGuard;
        f()
    }

    /// Runs `f` and returns, with its result, every `ObjectId` it serialized on
    /// this thread, as the scopes `f` opens wrote it (an enclosing scope's
    /// rewrite comes after the collection).
    pub fn collect<R>(f: impl FnOnce() -> R) -> (R, BTreeSet<ObjectId>) {
        let seen = Rc::new(RefCell::new(BTreeSet::new()));
        let sink = Rc::clone(&seen);
        let result = with_rewrite(
            move |id| {
                sink.borrow_mut().insert(id);
                id
            },
            f,
        );
        let ids = seen.borrow().clone();
        (result, ids)
    }

    /// Every `ObjectId` that serializing `value` writes.
    pub fn mentioned_ids<T: serde::Serialize + ?Sized>(value: &T) -> BTreeSet<ObjectId> {
        collect(|| serde_json::to_writer(std::io::sink(), value)).1
    }
}

/// CR 603.2 + CR 603.3b + CR 117.3b: parse-time placeholder for "the specific
/// spell object that will cause this trigger to fire", embedded inside a
/// `TargetFilter::SpecificObject` leaf of a floating (`TargetFilter::None`)
/// replacement's `valid_card` tree by `parse_whenever_you_cast_enters_with_trigger`.
/// `Effect::AddTargetReplacement` resolves it from the resolving carrier's
/// captured `ObjectIncarnationRef`, requiring that exact spell to remain live
/// on the stack. The same pin supplies the concrete selector id and the
/// installed `ReplacementDefinition::triggering_spell`; missing, departed, or
/// mismatched authority installs nothing. CR 400.7: later casts sharing the
/// storage id cannot inherit this rider. Never a real object's id (the
/// allocator starts well below `u64::MAX`), so no dedicated filter variant is
/// needed.
pub const TRIGGERING_SPELL_PLACEHOLDER: ObjectId = ObjectId(u64::MAX);

/// CR 500.8 + CR 500.9 + CR 500.10: monotonic identity of one scheduled extra
/// phase or step, minted when an effect schedules it. Two scheduled units can
/// share an anchor and a phase; this is what tells them apart. `0` is never
/// minted: an entry written without an id (seeded, or saved before ids
/// existed) reads the default and names no minted unit.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ExtraPhaseId(pub u64);

/// CR 500.7 + CR 603.7a: monotonic identity of one granted extra turn, minted
/// when an effect enqueues it. Two queued extra turns can share a player and an
/// anchor; this is what tells them apart. `0` is never minted: an entry written
/// without an id (saved before ids existed) reads the default and names no
/// minted turn.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ExtraTurnId(pub u64);

/// Unique identifier for a set of objects tracked across delayed trigger boundaries.
/// CR 603.7: Delayed triggers reference the specific objects from the originating effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TrackedSetId(pub u64);

/// CR 702.50a: Names one rest-of-game Epic effect by its position in
/// `GameState::epic_effects`, which only grows, so a position is a stable identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EpicEffectId(pub u64);

/// CR 615.5 + CR 614.6: names one runtime continuation of a resolution-installed
/// replacement or prevention shield by its position in
/// `GameState::replacement_continuations`, which only grows, so a position is a
/// stable identity for the rest of the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ReplacementContinuationId(pub u64);

/// CR 603.7: Monotonic identity of one installed delayed triggered ability.
///
/// This is deliberately distinct from its source object: multiple delayed
/// triggers may be created by the same source, and a source can change zones
/// before its trigger fires.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct DelayedTriggerToken(pub u64);

/// CR 603.7: Monotonic identity for one durable delayed-trigger installation.
///
/// This remains separate from [`DelayedTriggerToken`]: the token identifies the
/// installation receipt while this value identifies the specific installed
/// occurrence. Keeping both prevents a legacy record from being rebound to a
/// later trigger merely because its source object is the same.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct DelayedTriggerInstanceId(pub u64);

/// Producer-issued identity for one paid cast offer made while an ability is
/// resolving. It is distinct from the card and delayed-trigger identifiers so
/// two otherwise equivalent offers cannot share cleanup authority.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ResolutionCastOfferId(pub u64);

/// Sentinel `incarnation` bound to a pre-migration `crew_activated_this_turn`
/// record that serialized as a bare `ObjectId` (no incarnation was stored).
///
/// CR 400.7: a pre-migration record cannot prove which incarnation crewed, so it
/// is bound to a value that can never collide with a real current incarnation.
pub const LEGACY_INCARNATION: u64 = u64::MAX;

/// CR 400.7: an object that changes zones becomes a new object. This pair is the
/// exact cross-incarnation identity of one object: the stable storage `ObjectId`
/// plus the monotonic `incarnation` epoch (see `GameObject::incarnation`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(from = "ObjectIncarnationRefCompat")]
pub struct ObjectIncarnationRef {
    pub object_id: ObjectId,
    pub incarnation: u64,
}

impl ObjectIncarnationRef {
    /// Construct a reference from an explicit id + incarnation.
    pub fn of(object_id: ObjectId, incarnation: u64) -> Self {
        Self {
            object_id,
            incarnation,
        }
    }
}

/// Private serde shim mirroring `PhaseStopCompat` (`types/phase.rs`): new writes
/// emit the full `{ object_id, incarnation }` pair; legacy saves stored a bare
/// `ObjectId` number. The two arms are shape-disjoint (map vs. number), so
/// serde's untagged matching selects by shape regardless of declaration order.
#[derive(Deserialize)]
#[serde(untagged)]
enum ObjectIncarnationRefCompat {
    Full {
        object_id: ObjectId,
        incarnation: u64,
    },
    Legacy(ObjectId),
}

impl From<ObjectIncarnationRefCompat> for ObjectIncarnationRef {
    fn from(c: ObjectIncarnationRefCompat) -> Self {
        match c {
            ObjectIncarnationRefCompat::Full {
                object_id,
                incarnation,
            } => Self {
                object_id,
                incarnation,
            },
            // CR 400.7: a pre-migration record cannot prove its incarnation; bind
            // the sentinel so it never matches a current object's reference.
            ObjectIncarnationRefCompat::Legacy(object_id) => Self {
                object_id,
                incarnation: LEGACY_INCARNATION,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_id_and_object_id_are_distinct_types() {
        let card_id = CardId(1);
        let object_id = ObjectId(1);
        // They have the same inner value but are different types.
        // This test verifies they exist as separate newtypes.
        assert_eq!(card_id.0, object_id.0);
        // The following would not compile (different types):
        // let _: CardId = object_id;
    }

    #[test]
    fn card_id_serializes_as_number() {
        let id = CardId(42);
        let json = serde_json::to_value(id).unwrap();
        assert_eq!(json, 42);
    }

    #[test]
    fn object_id_serializes_as_number() {
        let id = ObjectId(99);
        let json = serde_json::to_value(id).unwrap();
        assert_eq!(json, 99);
    }

    #[test]
    fn identifiers_are_hashable() {
        use std::collections::HashSet;
        let mut set = HashSet::new();
        set.insert(CardId(1));
        set.insert(CardId(2));
        set.insert(CardId(1));
        assert_eq!(set.len(), 2);
    }

    // T-serde: a pre-migration `crew_activated_this_turn` entry serialized as a
    // bare `ObjectId` number; it must still load, bound to the sentinel.
    #[test]
    fn object_incarnation_ref_legacy_bare_id_deserializes_to_sentinel() {
        let r: ObjectIncarnationRef = serde_json::from_str("7").unwrap();
        assert_eq!(r, ObjectIncarnationRef::of(ObjectId(7), LEGACY_INCARNATION));
    }

    // T-serde: a new write emits the full `{ object_id, incarnation }` pair and
    // round-trips. Fails if the shape-disjoint compat arms are mis-declared such
    // that the struct form is swallowed by the scalar arm.
    #[test]
    fn object_incarnation_ref_full_pair_roundtrips() {
        let r = ObjectIncarnationRef::of(ObjectId(3), 5);
        let json = serde_json::to_string(&r).unwrap();
        assert!(
            json.contains("incarnation"),
            "new writes emit the full pair"
        );
        let back: ObjectIncarnationRef = serde_json::from_str(&json).unwrap();
        assert_eq!(r, back);
    }

    // T-serde: a whole legacy `HashSet<ObjectId>` (array of bare numbers) loads as
    // a `HashSet<ObjectIncarnationRef>` with every entry bound to the sentinel.
    #[test]
    fn legacy_crew_set_id_array_loads() {
        use std::collections::HashSet;
        let set: HashSet<ObjectIncarnationRef> = serde_json::from_str("[1,2]").unwrap();
        assert!(set.contains(&ObjectIncarnationRef::of(ObjectId(1), LEGACY_INCARNATION)));
        assert!(set.contains(&ObjectIncarnationRef::of(ObjectId(2), LEGACY_INCARNATION)));
    }

    #[test]
    fn object_id_serializes_as_a_bare_number_outside_any_scope() {
        assert_eq!(serde_json::to_string(&ObjectId(57)).unwrap(), "57");
        let keyed: std::collections::BTreeMap<ObjectId, u8> = [(ObjectId(57), 1)].into();
        assert_eq!(serde_json::to_string(&keyed).unwrap(), r#"{"57":1}"#);
        let back: ObjectId = serde_json::from_str("57").unwrap();
        assert_eq!(back, ObjectId(57));
    }

    #[test]
    fn a_rewrite_scope_changes_ids_and_only_ids() {
        #[derive(Serialize)]
        struct Carrier {
            id: ObjectId,
            count: u64,
            keyed: std::collections::BTreeMap<ObjectId, ObjectId>,
        }
        let carrier = Carrier {
            id: ObjectId(7),
            count: 7,
            keyed: [(ObjectId(7), ObjectId(8))].into(),
        };
        let json = object_id_wire::with_rewrite(
            |id| if id == ObjectId(7) { ObjectId(0) } else { id },
            || serde_json::to_string(&carrier).unwrap(),
        );
        assert_eq!(json, r#"{"id":0,"count":7,"keyed":{"0":8}}"#);
        // The scope ended with the closure.
        assert_eq!(serde_json::to_string(&ObjectId(7)).unwrap(), "7");
    }

    #[test]
    fn scopes_apply_from_the_innermost_and_a_panic_closes_its_scope() {
        let json = object_id_wire::with_rewrite(
            |id| ObjectId(id.0 * 10),
            || {
                object_id_wire::with_rewrite(
                    |id| ObjectId(id.0 + 1),
                    || serde_json::to_string(&ObjectId(9)).unwrap(),
                )
            },
        );
        assert_eq!(json, "100", "the inner rewrite runs first, then the outer");
        let (written, seen) = object_id_wire::collect(|| {
            object_id_wire::with_rewrite(
                |id| ObjectId(id.0 + 1),
                || serde_json::to_string(&ObjectId(9)).unwrap(),
            )
        });
        assert_eq!(written, "10");
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), vec![ObjectId(10)]);
        let panicked = std::panic::catch_unwind(|| {
            object_id_wire::with_rewrite(|_| ObjectId(3), || panic!("serializer failed"))
        });
        assert!(panicked.is_err());
        assert_eq!(serde_json::to_string(&ObjectId(9)).unwrap(), "9");
    }

    #[test]
    fn collecting_lists_every_mentioned_id() {
        let mentioned = object_id_wire::mentioned_ids(&(
            ObjectId(4),
            vec![ObjectId(2), ObjectId(4)],
            CardId(99),
            11_u64,
        ));
        assert_eq!(
            mentioned.into_iter().collect::<Vec<_>>(),
            vec![ObjectId(2), ObjectId(4)]
        );
    }
}
