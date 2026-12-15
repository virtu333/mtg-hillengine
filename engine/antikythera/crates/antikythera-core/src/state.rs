//! Game state: players, objects, zones, combat, continuous effects, and
//! derived characteristics. A flat, clonable value (design §4.2).

use std::cell::RefCell;
use std::sync::Arc;

use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use slotmap::SlotMap;
use smallvec::SmallVec;

pub use crate::card::Layer;
use crate::card::{
    AbilityId, AbilitySet, CardDef, CardPool, CardRef, CardType, CounterKind, Keyword, KeywordSet,
    Modification, ObjFilter, PlayerRuleKind, ReplacementAbility, RuleKind, SubtypeSet,
    SupertypeSet, TargetSpec, TypeSet,
};
use crate::decision::{ChoiceId, Decision};
use crate::event::Event;
use crate::ids::{IdMap, ObjId, PlayerId, Timestamp};
use crate::mana::{ColorSet, ManaPool};
use crate::turn::Step;

#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Zone {
    Library,
    Hand,
    Battlefield,
    Graveyard,
    Stack,
    Exile,
    Command,
    /// Not a zone: a phased-out permanent (CR 702.26b), still on the
    /// battlefield by the rules but treated as though it doesn't exist. It
    /// keeps its object id and is kept out of `GameState::battlefield`.
    PhasedOut,
}

impl Zone {
    /// Whether every player may look at the zone's contents (CR 400.2).
    pub const fn is_public(self) -> bool {
        matches!(
            self,
            Zone::Battlefield
                | Zone::Graveyard
                | Zone::Stack
                | Zone::Exile
                | Zone::Command
                | Zone::PhasedOut
        )
    }
}

#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ObjKind {
    Card,
    Token,
    /// An emblem in the command zone (CR 114).
    Emblem,
    /// An ability on the stack (CR 113.2b). Ceases to exist when it leaves
    /// the stack.
    Ability,
}

/// What an ability object on the stack is an instance of.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub struct StackAbility {
    pub ability: AbilityId,
    /// The object the ability came from, by the id it had when it triggered
    /// (possibly no longer on the battlefield; see `GameState::lki`).
    pub source: ObjId,
    /// The source's definition at that time (a copy's copied card), for
    /// naming the ability once the source is gone.
    pub def: CardRef,
    /// The object whose action triggered it, if any.
    pub trigger_obj: Option<ObjId>,
    /// The player whose action triggered it, if any.
    pub trigger_player: Option<PlayerId>,
    /// The amount of the triggering event (damage dealt), for "that much".
    pub trigger_amount: u32,
}

/// A player's untapped mana sources, as `mana_sources` lists them.
pub type ManaSources = smallvec::SmallVec<[(ObjId, crate::mana::Mana); 12]>;

/// A triggered ability that has triggered but is not yet on the stack
/// (CR 603.3).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub struct PendingTrigger {
    pub controller: PlayerId,
    pub ability: StackAbility,
    pub timestamp: Timestamp,
    /// A second object of the triggering event, when the ability refers to
    /// both: "that Aura" of `TriggerSpec::AuraAttachedTo` (Eriette, the
    /// Beguiler), whose triggering object is the enchanted permanent. On
    /// the stack it is kept in `GameState::trigger_others`, off
    /// `GameObject`.
    pub trigger_other: Option<ObjId>,
}

/// A permanent as it was just before a batch of simultaneous zone changes,
/// for leaves-the-battlefield triggers (CR 603.10a).
#[derive(Clone, Debug)]
pub struct Lookback {
    pub id: ObjId,
    pub controller: PlayerId,
    pub tapped: bool,
    pub characteristics: Characteristics,
    pub except: Option<CardRef>,
}

/// A delayed triggered ability (CR 603.7): created by an effect, triggers
/// once at the next matching step or event, then ceases to exist.
#[derive(Copy, Clone, Debug)]
pub struct DelayedTrigger {
    pub controller: PlayerId,
    pub ability: StackAbility,
    /// "When that creature dies this turn": ends at cleanup if it hasn't
    /// triggered (CR 603.7c).
    pub this_turn: bool,
    /// "... for the rest of the game" (paradigm, CR 702.192a): it stays
    /// after it triggers.
    pub forever: bool,
    /// "When this artifact leaves the battlefield this turn, destroy that
    /// creature" (War Barge), "Exile those tokens when Mysterio leaves the
    /// battlefield": it is about another object but its event is the
    /// source leaving the battlefield (`Effect::Delayed::watch_source`).
    pub watch_source: bool,
    /// The turn it was created in: "At the beginning of the end step on
    /// your next turn" (`TriggerSpec::OnNextTurn`) waits for a later turn.
    pub turn: u32,
    /// How long a `this_turn` one lasts past this turn's cleanup step.
    pub until: DelayedUntil,
    /// What the ability that created it chose as it resolved ("Choose a
    /// card name. Whenever a creature with the chosen name deals combat
    /// damage to a player this turn, ...", The Clone Saga): its filters'
    /// "chosen" when the source chose nothing of its own.
    pub chosen: Chosen,
}

/// `DelayedTrigger::turn` of a delayed trigger waiting for the extra turn
/// at index `i` of `GameState::extra_turns` to begin
/// (`TriggerSpec::ThatExtraTurnStep`): bound to that turn's number as it
/// begins.
#[must_use]
pub fn extra_turn_anchor(i: usize) -> u32 {
    u32::MAX - u32::try_from(i).unwrap_or(0)
}

/// How long a delayed trigger that triggers on every matching event lasts
/// (CR 603.7c, 611.2b).
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum DelayedUntil {
    /// "... this turn", "Until end of turn, whenever ...": the cleanup
    /// step ends it.
    #[default]
    ThisTurn,
    /// "Until your next turn, whenever ...": ends as its controller's next
    /// turn begins.
    YourNextTurn,
    /// "Until the end of your next turn, whenever ...": ends with the
    /// cleanup step of its controller's next turn.
    EndOfYourNextTurn,
}

/// Something a spell or ability can target or an effect can act on.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Target {
    Object(ObjId),
    Player(PlayerId),
}

impl Target {
    /// A declined optional target ("up to one target artifact"): it holds
    /// the slot so the later targets keep their places (CR 601.2c). It
    /// names no object (a null key), is never legal, and doesn't count
    /// toward "all its targets are illegal" (CR 608.2b).
    #[must_use]
    pub fn none() -> Self {
        Target::Object(ObjId::default())
    }

    /// Whether this is a declined target's placeholder.
    #[must_use]
    pub fn is_none(self) -> bool {
        use slotmap::Key as _;
        matches!(self, Target::Object(id) if id.is_null())
    }
}

/// `GameObject::marks` bits.
/// Does not untap during its controller's next untap step (bit 8).
pub const OBJ_SKIP_UNTAP: u16 = 256;
pub const OBJ_RENOWNED: u16 = 1;
pub const OBJ_MONSTROUS: u16 = 2;
pub const OBJ_RIOT_HASTE: u16 = 4;
/// The prepared designation (CR 722.3a).
pub const OBJ_PREPARED: u16 = 8;
/// Suspected (CR 701.60): it has menace and "can't block" for as long as
/// it is suspected.
pub const OBJ_SUSPECTED: u16 = 16;
/// Came onto the battlefield since its echo was last dealt with (CR
/// 702.30a): set as it enters, cleared by its echo trigger.
pub const OBJ_ECHO_DUE: u16 = 32;
/// "If it would leave the battlefield, exile it instead of putting it
/// anywhere else" (unearth, CR 702.84a; Whip of Erebos): set by
/// `Effect::ExileOnLeave`, for this object only (CR 400.7).
pub const OBJ_EXILE_ON_LEAVE: u16 = 64;
/// Exiled face down (CR 406.3): only the players in `revealed` (those an
/// effect lets look at it) know the card; to the others it has no
/// characteristics they can see. A zone change makes a new object (CR
/// 400.7), face up.
pub const OBJ_FACE_DOWN_EXILE: u16 = 128;
/// A spell to be exiled and plotted as it resolves instead of going to
/// the graveyard (`Effect::PlotOnResolve`, CR 608.2n, 702.170).
/// What the permanent's controller chose for it was chosen secretly
/// ("Then secretly choose Human, Merfolk, or Goblin.", A Killer Among Us):
/// hidden from the other players (`GameState::determinize` redraws it for
/// them) until it is revealed.
pub const OBJ_SECRET_CHOICE: u16 = 1 << 9;
pub const OBJ_PLOT_ON_RESOLVE: u16 = 1 << 10;
/// A warped card (CR 702.185a): exiled by warp's delayed trigger, for "a
/// warped creature card you own in exile" (Close Encounter). A zone
/// change makes a new object (CR 400.7), not warped.
pub const OBJ_WARPED: u16 = 1 << 11;
/// Harnessed (an Infinity Stone's "Harness ~"): its ∞ ability is active
/// (`Condition::Harnessed`). A zone change makes a new object (CR
/// 400.7), not harnessed.
pub const OBJ_HARNESSED: u16 = 1 << 12;
/// A spell that gained rebound ("Whenever you cast an instant spell from
/// your hand, it gains rebound.", Ojer Pakpatiq; CR 702.88a): cast from
/// the hand, it is exiled as it resolves and may be cast again at its
/// owner's next upkeep.
pub const OBJ_REBOUND: u16 = 1 << 14;
/// A merged permanent (CR 730.2, 702.140c), or a copy of one: it has an
/// entry in `GameState::merged` whose components' abilities it has too
/// (CR 702.140e). A zone change makes a new object (CR 400.7), not
/// merged.
pub const OBJ_MERGED: u16 = 1 << 13;

impl GameObject {
    pub const fn renowned(&self) -> bool {
        self.marks & OBJ_RENOWNED != 0
    }

    pub const fn monstrous(&self) -> bool {
        self.marks & OBJ_MONSTROUS != 0
    }

    pub const fn riot_haste(&self) -> bool {
        self.marks & OBJ_RIOT_HASTE != 0
    }

    pub const fn prepared(&self) -> bool {
        self.marks & OBJ_PREPARED != 0
    }
    pub const fn suspected(&self) -> bool {
        self.marks & OBJ_SUSPECTED != 0
    }
    pub const fn echo_due(&self) -> bool {
        self.marks & OBJ_ECHO_DUE != 0
    }
    pub const fn exile_on_leave(&self) -> bool {
        self.marks & OBJ_EXILE_ON_LEAVE != 0
    }
    /// In exile face down (`OBJ_FACE_DOWN_EXILE`).
    pub fn exiled_face_down(&self) -> bool {
        self.marks & OBJ_FACE_DOWN_EXILE != 0 && self.zone == Zone::Exile
    }
}

/// Every field but `targets` and `counters` is `Copy`; `Clone` (below)
/// copies those two as slices.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // independent facts
pub struct GameObject {
    /// The definition whose copiable values this object has (CR 707.2):
    /// the card itself, or what a copy effect made it a copy of.
    pub def: CardRef,
    /// The physical card (what it is again when it leaves the battlefield,
    /// CR 400.7). Equal to `def` unless a copy effect applies.
    pub card: CardRef,
    /// The definition whose `copy_except` is part of this copy's copiable
    /// values (CR 707.9b).
    pub except: Option<CardRef>,
    /// The chosen mode of a modal spell (CR 700.2) and how it was cast
    /// (kicked, with flashback), packed in one byte.
    pub cast: CastInfo,
    pub kind: ObjKind,
    pub owner: PlayerId,
    pub controller: PlayerId,
    pub zone: Zone,
    pub tapped: bool,
    pub damage: u32,
    /// Dealt damage by a deathtouch source since the last SBA check (CR 704.5h).
    pub deathtouch_damage: bool,
    /// Under its controller's control continuously since their most recent
    /// turn began (CR 302.6).
    pub controlled_since_turn_start: bool,
    /// Per-object marks (`OBJ_RENOWNED`, `OBJ_MONSTROUS`, `OBJ_RIOT_HASTE`,
    /// `OBJ_PREPARED`, `OBJ_SUSPECTED`, `OBJ_ECHO_DUE`): renowned (CR 702.112b), monstrous (CR 701.37b),
    /// riot's haste (CR 702.136a), and prepared (CR 722.3a). Two bytes, so
    /// `GameObject` stays small.
    pub marks: u16,
    /// What its controller chose as it entered ("As this land enters,
    /// choose a color", CR 614.12), for the abilities that refer to it
    /// (CR 607.2a). A new object has none (CR 400.7).
    pub chosen: Chosen,
    /// How the spell was cast, or what an exiled card is waiting for
    /// (madness, foretell, suspend, rebound).
    pub alt: AltCast,
    pub timestamp: Timestamp,
    /// Chosen targets, for a spell on the stack.
    pub targets: SmallVec<[Target; 2]>,
    /// Counters on the object (CR 122).
    pub counters: SmallVec<[(CounterKind, u32); 2]>,
    /// For Auras and Equipment: what this is attached to (CR 301.5, 303.4).
    pub attached_to: Option<ObjId>,
    /// For `ObjKind::Ability` objects.
    pub ability: Option<StackAbility>,
    /// The players (bit `i` for player `i`) who have seen this card while
    /// it is in a hidden zone: it was revealed from a hand ("Target player
    /// reveals their hand", CR 701.20) or revealed as it was put there
    /// ("reveal that card, put it into your hand"). A zone change makes a
    /// new object (CR 400.7) that nobody has seen, so the knowledge lasts
    /// until the card moves; `determinize` keeps a card the viewer has
    /// seen where it is.
    pub revealed: u8,
    /// "Create an X/X ... token, where X is ...": the token's base power
    /// and toughness X, fixed as it was created (CR 111.3); 0 for none
    /// (the definition's 0/0). Part of its copiable values (CR 707.2): a
    /// copy of it is X/X too.
    pub sized: u8,
}

impl GameObject {
    /// For an Aura with "Enchant player" on the battlefield (CR 303.4,
    /// 702.5): the player it is attached to ("enchanted player"), kept in
    /// `targets`, which a permanent doesn't otherwise use. A new object has
    /// none (CR 400.7).
    pub fn attached_player(&self) -> Option<PlayerId> {
        match (self.zone, self.targets.first()) {
            (Zone::Battlefield, Some(Target::Player(p))) => Some(*p),
            _ => None,
        }
    }
}

/// A choice an object remembers (`GameObject::chosen`): small, so the
/// object stays small.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Chosen {
    #[default]
    None,
    Color(crate::mana::Color),
    /// A creature type or basic land type.
    Subtype(crate::card::Subtype),
    /// A resolution's vote (CR 701.38): the votes for each of its two
    /// choices.
    Votes([u8; 2]),
    /// One of a permanent's named options (`ChoiceKind::Named`), by index.
    Option(u8),
    /// A card name ("As this artifact enters, choose a card name", CR
    /// 201.3): the pool's definition of that name (the pool holds one
    /// definition per name), in three bytes (`Chosen::card`) so the
    /// object stays small.
    Card([u8; 3]),
    /// Odd (`true`) or even, for "with mana value of the chosen quality".
    Parity(bool),
    /// A number ("Choose a number between 0 and 10.").
    Number(u8),
    /// A card type ("choose a card type other than creature").
    CardType(crate::card::CardType),
    /// A player ("As this creature enters, choose an opponent.", "choose
    /// a player"): `ChoiceKind::Player`, read by "the chosen player".
    Player(PlayerId),
}

impl Chosen {
    /// A chosen card name (`Chosen::Card`).
    pub fn card(def: crate::card::CardRef) -> Self {
        debug_assert!(def.0 < 1 << 24, "a card pool of over 16M definitions");
        let [a, b, c, _] = def.0.to_le_bytes();
        Chosen::Card([a, b, c])
    }

    /// The card name chosen, as its definition.
    pub const fn card_ref(self) -> Option<crate::card::CardRef> {
        match self {
            Chosen::Card([a, b, c]) => Some(crate::card::CardRef(u32::from_le_bytes([a, b, c, 0]))),
            _ => None,
        }
    }

    pub const fn color(self) -> Option<crate::mana::Color> {
        match self {
            Chosen::Color(c) => Some(c),
            _ => None,
        }
    }

    /// The player chosen ("the chosen player").
    pub const fn player(self) -> Option<PlayerId> {
        match self {
            Chosen::Player(p) => Some(p),
            _ => None,
        }
    }
}

/// Cards waiting to be cast from exile, and foretold ones.
#[derive(Clone, Debug, Default)]
pub struct ExileCasts {
    /// Cards to be cast as the current resolution finishes ("you may cast
    /// it without paying its mana cost"): the caster, the card, how.
    pub pending: Vec<(PlayerId, ObjId, AltCast)>,
    /// Pending cards to be cast transformed, with the face they are cast
    /// as (CR 712.11a: a defeated Siege).
    pub transformed: Vec<(ObjId, CardRef)>,
    /// Cards foretold or plotted this turn (CR 702.143a, 702.170d:
    /// castable on a later turn).
    pub foretold_this_turn: Vec<ObjId>,
    /// Cards exiled by impulse effects that a player may play.
    pub playable: Vec<PlayableExile>,
    /// Whether some `playable` entry ever had a `CastRider`: until one
    /// does, offers don't look for one.
    pub riders: bool,
    /// Spells being cast or on the stack by such a permission, with its
    /// rider, for their payment (`spell_basis`).
    pub rider_spells: Vec<(ObjId, crate::card::CastRider)>,
    /// Cards an effect is casting as it resolves (`pending`) with what its
    /// text adds ("and mana of any type can be spent to cast that spell",
    /// "If that spell would be put into a graveyard, exile it instead"):
    /// the caster, the card, the rider (`Effect::CastFree`). Read like a
    /// permission's rider (`permission_rider`); dropped as the cast
    /// begins.
    pub effect_riders: Vec<(PlayerId, ObjId, crate::card::CastRider)>,
    /// Spells cast from among cards exiled with a permanent whose
    /// permission says "If you cast a spell this way, that creature enters
    /// with a finality counter on it." (`PlayExiledMore::finality`).
    pub finality: Vec<ObjId>,
}

/// `PlayableExile::own_ends` for a warped card exiled this turn: castable
/// from the next turn on (CR 702.185a).
pub const WARP_LATER: u8 = u8::MAX;

/// `PlayableExile::own_ends` with `PlayUntil::ThisTurn`: one of the cards
/// with this mark and the same source and player may be played
/// (`Effect::PlayOneExiledWith`); playing it ends the others'.
pub const ONE_OF: u8 = u8::MAX - 1;

/// An exiled card a player may play (impulse draw), and until when.
#[derive(Copy, Clone, Debug)]
#[allow(clippy::struct_excessive_bools)] // independent printed options
pub struct PlayableExile {
    pub card: ObjId,
    pub player: PlayerId,
    pub until: crate::card::PlayUntil,
    /// "you may play it if you control a Kavu": the pool's static
    /// condition, judged for the player whenever they could play it.
    pub cond: Option<u16>,
    /// For `EndOfYourNextTurn`: how many more of the player's turns must
    /// end before the permission does. `WARP_LATER` with `Forever`: not
    /// until a later turn (CR 702.185a).
    pub own_ends: u8,
    /// "you may cast that card": a spell only, not a land play.
    pub cast_only: bool,
    /// "... without paying its mana cost".
    pub free: bool,
    /// The permanent whose control the permission lasts for
    /// (`PlayUntil::WhileYouControlSource`).
    pub source: ObjId,
    /// "you may cast it from your graveyard as an Adventure": only the
    /// Adventure half (CR 715.3).
    pub adventure: bool,
    /// "..., and mana of any type can be spent to cast that spell".
    pub rider: crate::card::CastRider,
    /// "you may play one of those cards" (Flameskull): playing one of the
    /// cards with this mark, the same source and player ends the others'
    /// permissions (as `ONE_OF`, with any duration).
    pub one_of: bool,
}

/// How a spell was cast (on the stack; `Suspend` stays with the permanent
/// for its haste), or what an exiled card waits for.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum AltCast {
    #[default]
    None,
    /// Cast from its owner's hand (rebound, CR 702.88a).
    Hand,
    /// Cast for its madness cost (CR 702.35).
    Madness,
    /// Cast for its foretell cost (CR 702.143).
    Foretell,
    /// Cast without paying its mana cost (cascade, rebound).
    Free,
    /// Cast without paying its mana cost as the last time counter was
    /// removed; a creature has haste (CR 702.62a).
    Suspend,
    /// Cast from the graveyard with escape (CR 702.138); kept by the
    /// permanent ("escapes with").
    Escape,
    /// Cast from the graveyard for its mayhem cost, the turn it was
    /// discarded.
    Mayhem,
    /// In exile: discarded with madness, waiting for its trigger.
    MadnessExiled,
    /// In exile: foretold, castable on a later turn.
    Foretold,
    /// In exile: plotted (CR 702.170a), castable free as a sorcery on a
    /// later turn.
    Plotted,
    /// In exile: suspended, with time counters.
    Suspended,
    /// In exile: rebounding, castable at its owner's next upkeep.
    Rebounding,
    /// Cast for its dash cost (CR 702.109a); kept by the permanent, which
    /// has haste.
    Dash,
    /// Cast for its warp cost (CR 702.185a); kept by the permanent ("if
    /// that creature was cast for its warp cost").
    Warp,
    /// Cast for its sneak cost (CR 702.190a); kept by the permanent, which
    /// enters tapped and attacking.
    Sneak,
    /// Cast for its impending cost (CR 702.176a); kept by the permanent,
    /// which enters with time counters and isn't a creature while it has
    /// one.
    Impending,
    /// Cast for its web-slinging cost (CR 702.188a); kept by the
    /// permanent ("if it was cast using web-slinging").
    WebSlinging,
    /// Cast from the graveyard for its harmonize cost (CR 702.180a); the
    /// spell is exiled as it leaves the stack (`CastInfo::flashback`).
    Harmonize,
    /// Cast for the alternative cost its own text offers (CR 118.9, "rather
    /// than pay this spell's mana cost").
    AltCost,
    /// Cast for its bestow cost (CR 702.103a): an Aura spell.
    Bestow,
    /// Cast for its mutate cost (CR 702.140a): a mutating creature spell.
    Mutate,
    /// Cast for its overload cost (CR 702.96a): "each" for "target".
    Overload,
    /// Cast for its awaken cost (CR 702.113a).
    Awaken,
    /// Cast transformed from the graveyard for its disturb cost (CR
    /// 702.146a): the spell is the back face.
    Disturb,
    /// Cast for its miracle cost (CR 702.94a), from the hand.
    Miracle,
    /// A permanent cast for its prowl cost (CR 702.76a, the card's
    /// alternative cost): "if its prowl cost was paid".
    Prowl,
    /// A permanent cast for its blitz cost (CR 702.152a, the card's
    /// alternative cost): it has haste and "When this creature dies, draw
    /// a card", and is sacrificed at the beginning of the next end step.
    Blitz,
    /// In exile: airbent (CR 701.65a), castable by its owner for {2}
    /// rather than its mana cost for as long as it remains exiled.
    Airbent,
    /// Cast for {2} rather than its mana cost after it was airbent.
    Airbend,
    /// Cast without paying its mana cost, and exiled instead of put into
    /// its owner's graveyard ("If that spell would be put into your
    /// graveyard, exile it instead", CR 614.1a).
    FreeExile,
    /// Cast from the graveyard with retrace a permanent gives it (CR
    /// 702.81a, 113.6b): its mana cost and a land card discarded.
    Retrace,
    /// Cast from the graveyard with jump-start a permanent gives it (CR
    /// 702.133a, 113.6b): its mana cost and a card discarded; exiled as
    /// it leaves the stack (`CastInfo::flashback`).
    JumpStart,
    /// Cast from the graveyard with beam me up a permanent gives it
    /// (Scotty, Miracle Worker; CR 113.6b): its mana cost and a creature
    /// returned to its owner's hand; exiled as it leaves the stack
    /// (`CastInfo::flashback`).
    BeamMeUp,
    /// Cast from the top of the library paying life equal to its mana
    /// value rather than its mana cost (Bolas's Citadel, Gwenom; CR 118.9,
    /// 119.4): X is 0.
    PayLife,
    /// Cast from exile by an effect "by discarding a card rather than
    /// paying its mana cost" (The Infamous Cruelclaw; CR 118.9): X is 0,
    /// and a card is discarded as a cost.
    DiscardCost,
    /// Cast for an alternative cost a static ability gives the spells its
    /// controller casts (`SpellGrant::alt`, CR 118.9: "You may pay
    /// {W}{U}{B}{R}{G} rather than pay the mana cost for spells you
    /// cast."): X is 0.
    Granted,
    /// Cast from exile "by waterbending {X} rather than paying its mana
    /// cost, where X is its mana value" (Hama, the Bloodbender; CR 118.9,
    /// 701.67a): that much generic mana, which the caster's untapped
    /// artifacts and creatures may each pay {1} of; the spell's X is 0.
    Waterbend,
}

/// The mana spent to cast a spell (CR 601.2h), as much as cards ask
/// about: how much of each color, colorless, and how much came from
/// Treasures.
/// One mana in a player's pool that may be spent only as `restriction`
/// allows (CR 106.6; `GameState::restricted_pool`). A "chosen" filter in
/// the restriction is already filled in from its source.
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct RestrictedMana {
    pub player: PlayerId,
    /// A color or colorless, never `Any` or `Chosen`.
    pub mana: crate::mana::Mana,
    pub restriction: Box<crate::card::ManaRestriction>,
    /// "When you spend this mana to cast ...": what it triggers.
    pub rider: Option<Box<ManaRider>>,
    /// "Until end of turn, you don't lose this mana as steps and phases
    /// end." (Karn, Legacy Reforged; `Effect::KeepMana`): kept until the
    /// cleanup step (CR 500.4).
    pub turn: bool,
}

/// A rider on restricted mana (`Effect::SpendRider`): spent to cast a
/// spell matching `spells`, it triggers `ability` of `source`.
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct ManaRider {
    pub spells: crate::card::ObjFilter,
    pub ability: crate::card::AbilityId,
    pub source: ObjId,
    pub def: crate::card::CardRef,
}

impl GameState {
    /// How much restricted mana of each kind `p` has in their pool.
    pub fn restricted_pool_of(&self, p: PlayerId) -> ManaPool {
        let mut out = ManaPool::default();
        for u in self.restricted_pool.iter().filter(|u| u.player == p) {
            out.add(u.mana);
        }
        out
    }
}

#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default)]
pub struct SpentMana {
    /// Indexed by `Color as usize`.
    pub colored: [u8; 5],
    pub colorless: u8,
    pub treasure: u8,
    /// Mana Caves made (Bat Colony).
    pub cave: u8,
    /// Mana snow permanents made ({S}, CR 107.4h).
    pub snow: u8,
    /// Mana creatures made ("mana from creatures", Inga and Esika).
    pub creature: u8,
    /// The colors of the mana snow permanents made, a bit per `Color as
    /// usize` ("if {S} of any of that spell's colors was spent", Boreal
    /// Outrider).
    pub snow_colors: u8,
}

impl SpentMana {
    /// How much of the spent mana was of this kind.
    pub fn count(&self, kind: crate::card::SpentKind) -> u32 {
        use crate::card::SpentKind;
        match kind {
            SpentKind::Color(c) => u32::from(self.colored[c as usize]),
            SpentKind::Treasure => u32::from(self.treasure),
            SpentKind::Snow => u32::from(self.snow),
            SpentKind::Creature => u32::from(self.creature),
            // Judged with the spell's colors (`condition_for`).
            SpentKind::SnowOfItsColors => u32::from(self.snow_colors != 0),
            SpentKind::Colorless => u32::from(self.colorless),
            SpentKind::SameColor => u32::from(self.colored.iter().copied().max().unwrap_or(0)),
            SpentKind::Colors => self.colors(),
            SpentKind::Total => {
                self.colored.iter().map(|n| u32::from(*n)).sum::<u32>() + u32::from(self.colorless)
            }
        }
    }

    /// The number of colors among the spent mana (converge).
    pub fn colors(&self) -> u32 {
        u32::try_from(self.colored.iter().filter(|n| **n > 0).count()).unwrap_or(0)
    }

    /// Add what a payment took from the pool: `before` less `after`.
    pub fn add_paid(&mut self, before: &crate::mana::ManaPool, after: &crate::mana::ManaPool) {
        for (i, slot) in self.colored.iter_mut().enumerate() {
            let n = before.colored[i].saturating_sub(after.colored[i]);
            *slot = slot.saturating_add(u8::try_from(n).unwrap_or(u8::MAX));
        }
        let n = before.colorless.saturating_sub(after.colorless);
        self.colorless = self
            .colorless
            .saturating_add(u8::try_from(n).unwrap_or(u8::MAX));
    }
}

/// A spell's chosen mode (CR 700.2, the low six bits) and cast flags:
/// kicked (CR 702.33c; kept by the permanent it becomes, for "if it was
/// kicked") and cast with flashback (CR 702.34a; exiled as it leaves the
/// stack). Four bytes; `GameObject` stays within its size bound.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct CastInfo(u32);

impl CastInfo {
    /// Every flag and field, for the test that no two share a bit
    /// (parallel branches have twice picked the same free bit).
    #[cfg(test)]
    const ALL: [u32; 22] = [
        Self::KICKS_MASK,
        Self::OFFSPRING,
        Self::BARGAINED,
        Self::OTHER_COST,
        Self::CONSPIRED,
        Self::COPY,
        Self::INSTANT_TIMING,
        Self::AS_CAST,
        Self::CASUALTY,
        Self::TEAMWORK,
        Self::OPTIONAL_PAID,
        Self::REPLICATE_MASK,
        Self::BEHELD,
        Self::KICKED,
        Self::FLASHBACK,
        Self::ADVENTURE,
        Self::BUYBACK,
        Self::EVOKED,
        Self::MODE,
        Self::MODE_HIGH,
        Self::MODE_TOP,
        Self::CAST_MASK,
    ];

    /// Cast with its offspring cost paid (CR 702.175a); kept by the
    /// permanent, for its trigger.
    const OFFSPRING: u32 = 0x100;
    /// Bargained (CR 702.166b); kept by the permanent ("if it was
    /// bargained").
    const BARGAINED: u32 = 0x200;
    /// Cast paying the second of its two additional costs ("sacrifice a
    /// creature or pay {3}", CR 601.2b).
    const OTHER_COST: u32 = 0x8000;
    /// Conspired (CR 702.78a): two creatures are tapped with its costs,
    /// and it is copied.
    const CONSPIRED: u32 = 0x2000;
    /// A copy of a spell (CR 707.10): not cast, and ceases to exist as it
    /// leaves the stack (CR 704.5e).
    const COPY: u32 = 0x4000;
    /// Cast any time a sorcery couldn't have been (CR 307.1), by a card
    /// whose permanent is then sacrificed at the next cleanup step (Spider
    /// Climb).
    const INSTANT_TIMING: u32 = 0x1_0000;
    /// The definition's `cast_snapshot` condition held as it was cast.
    const AS_CAST: u32 = 0x2_0000;
    /// Its casualty cost paid (CR 702.153a): a creature sacrificed with
    /// its costs, and it is copied.
    const CASUALTY: u32 = 0x4_0000;
    /// Cast using teamwork: creatures with enough total power tapped with
    /// its costs (an optional additional cost, CR 601.2b).
    const TEAMWORK: u32 = 0x8_0000;
    /// Its optional additional cost (`CardDef::optional_cost`) paid; kept
    /// by the permanent ("if evidence was collected").
    const OPTIONAL_PAID: u32 = 0x1000_0000;
    /// How many times its replicate cost was paid (CR 702.56a), up to 15.
    const REPLICATE_MASK: u32 = 0xF0_0000;
    const REPLICATE_SHIFT: u32 = 20;
    /// Its behold cost was paid ("If a Dragon was beheld", CR 701.69).
    const BEHELD: u32 = 0x2000_0000;
    /// How many times its multikicker cost was paid (CR 702.33c), up to
    /// 15; kept by the permanent ("for each time it was kicked").
    const KICKS_MASK: u32 = 0x0F00_0000;
    const KICKS_SHIFT: u32 = 24;
    const KICKED: u32 = 0x40;
    const FLASHBACK: u32 = 0x80;
    /// Cast as an adventure (CR 715.3) on the stack; "on an adventure" in
    /// exile.
    const ADVENTURE: u32 = 0x20;
    /// Cast with its buyback cost paid (CR 702.27): to its owner's hand as
    /// it resolves.
    const BUYBACK: u32 = 0x10;
    /// Cast for its evoke cost (CR 702.74); kept by the permanent.
    const EVOKED: u32 = 0x08;
    const MODE: u32 = 0x07;
    /// The mode's fourth bit (modes 8 to 15: pawprint combinations, CR
    /// 700.2i).
    const MODE_HIGH: u32 = 0x4000_0000;
    /// The mode's fifth bit (modes 16 to 31: "choose one or more" with
    /// five modes, Casualties of War).
    const MODE_TOP: u32 = 0x8000_0000;
    /// Cast at all, and from where (CR 601.2a); kept by the permanent ("if
    /// you cast it from your hand").
    const CAST_MASK: u32 = 0x1C00;
    const CAST_HAND: u32 = 0x0400;
    const CAST_GRAVEYARD: u32 = 0x0800;
    const CAST_ELSEWHERE: u32 = 0x1000;
    /// Not cast: a permanent put onto the battlefield from a graveyard, or
    /// from exile ("if it entered from a graveyard", CR 603.6a). Two of
    /// `CAST_MASK`'s unused combinations, so no bit of their own.
    const ENTERED_GRAVEYARD: u32 = Self::CAST_HAND | Self::CAST_GRAVEYARD;
    const ENTERED_EXILE: u32 = Self::CAST_HAND | Self::CAST_ELSEWHERE;
    /// Cast from a library (the top card: "you may cast spells from the
    /// top of your library"), another unused combination.
    const CAST_LIBRARY: u32 = Self::CAST_GRAVEYARD | Self::CAST_ELSEWHERE;
    /// A card put into a graveyard from the battlefield ("that was put
    /// there from the battlefield this turn"), the last unused
    /// combination: what the card in the graveyard remembers (CR 400.7).
    const FROM_BATTLEFIELD: u32 = Self::CAST_MASK;

    /// The zone the spell was cast from, `None` if it wasn't cast (a copy,
    /// a permanent put onto the battlefield); zones other than the hand,
    /// a graveyard and a library read as `Zone::Exile`.
    pub const fn cast_from(self) -> Option<Zone> {
        match self.0 & Self::CAST_MASK {
            Self::CAST_HAND => Some(Zone::Hand),
            Self::CAST_GRAVEYARD => Some(Zone::Graveyard),
            Self::CAST_LIBRARY => Some(Zone::Library),
            Self::CAST_ELSEWHERE => Some(Zone::Exile),
            _ => None,
        }
    }

    /// The zone a permanent was put onto the battlefield from without
    /// being cast: a graveyard or exile (`None` otherwise, and for one
    /// that was cast; CR 400.7, a new object remembers only this).
    pub const fn entered_from(self) -> Option<Zone> {
        match self.0 & Self::CAST_MASK {
            Self::ENTERED_GRAVEYARD => Some(Zone::Graveyard),
            Self::ENTERED_EXILE => Some(Zone::Exile),
            _ => None,
        }
    }

    /// Whether a card in a graveyard was put there from the battlefield.
    pub const fn from_battlefield(self) -> bool {
        self.0 & Self::CAST_MASK == Self::FROM_BATTLEFIELD
    }

    /// A permanent entering from `zone` without being cast: graveyard and
    /// exile are remembered, other zones nothing; a card put into a
    /// graveyard from the battlefield remembers that.
    pub fn set_entered_from(&mut self, zone: Zone) {
        let bits = match zone {
            Zone::Graveyard => Self::ENTERED_GRAVEYARD,
            Zone::Exile => Self::ENTERED_EXILE,
            Zone::Battlefield => Self::FROM_BATTLEFIELD,
            _ => 0,
        };
        self.0 = (self.0 & !Self::CAST_MASK) | bits;
    }

    pub fn set_cast_from(&mut self, zone: Zone) {
        let bit = match zone {
            Zone::Hand => Self::CAST_HAND,
            Zone::Graveyard => Self::CAST_GRAVEYARD,
            Zone::Library => Self::CAST_LIBRARY,
            _ => Self::CAST_ELSEWHERE,
        };
        self.0 = (self.0 & !Self::CAST_MASK) | bit;
    }

    pub const fn as_cast(self) -> bool {
        self.0 & Self::AS_CAST != 0
    }

    pub fn set_as_cast(&mut self) {
        self.0 |= Self::AS_CAST;
    }

    pub const fn instant_timing(self) -> bool {
        self.0 & Self::INSTANT_TIMING != 0
    }

    pub fn set_instant_timing(&mut self) {
        self.0 |= Self::INSTANT_TIMING;
    }

    pub const fn offspring(self) -> bool {
        self.0 & Self::OFFSPRING != 0
    }

    pub fn set_offspring(&mut self, on: bool) {
        self.0 = if on {
            self.0 | Self::OFFSPRING
        } else {
            self.0 & !Self::OFFSPRING
        };
    }

    pub const fn other_cost(self) -> bool {
        self.0 & Self::OTHER_COST != 0
    }

    pub fn set_other_cost(&mut self, on: bool) {
        self.0 = if on {
            self.0 | Self::OTHER_COST
        } else {
            self.0 & !Self::OTHER_COST
        };
    }

    pub const fn bargained(self) -> bool {
        self.0 & Self::BARGAINED != 0
    }

    pub fn set_bargained(&mut self, on: bool) {
        self.0 = if on {
            self.0 | Self::BARGAINED
        } else {
            self.0 & !Self::BARGAINED
        };
    }

    pub const fn optional_paid(self) -> bool {
        self.0 & Self::OPTIONAL_PAID != 0
    }

    pub fn set_optional_paid(&mut self, on: bool) {
        self.0 = if on {
            self.0 | Self::OPTIONAL_PAID
        } else {
            self.0 & !Self::OPTIONAL_PAID
        };
    }

    pub const fn teamwork(self) -> bool {
        self.0 & Self::TEAMWORK != 0
    }

    pub fn set_teamwork(&mut self, on: bool) {
        self.0 = if on {
            self.0 | Self::TEAMWORK
        } else {
            self.0 & !Self::TEAMWORK
        };
    }

    /// How many times its replicate cost was paid (CR 702.56a).
    pub const fn replicated(self) -> u32 {
        (self.0 & Self::REPLICATE_MASK) >> Self::REPLICATE_SHIFT
    }

    pub fn set_replicated(&mut self, n: u32) {
        self.0 = (self.0 & !Self::REPLICATE_MASK)
            | ((n.min(15) << Self::REPLICATE_SHIFT) & Self::REPLICATE_MASK);
    }

    /// How many times it was kicked with its multikicker (CR 702.33d).
    pub const fn kicks(self) -> u32 {
        (self.0 & Self::KICKS_MASK) >> Self::KICKS_SHIFT
    }

    /// "the number of times it was kicked" (CR 702.33e): the multikicker
    /// count, or with two kickers (`two`, CR 702.33f) how many of them
    /// were paid; a single kicker counts once.
    pub const fn times_kicked(self, two: bool) -> u32 {
        if two {
            self.kicks().count_ones()
        } else if self.kicks() == 0 && self.kicked() {
            1
        } else {
            self.kicks()
        }
    }

    /// Kicked `n` times with its multikicker; kicked at all if `n > 0`
    /// (CR 702.33d).
    pub fn set_kicks(&mut self, n: u32) {
        self.0 =
            (self.0 & !Self::KICKS_MASK) | ((n.min(15) << Self::KICKS_SHIFT) & Self::KICKS_MASK);
        self.set_kicked(n > 0);
    }

    pub const fn casualty(self) -> bool {
        self.0 & Self::CASUALTY != 0
    }

    pub fn set_casualty(&mut self, on: bool) {
        self.0 = if on {
            self.0 | Self::CASUALTY
        } else {
            self.0 & !Self::CASUALTY
        };
    }

    pub const fn conspired(self) -> bool {
        self.0 & Self::CONSPIRED != 0
    }

    pub fn set_conspired(&mut self, on: bool) {
        self.0 = if on {
            self.0 | Self::CONSPIRED
        } else {
            self.0 & !Self::CONSPIRED
        };
    }

    pub const fn copy(self) -> bool {
        self.0 & Self::COPY != 0
    }

    /// The cast info of a copy of a spell with this one (CR 707.10: the
    /// choices made casting it, but not cast).
    #[must_use]
    pub const fn copied(self) -> CastInfo {
        // (Also marks a copy of a card cast from exile, cipher's.)
        CastInfo((self.0 & !(Self::CAST_MASK | Self::CONSPIRED)) | Self::COPY)
    }

    pub const fn evoked(self) -> bool {
        self.0 & Self::EVOKED != 0
    }

    pub fn set_evoked(&mut self, on: bool) {
        self.0 = if on {
            self.0 | Self::EVOKED
        } else {
            self.0 & !Self::EVOKED
        };
    }

    pub const fn bought_back(self) -> bool {
        self.0 & Self::BUYBACK != 0
    }

    pub fn set_bought_back(&mut self, on: bool) {
        self.0 = if on {
            self.0 | Self::BUYBACK
        } else {
            self.0 & !Self::BUYBACK
        };
    }

    pub const fn mode(self) -> u8 {
        let high = if self.0 & Self::MODE_HIGH != 0 { 8 } else { 0 };
        let top = if self.0 & Self::MODE_TOP != 0 { 16 } else { 0 };
        (self.0 & Self::MODE) as u8 | high | top
    }

    /// The chosen mode, 0 to 31.
    pub fn set_mode(&mut self, mode: u8) {
        debug_assert!(mode < 32, "at most thirty-two modes");
        let high = if mode & 8 != 0 { Self::MODE_HIGH } else { 0 };
        let top = if mode & 16 != 0 { Self::MODE_TOP } else { 0 };
        self.0 = (self.0 & !(Self::MODE | Self::MODE_HIGH | Self::MODE_TOP))
            | (u32::from(mode) & Self::MODE)
            | high
            | top;
    }

    pub const fn beheld(self) -> bool {
        self.0 & Self::BEHELD != 0
    }

    pub fn set_beheld(&mut self) {
        self.0 |= Self::BEHELD;
    }

    pub const fn kicked(self) -> bool {
        self.0 & Self::KICKED != 0
    }

    pub fn set_kicked(&mut self, kicked: bool) {
        self.0 = if kicked {
            self.0 | Self::KICKED
        } else {
            self.0 & !Self::KICKED
        };
    }

    pub const fn adventure(self) -> bool {
        self.0 & Self::ADVENTURE != 0
    }

    pub fn set_adventure(&mut self, adventure: bool) {
        self.0 = if adventure {
            self.0 | Self::ADVENTURE
        } else {
            self.0 & !Self::ADVENTURE
        };
    }

    pub const fn flashback(self) -> bool {
        self.0 & Self::FLASHBACK != 0
    }

    pub fn set_flashback(&mut self, flashback: bool) {
        self.0 = if flashback {
            self.0 | Self::FLASHBACK
        } else {
            self.0 & !Self::FLASHBACK
        };
    }

    /// What a permanent keeps of its spell's cast info (CR 702.33c).
    #[must_use]
    pub const fn kept_by_permanent(self) -> CastInfo {
        CastInfo(
            self.0
                & (Self::KICKED
                    | Self::KICKS_MASK
                    | Self::EVOKED
                    | Self::OFFSPRING
                    | Self::BARGAINED
                    | Self::OPTIONAL_PAID
                    | Self::BEHELD
                    // "When this Aura enters, if you cast it during your
                    // main phase" (Sentinel's Mark).
                    | Self::AS_CAST
                    | Self::CAST_MASK),
        )
    }
}

/// A state snapshot (before an action that may ask a question midway)
/// clones every object; the derived `Clone` cloned the two small vectors
/// element by element, out of line, at 180 instructions an object.
impl Clone for GameObject {
    #[inline]
    fn clone(&self) -> Self {
        // Most objects (a library's cards) have neither targets nor
        // counters: `from_slice` copies even an empty slice with a call
        // to `memcpy`.
        GameObject {
            targets: if self.targets.is_empty() {
                SmallVec::new()
            } else {
                SmallVec::from_slice(&self.targets)
            },
            counters: if self.counters.is_empty() {
                SmallVec::new()
            } else {
                SmallVec::from_slice(&self.counters)
            },
            ..*self
        }
    }
}

impl GameObject {
    /// Whether a copy effect applies (CR 707).
    pub fn is_copy(&self) -> bool {
        self.def != self.card || self.except.is_some()
    }

    pub fn counters(&self, kind: CounterKind) -> u32 {
        if kind == CounterKind::Any {
            return self.counters.iter().map(|(_, n)| *n).sum();
        }
        self.counters
            .iter()
            .find(|(k, _)| *k == kind)
            .map_or(0, |(_, n)| *n)
    }

    pub fn add_counters(&mut self, kind: CounterKind, n: u32) {
        if let Some(slot) = self.counters.iter_mut().find(|(k, _)| *k == kind) {
            slot.1 += n;
        } else {
            self.counters.push((kind, n));
        }
    }

    /// Whether its counters satisfy "with a +1/+1 counter on it", "with
    /// three or more level counters on it" (CR 122.1).
    pub fn counters_match(&self, q: crate::card::CounterQual) -> bool {
        match q {
            crate::card::CounterQual::Any => self.counters.iter().any(|(_, n)| *n > 0),
            crate::card::CounterQual::Kind(k) => self.counters(k) > 0,
            crate::card::CounterQual::AtLeast(k, n) => self.counters(k) >= n,
            crate::card::CounterQual::NoCounters => self.counters.iter().all(|(_, n)| *n == 0),
            crate::card::CounterQual::Without(k) => self.counters(k) == 0,
        }
    }

    pub fn remove_counters(&mut self, kind: CounterKind, n: u32) {
        if let Some(i) = self.counters.iter().position(|(k, _)| *k == kind) {
            self.counters[i].1 = self.counters[i].1.saturating_sub(n);
            if self.counters[i].1 == 0 {
                self.counters.remove(i);
            }
        }
    }
}

#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum LossReason {
    LifeZeroOrLess,
    DrewFromEmptyLibrary,
    /// Ten or more poison counters (CR 704.5c).
    Poison,
    Conceded,
    /// An effect made an opponent win the game (CR 104.2b).
    OpponentWon,
    /// An effect said the player loses the game (CR 104.3e).
    Effect,
}

#[derive(Clone, Debug)]
pub struct PlayerState {
    pub life: i32,
    /// The player's cards outside the game (CR 400.11a: the sideboard),
    /// as definitions: an effect that brings one in makes it an object
    /// (`Effect::FromOutside`).
    pub sideboard: Vec<crate::card::CardRef>,
    /// With a card in the game that lets cards be played from outside the
    /// game (`CardPool::outside_play`, The Holodeck), the sideboard's
    /// cards as objects, index for index: each in `Zone::Command` and in
    /// no zone list, so the usual offers and payments can judge it. Empty
    /// otherwise.
    pub outside: Vec<ObjId>,
    /// Index 0 is the bottom; the last element is the top.
    pub library: Vec<ObjId>,
    pub hand: Vec<ObjId>,
    pub graveyard: Vec<ObjId>,
    pub exile: Vec<ObjId>,
    pub mana_pool: ManaPool,
    pub lands_played_this_turn: u32,
    /// Turns of the game the player has begun ("your first, second, or
    /// third turn of the game"): counted as each of their turns begins.
    pub turns_begun: u32,
    /// The player has begun an extra turn this game (CR 500.7; "if you
    /// haven't begun an extra turn this game", H.M.S. Bounty).
    pub began_extra_turn: bool,
    /// Additional land plays granted this turn by resolved effects ("You
    /// may play an additional land this turn", CR 305.2).
    pub extra_land_plays: u32,
    /// Cards in the graveyard with flashback, so priority options skip the
    /// graveyard scan when there are none.
    pub flashback_in_graveyard: u32,
    /// Cards this player owns that are on an adventure in exile (CR
    /// 715.3d), so priority options skip the exile scan when there are none.
    pub adventures_in_exile: u32,
    /// Cards this player owns in exile that say "You may cast this card
    /// from exile." (`CardDef::exile_cast`), so priority options skip the
    /// exile scan when there are none.
    pub exile_cast_cards: u32,
    pub max_hand_size: usize,
    /// "You have no maximum hand size until your next turn" (Deep Space
    /// Scan): none while `turns_begun` is below this.
    pub no_max_hand_until: u32,
    /// The first spell this player cast this game, while it is the same
    /// object ("If this spell is the first spell you've cast this game",
    /// First Contact).
    pub first_spell: Option<ObjId>,
    pub drew_from_empty_library: bool,
    /// Poison counters (CR 122.1f); ten or more lose the game (704.5c).
    pub poison: u32,
    /// Energy counters (CR 122.1, 107.14).
    pub energy: u32,
    pub lost: Option<LossReason>,
    pub mulligans_taken: u8,
    /// Draw steps this player skips (CR 500.11): "Target player skips
    /// their next draw step."
    pub skip_draw: u8,
    /// Combat phases this player skips: "Target opponent skips their next
    /// combat phase."
    pub skip_combat: u8,
    /// Untap steps of this player's in which no creature untaps:
    /// "Creatures don't untap during target player's next untap step."
    pub skip_creature_untap: u8,
    /// Untap steps this player skips (CR 500.11): "Each opponent skips
    /// their next untap step."
    pub skip_untap: u8,
    /// Turns this player skips (CR 500.11): "You skip your next turn."
    pub skip_turns: u32,
    /// Combat phases this player skips this turn only ("... skips their
    /// next combat phase this turn"); cleared as the turn ends.
    pub skip_combat_this_turn: u8,
    /// Red mana in the pool that lasts until end of combat (firebending,
    /// CR 702.189a): at most this much red stays as each combat step
    /// ends (the player spends their other mana first).
    pub combat_mana: u32,
    /// Mana in the pool that lasts until end of turn ("Until end of turn,
    /// you don't lose this mana as steps and phases end."): at most this
    /// much of each kind stays as a step ends (the player's other mana is
    /// taken to be spent first).
    pub turn_mana: crate::mana::ManaPool,
    /// "Until end of turn, you don't lose unspent red mana as steps and
    /// phases end." (The Last Agni Kai): red mana stays as each step ends
    /// this turn, until the cleanup step (CR 514.2); cleared as a turn
    /// begins.
    pub keep_red_turn: bool,
}

impl PlayerState {
    pub fn zone_mut(&mut self, zone: Zone) -> &mut Vec<ObjId> {
        match zone {
            Zone::Library => &mut self.library,
            Zone::Hand => &mut self.hand,
            Zone::Graveyard => &mut self.graveyard,
            Zone::Exile => &mut self.exile,
            Zone::Battlefield | Zone::Stack | Zone::Command | Zone::PhasedOut => {
                unreachable!("{zone:?} is not a per-player zone")
            }
        }
    }
}

/// A phased-out permanent (CR 702.26b).
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub struct PhasedOut {
    pub id: ObjId,
    /// The player it phased out under: it phases in during their untap
    /// step (CR 702.26a).
    pub controller: PlayerId,
    /// It phased out with the permanent it's attached to and phases in
    /// with it (CR 702.26g).
    pub indirect: bool,
    /// "Until the end of your next turn, they can't phase in." (Teferi,
    /// Timeless Voyager): it stays phased out while this holds
    /// (`Effect::NoPhaseIn`).
    pub lock: PhaseLock,
}

/// How long a phased-out permanent can't phase in (`PhasedOut::lock`, CR
/// 702.26a, 611.2b).
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum PhaseLock {
    #[default]
    None,
    /// "until the end of your next turn": until the player's turn whose
    /// `turns_begun` count is this one has ended.
    UntilTurnEnds(PlayerId, u32),
    /// "for as long as you control this Saga": while the object is on the
    /// battlefield under that player's control.
    WhileControlled(ObjId, PlayerId),
}

#[derive(Clone, Debug)]
pub struct Attacker {
    pub id: ObjId,
    pub attacking: Target,
    pub blockers: SmallVec<[ObjId; 4]>,
    /// Set once blockers are declared; stays true even if blockers leave
    /// combat (CR 509.1h).
    pub blocked: bool,
}

#[derive(Clone, Debug, Default)]
pub struct CombatState {
    pub attackers: Vec<Attacker>,
    /// Attacking bands (CR 702.22c), two or more creatures each.
    pub bands: Vec<Vec<ObjId>>,
    /// Whether a first-strike combat damage step occurred this combat (CR 510.4).
    pub had_first_strike_step: bool,
    /// Creatures that attacked or blocked and have since been removed
    /// from combat, or whose attacker has ("if this creature attacked or
    /// blocked this combat").
    pub left: Vec<ObjId>,
    /// Attackers removed from combat, as they were: "sacrifice it. If you
    /// do, it deals 4 damage to each creature blocking it" (Ib Halfheart,
    /// Goblin Tactician) reads its blockers as it last existed (CR
    /// 608.2h).
    pub left_attackers: Vec<Attacker>,
    /// The total power of the creatures declared as attackers this
    /// combat, as they were declared (pack tactics).
    pub attacked_power: i32,
}

impl CombatState {
    pub fn attacker(&self, id: ObjId) -> Option<&Attacker> {
        self.attackers.iter().find(|a| a.id == id)
    }

    /// The other creatures in `id`'s attacking band (CR 702.22).
    pub fn band_of(&self, id: ObjId) -> &[ObjId] {
        self.bands
            .iter()
            .find(|b| b.contains(&id))
            .map_or(&[], Vec::as_slice)
    }

    pub fn attacker_mut(&mut self, id: ObjId) -> Option<&mut Attacker> {
        self.attackers.iter_mut().find(|a| a.id == id)
    }

    pub fn blocked_by(&self, blocker: ObjId) -> Option<ObjId> {
        self.attackers
            .iter()
            .find(|a| a.blockers.contains(&blocker))
            .map(|a| a.id)
    }

    pub fn is_in_combat(&self, id: ObjId) -> bool {
        self.attackers
            .iter()
            .any(|a| a.id == id || a.blockers.contains(&id))
    }
}

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum Duration {
    UntilEndOfTurn,
    Permanent,
    /// Until the given player's next turn begins (CR 611.2b): "until your
    /// next turn".
    UntilYourNextTurn(PlayerId),
    /// "For as long as this creature remains on the battlefield" (CR
    /// 611.2b): while that object is on the battlefield.
    WhileOnBattlefield(ObjId),
    /// "For as long as it remains tapped" (CR 611.2b): while that object
    /// is a tapped permanent.
    WhileTapped(ObjId),
    /// "For as long as you control this creature" (CR 611.2b): while that
    /// object is on the battlefield under that player's control.
    WhileControlled(ObjId, PlayerId),
    /// "Until this card is cast from exile": while that object is in
    /// exile (it leaves exile as it is cast, CR 601.2a).
    WhileInExile(ObjId),
    /// "Until end of combat", "this combat" (CR 500.5a, 511.2): ends as
    /// the combat phase ends; at the cleanup step if no combat phase
    /// ended first.
    UntilEndOfCombat,
    /// "For as long as it has a blight counter on it" (CR 611.2b): while
    /// that object is a permanent with a counter of that kind.
    WhileCounter(ObjId, crate::card::CounterKind),
    /// "For as long as that Aura is attached to it" (CR 611.2b): while
    /// the first object, an Aura on the battlefield, is attached to the
    /// second.
    WhileAttached(ObjId, ObjId),
    /// "Until the end of your next turn" (CR 611.2b, 514.2): ends in the
    /// cleanup step of that player's next turn, a turn after the given
    /// one (the turn the effect began).
    UntilEndOfYourNextTurn(PlayerId, u32),
    /// "For as long as that creature is enchanted" (CR 611.2b, 303.4):
    /// while that object is a permanent with an Aura attached to it.
    WhileEnchanted(ObjId),
}

impl Duration {
    /// Durations over by the cleanup step (CR 514.2): "until end of turn",
    /// and "until end of combat" if no combat phase ended it first.
    #[inline]
    pub fn ends_with_turn(self) -> bool {
        matches!(self, Duration::UntilEndOfTurn | Duration::UntilEndOfCombat)
    }

    /// Over by this turn's cleanup step, `active` the active player and
    /// `turn` the turn number: the turn's durations, and "until the end of
    /// your next turn" in that player's next turn.
    #[inline]
    pub fn ends_at_cleanup(self, active: PlayerId, turn: u32) -> bool {
        match self {
            Duration::UntilEndOfYourNextTurn(p, from) => p == active && turn > from,
            d => d.ends_with_turn(),
        }
    }

    /// Durations that end when an object leaves, untaps, or changes
    /// control: checked with the state-based actions.
    pub const fn linked(self) -> bool {
        matches!(
            self,
            Duration::WhileOnBattlefield(_)
                | Duration::WhileTapped(_)
                | Duration::WhileControlled(..)
                | Duration::WhileInExile(_)
                | Duration::WhileCounter(..)
                | Duration::WhileAttached(..)
                | Duration::WhileEnchanted(_)
        )
    }
}

/// What a stored continuous effect applies to.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // a filter, as written; few are stored
pub enum Affected {
    /// A set locked in when the effect was created (CR 611.2c).
    Objects(SmallVec<[ObjId; 2]>),
    /// A filter re-evaluated as the layers are applied (CR 611.3), judged
    /// from `controller`'s point of view.
    Filter {
        filter: ObjFilter,
        controller: PlayerId,
    },
}

/// A continuous effect created by a resolving spell or ability (CR 611.2).
/// Effects of static abilities are not stored; the layer algorithm derives
/// them from the battlefield each time (CR 611.3).
#[derive(Clone, Debug)]
pub struct ContinuousEffect {
    pub source: Option<ObjId>,
    /// The player who controlled the spell or ability that created it
    /// (CR 611.2: the effect's controller), for "you" filters and control
    /// changes.
    pub controller: PlayerId,
    pub timestamp: Timestamp,
    pub duration: Duration,
    pub affected: Affected,
    pub parts: SmallVec<[Modification; 2]>,
}

/// A replacement or prevention effect created by a resolving spell or
/// ability (CR 614.3, 615.3): Fog's "this turn" effect, a damage shield.
/// Effects of static abilities are not stored; the pipeline reads them from
/// the battlefield each time.
#[derive(Clone, Debug)]
pub struct ReplacementEffect {
    /// "The next time one or more ... enter this turn" (CR 614.1c): used
    /// up by the first event it applies to (`remaining` 0 once it has),
    /// applying to the rest of that event's objects; removed before the
    /// next time a player would receive priority.
    pub next_batch: bool,
    pub source: Option<ObjId>,
    /// The card the effect came from, for naming it.
    pub def: CardRef,
    pub controller: PlayerId,
    pub timestamp: Timestamp,
    pub duration: Duration,
    pub ability: ReplacementAbility,
    /// The spell's chosen target this effect is locked to (CR 611.2c).
    pub target: Option<Target>,
    /// Damage left on a shield (CR 615.7); 1 for an unused "next time"
    /// shield.
    pub remaining: u32,
    /// The damage source the controller chose as the effect was created
    /// (CR 609.7a).
    pub chosen: Option<ObjId>,
    /// Where a redirection effect sends the damage (CR 614.9), locked in
    /// when the effect was created.
    pub redirect: Option<Target>,
    /// The creating spell's or ability's targets, with whether each was
    /// legal as it resolved, for the effects that happen as it applies
    /// ("If damage is prevented this way, Divine Deflection deals that
    /// much damage to any target.", CR 615.5): empty for an effect locked
    /// to one target or with no such effects.
    pub then_targets: Vec<(Target, bool)>,
}

/// A "can't" effect from a resolved spell (CR 614.17), until end of turn.
#[derive(Copy, Clone, Debug)]
pub struct RuleEffect {
    pub kind: RuleKind,
    pub duration: Duration,
}

/// A chosen-name ban from a resolved spell (CR 614.17, 201.3), until
/// `until`'s next turn begins: spells with `name` can't be cast (by
/// `until`'s opponents only, with `opponents`), and with `lands`, lands
/// with that name can't be played.
#[derive(Copy, Clone, Debug)]
pub struct NameRule {
    pub name: crate::card::CardRef,
    pub until: PlayerId,
    pub opponents: bool,
    pub lands: bool,
    /// Only this player (`Effect::BanOwnerName`: "That creature's owner
    /// can't cast ...").
    pub only: Option<PlayerId>,
}

/// "You control target opponent during their next turn." (CR 723): the
/// `controller` makes every choice and decision `controlled` makes (CR
/// 723.5) during `controlled`'s next turn, from its beginning until the
/// next turn begins (CR 723.1), or only during that turn's combat phase
/// with `combat_only` (CR 723.2, Secret of Bloodbending). `turn` is the
/// turn it applies to, `None` until that player's next turn begins (a
/// skipped turn isn't taken, CR 723.1b). Only control of the player
/// changes (CR 723.3): objects keep their controllers, and the controlled
/// player stays the active player.
#[derive(Copy, Clone, Debug)]
pub struct PlayerControl {
    pub controller: PlayerId,
    pub controlled: PlayerId,
    pub combat_only: bool,
    pub turn: Option<u32>,
}

/// What spells a player casts this turn cost or have, from a resolved
/// effect (`Effect::SpellsThisTurn`, CR 601.2f, 611.2a): "Spells you cast
/// this turn that are black and/or red cost {X} less to cast" (`less`
/// fixed as it resolved), "The next noncreature spell you cast this turn
/// has affinity for artifacts" (`next`: the first matching spell cast uses
/// it up).
#[derive(Clone, Debug)]
pub struct TurnSpellChange {
    pub player: PlayerId,
    pub spells: crate::card::ObjFilter,
    pub less: u32,
    /// Generic mana added instead ("spells they cast this turn cost {2}
    /// more to cast", Academy Loremaster).
    pub more: u32,
    pub grant: Option<Box<crate::card::SpellGrant>>,
    pub next: bool,
    /// "Until your next turn, ...": kept past the turn's end until this
    /// player's next turn begins (CR 611.2b).
    pub until_turn_of: Option<PlayerId>,
}

/// A "can't" effect on one player from a resolved spell (CR 614.17),
/// until end of turn: "Target player can't play lands this turn."
#[derive(Copy, Clone, Debug)]
pub struct PlayerRuleEffect {
    pub player: PlayerId,
    pub kind: PlayerRuleKind,
}

/// A resolved epic spell (CR 702.50a), as each upkeep's copy copies it:
/// the spell's definition, card, X, and targets, its controller, and the
/// source the delayed trigger is keyed by (the spell's id on the stack).
#[derive(Clone, Debug)]
pub struct EpicSpell {
    pub key: ObjId,
    pub controller: PlayerId,
    pub def: CardRef,
    pub card: CardRef,
    pub x: Option<u32>,
    pub targets: SmallVec<[Target; 2]>,
}

/// "Players can't cast noncreature spells this turn." (`Effect::CastBan`):
/// `player` may cast no spell matching `spells` while it lasts; with
/// `starts`, only from the next turn `player` takes after that turn
/// number ("during that player's next turn").
#[derive(Clone, Debug)]
pub struct CastBanEffect {
    pub player: PlayerId,
    pub spells: crate::card::ObjFilter,
    pub duration: Duration,
    pub starts: Option<u32>,
}

/// Keywords a player has from a resolved spell or ability ("You gain
/// hexproof until your next turn", "you gain protection from the color of
/// your choice until end of turn"): shroud, hexproof, and protection from
/// a color apply to players (CR 702.18c, 702.11c, 702.16).
#[derive(Copy, Clone, Debug)]
pub struct PlayerGrant {
    pub player: PlayerId,
    pub keywords: crate::card::KeywordSet,
    /// "You gain protection from everything until your next turn" (The
    /// Stasis Coffin): a granted `AbilityDef::Protection`, judged on the
    /// source's characteristics (CR 702.16).
    pub protection: Option<crate::card::AbilityId>,
    /// "Until your next turn, you may cast sorcery spells as though they
    /// had flash." (Teferi, Time Raveler; CR 702.8): a granted
    /// `AbilityDef::CostChange` whose spell filter names the spells the
    /// player may cast as though they had flash.
    pub flash_for: Option<crate::card::AbilityId>,
    pub duration: Duration,
}

/// A decision taken in the middle of applying an event (CR 616.1: which
/// of several replacement effects applies first). The engine cannot pause
/// there, so it records the question, lets a default stand, and the
/// `Engine` rolls the action back and replays it with the answer.
#[derive(Clone, Debug, Default)]
pub struct MidDecision {
    /// Answers to consume on a replay, in order.
    pub answers: Vec<ChoiceId>,
    pub next: usize,
    /// The first unanswered question met during this action.
    pub pending: Option<Decision>,
}

/// An object's current characteristics (CR 109.3), derived from printed
/// values plus continuous effects.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Characteristics {
    pub def: CardRef,
    pub colors: ColorSet,
    pub supertypes: SupertypeSet,
    pub types: TypeSet,
    pub subtypes: SubtypeSet,
    /// Stored narrow to keep `Characteristics` small (it is copied on every
    /// rules query); arithmetic saturates at the `i16` range.
    pub power: i16,
    pub toughness: i16,
    pub keywords: KeywordSet,
    pub abilities: AbilitySet,
    /// A name an effect gave it (`Modification::SetName`); `None` keeps
    /// the name of `def`.
    pub name: Option<crate::card::NameId>,
}

/// `GameState::targets_of` for an object, from any handle on the pool (so
/// a resolving spell can read its definition while the state changes).
pub fn targets_in<'p>(pool: &'p CardPool, o: &GameObject) -> &'p [TargetSpec] {
    if let Some(a) = o.ability {
        let ab = pool.ability(a.ability);
        if let [crate::card::Effect::Modes(modes)] = ab.effects() {
            return modes
                .get(usize::from(o.cast.mode()))
                .map_or(&[], |m| &m.targets);
        }
        return ab.targets();
    }
    let def = pool.get(o.def);
    match def.modes() {
        Some(modes) => modes
            .get(usize::from(o.cast.mode()))
            .map_or(&[], |m| &m.targets),
        // CR 601.2c: targets only a kicked spell has (or one cast using
        // teamwork: "If this spell was cast using teamwork, instead ...";
        // or a bargained one: "If this spell was bargained, target ...").
        None if o.cast.kicked() || o.cast.teamwork() || (def.bargain && o.cast.bargained()) => {
            def.kicked_cast_targets()
        }
        None => def.unkicked_cast_targets(),
    }
}

/// `GameState::effects_of` for an object, from any handle on the pool.
pub fn effects_in<'p>(pool: &'p CardPool, o: &GameObject) -> &'p [crate::card::Effect] {
    if let Some(a) = o.ability {
        let ab = pool.ability(a.ability);
        if let [crate::card::Effect::Modes(modes)] = ab.effects() {
            return modes
                .get(usize::from(o.cast.mode()))
                .map_or(&[], |m| &m.effects);
        }
        return ab.effects();
    }
    let def = pool.get(o.def);
    match def.modes() {
        Some(modes) => modes
            .get(usize::from(o.cast.mode()))
            .map_or(&[], |m| &m.effects),
        None => def.spell_ability().map_or(&[], |(_, e)| e),
    }
}

/// Power or toughness into the stored range (saturating).
#[inline]
pub fn pt16(x: i32) -> i16 {
    i16::try_from(x.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap_or(0)
}

impl Characteristics {
    /// Power as a plain integer.
    #[inline]
    pub fn power(&self) -> i32 {
        i32::from(self.power)
    }

    /// Toughness as a plain integer.
    #[inline]
    pub fn toughness(&self) -> i32 {
        i32::from(self.toughness)
    }

    pub fn is_creature(&self) -> bool {
        self.types.contains(CardType::Creature)
    }

    pub fn is_land(&self) -> bool {
        self.types.contains(CardType::Land)
    }

    pub fn is_planeswalker(&self) -> bool {
        self.types.contains(CardType::Planeswalker)
    }

    pub fn is_battle(&self) -> bool {
        self.types.contains(CardType::Battle)
    }

    pub fn has(&self, k: Keyword) -> bool {
        self.keywords.contains(k)
    }

    /// Shares a creature type with `other` (CR 205.3m); a changeling has
    /// every creature type (CR 702.73a).
    pub fn shares_creature_type(&self, other: &Characteristics) -> bool {
        let all = |c: &Characteristics| {
            c.has(Keyword::Changeling)
                || c.subtypes
                    .contains(&crate::card::Subtype::ALL_CREATURE_TYPES)
        };
        let some = |c: &Characteristics| all(c) || c.subtypes.iter().any(|s| s.is_creature_type());
        if all(self) {
            return some(other);
        }
        if all(other) {
            return some(self);
        }
        self.subtypes
            .iter()
            .any(|s| s.is_creature_type() && other.subtypes.contains(s))
    }

    /// Has this subtype; a changeling has every creature type (CR 702.73a).
    pub fn has_subtype(&self, s: crate::card::Subtype) -> bool {
        self.subtypes.contains(&s)
            || (s.is_creature_type()
                && (self.has(Keyword::Changeling)
                    || self
                        .subtypes
                        .contains(&crate::card::Subtype::ALL_CREATURE_TYPES)))
    }

    /// Whether this object has protection from something with `source`'s
    /// colors (CR 702.16b–e). `opposing`: the source's controller is an
    /// opponent of this object's ("protection from creatures your opponents
    /// control").
    #[inline]
    pub fn protected_from(
        &self,
        source: &Characteristics,
        opposing: bool,
        pool: &crate::card::CardPool,
        spell: bool,
    ) -> bool {
        self.keywords
            .intersects(crate::card::KeywordSet::PROTECTION)
            && ((spell
                && self.has(Keyword::ProtectionFromColoredSpells)
                && !source.colors.is_colorless())
                || crate::mana::Color::ALL.into_iter().any(|col| {
                    self.has(Keyword::protection_from(col)) && source.colors.contains(col)
                })
                || self.has(Keyword::ProtectionFromFilter)
                    && self.abilities.iter().any(|a| {
                        matches!(pool.ability(*a),
                        crate::card::AbilityDef::Protection(f) if f.matches_characteristics(source)
                            && f.who.is_none_or(|w| (w == crate::card::Who::Opponents) == opposing)
                            // "protection from mana value 3 or greater"
                            // (Mistmeadow Skulk): the source's printed
                            // mana value (CR 202.3; X as 0).
                            && f.mana_value.is_none_or(|(cmp, n)| cmp.holds(
                                pool.get(source.def).mana_cost.mana_value(),
                                u32::from(n),
                            )))
                    }))
    }

    /// No keyword or other abilities (Muraganda Petroglyphs).
    pub fn has_no_abilities(&self) -> bool {
        self.keywords.is_empty() && self.abilities.is_empty()
    }
}

/// Derived characteristics for one `GameState::version`.
#[derive(Clone)]
pub enum Derived {
    /// Nothing modifies anything: every object has its printed characteristics.
    Printed,
    /// Characteristics of battlefield objects; others are printed.
    Battlefield(CharMap),
}

/// Characteristics by object, indexed by the object's arena slot: a
/// lookup is two array reads and a key compare. It replaced an `IdMap`
/// whose probe was most of a cached `characteristics` call.
#[derive(Clone)]
pub struct CharMap {
    /// Per arena slot: 1 + the position in `entries` of that slot's
    /// object, or 0.
    slots: Vec<u32>,
    /// The objects and their characteristics, pairwise: the pass's own
    /// vectors, kept as they are rather than zipped into a new one.
    ids: Vec<ObjId>,
    chars: Vec<Characteristics>,
}

impl CharMap {
    #[inline]
    fn slot(id: ObjId) -> usize {
        use slotmap::Key;
        // The low half of the key is the arena index; the high half its
        // version, which `entries` checks.
        (id.data().as_ffi() & 0xffff_ffff) as usize
    }

    /// The map of `ids` to `chars`, pairwise; a repeated id keeps its last.
    pub fn new(ids: Vec<ObjId>, chars: Vec<Characteristics>) -> CharMap {
        let len = ids.iter().map(|id| Self::slot(*id) + 1).max().unwrap_or(0);
        let mut slots = vec![0u32; len];
        debug_assert_eq!(ids.len(), chars.len());
        for (i, id) in ids.iter().enumerate() {
            slots[Self::slot(*id)] = u32::try_from(i + 1).expect("fewer objects than u32::MAX");
        }
        CharMap { slots, ids, chars }
    }

    #[inline]
    pub fn get(&self, id: &ObjId) -> Option<&Characteristics> {
        let i = (*self.slots.get(Self::slot(*id))? as usize).wrapping_sub(1);
        match self.ids.get(i) {
            Some(k) if k == id => self.chars.get(i),
            _ => None,
        }
    }

    /// Takes `id`'s characteristics out: a later `get` or `remove` of it
    /// finds nothing.
    pub fn remove(&mut self, id: &ObjId) -> Option<Characteristics> {
        let c = *self.get(id)?;
        self.slots[Self::slot(*id)] = 0;
        Some(c)
    }
}

impl std::ops::Index<&ObjId> for CharMap {
    type Output = Characteristics;
    fn index(&self, id: &ObjId) -> &Characteristics {
        self.get(id).expect("an object the pass derived")
    }
}

/// Cache of derived characteristics, valid for one `GameState::cversion`.
/// A cloned state keeps it (the copy has the same `cversion`): a state
/// restored from a mid-event snapshot then needs no layer pass, which
/// costs far more than copying the map.
#[derive(Default, Clone)]
pub struct DerivedCache(
    pub(crate) RefCell<Option<(u64, Derived)>>,
    /// Cache hits, for sampling the debug consistency check.
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub(crate) std::cell::Cell<u32>,
    /// The library tops the cache was derived with (`GameState::top_key`),
    /// read only while a static ability looks at them
    /// (`GameState::top_static_sources`).
    pub(crate) std::cell::Cell<u64>,
    /// Whether a cost changer in play grants flash (`flash_granted`), for
    /// `cversion` + 1 (0: not worked out).
    pub(crate) std::cell::Cell<(u64, bool)>,
    /// The player-level static sources (`GameState::player_static_ids`),
    /// for `cversion` + 1 (0: not worked out).
    pub(crate) RefCell<(u64, SmallVec<[ObjId; 4]>)>,
);

/// A current borrow of the characteristics cache
/// (`GameState::battlefield_chars`).
pub struct BattlefieldChars<'a> {
    pool: &'a CardPool,
    cache: std::cell::Ref<'a, Option<(u64, Derived)>>,
}

impl BattlefieldChars<'_> {
    /// The characteristics of the battlefield object `id` (`o`), as
    /// `GameState::characteristics` gives them.
    #[inline]
    pub fn get(&self, id: ObjId, o: &GameObject) -> Option<&Characteristics> {
        debug_assert_eq!(o.zone, Zone::Battlefield);
        match self.cache.as_ref() {
            Some((_, Derived::Printed)) => self.pool.get(o.def).printed.as_ref(),
            Some((_, Derived::Battlefield(map))) => map.get(&id),
            None => None,
        }
    }
}

impl std::fmt::Debug for DerivedCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DerivedCache")
    }
}

/// A zone change made by a resolving spell or ability, or by paying its
/// costs: the object's id before (its last known information, CR 608.2h)
/// and after.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub struct Moved {
    pub old: ObjId,
    pub new: ObjId,
    pub from: Zone,
    pub to: Zone,
    pub owner: PlayerId,
    /// It left the battlefield by being sacrificed (CR 701.21) or
    /// destroyed (CR 701.7), rather than by another effect of the same
    /// resolution ("destroy target creature. If the sacrificed permanent
    /// was a Vehicle": the destroyed creature was not sacrificed).
    pub sacrificed: bool,
    pub destroyed: bool,
    /// It was modified (CR 700.9) as it was sacrificed: "If the modified
    /// creature was sacrificed" (Lethal Throwdown). Its Equipment and
    /// Auras come off before the spell resolves, so it is noted then.
    pub modified: bool,
}

/// What a resolution did "this way" (CR 608.2c).
#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // independent records
pub struct ThisWayLog {
    /// The resolving spell's or ability's controller ("Spells and
    /// abilities your opponents control can't cause you to sacrifice
    /// permanents.").
    pub controller: Option<PlayerId>,
    /// The mana spent to activate the resolving ability, when its
    /// activation recorded it (`StaticCondition::ActivationSpent`).
    pub activation_spent: Option<SpentMana>,
    pub moved: Vec<Moved>,
    /// How many of `moved`, first, the stack object's costs paid (seeded
    /// by `begin_this_way`) rather than its resolution.
    pub paid: usize,
    /// Life players lost.
    pub life_lost: u32,
    /// Damage dealt (CR 120.3), and of it the excess (CR 120.4a).
    pub damage: u32,
    pub excess: u32,
    /// "The damage can't be prevented" (CR 615.12): this resolution's
    /// damage.
    pub unpreventable: bool,
    /// "Excess damage is dealt to that creature's controller instead."
    pub excess_to_controller: bool,
    /// The permanents dealt damage, in order ("a creature dealt damage
    /// this way").
    pub damaged: Vec<ObjId>,
    /// The players dealt damage ("If a player is dealt damage this way").
    pub damaged_players: Vec<PlayerId>,
    /// The resolution searched its controller's library ("If you search
    /// your library this way", CR 701.19).
    pub searched: bool,
    /// The card the resolution's search exiled face up ("Search your
    /// library for a card, exile it, ... Any opponent may have you put
    /// that card into your hand.", Distant Memories).
    pub searched_exile: Option<ObjId>,
    /// The permanents dealt excess damage (CR 120.4a), for "When excess
    /// damage is dealt to the creature an opponent controls this way".
    pub excess_to: Vec<ObjId>,
    /// The excess each of `excess_to` was dealt, by index ("add that
    /// much {R}" after "If the creature the opponent controls is dealt
    /// excess damage this way").
    pub excess_each: Vec<u32>,
    /// The objects the most recent group recipient denoted ("Untap
    /// them", `Recipient::ThoseObjects`).
    pub group: Vec<ObjId>,
    /// The objects of the batch the resolving "one or more ..." ability
    /// triggered on (`GameState::stack_batches`, `Recipient::BatchKept`).
    pub batch: Vec<ObjId>,
    /// The Aura or Equipment that granted the resolving ability, for
    /// `Recipient::Granter` (`GameState::granters`).
    pub granter: Option<ObjId>,
    /// The player a per-player effect is acting on as it happens for
    /// each of its players, for counts of "they"/"their"
    /// (`ThatPlayer::Acting`, `CountExpr::Their`).
    pub acting: Option<PlayerId>,
    /// "Each player ... draws that many cards" (Incendiary Command): the
    /// acting player's own discards are "that many" (`CountExpr::ThisWay`).
    pub each_draws: bool,
    /// The players the most recent per-player act (a discard, a counted
    /// sacrifice, "may ... or ...") asked, for "for each opponent who
    /// didn't discard ...".
    pub asked: Vec<PlayerId>,
    /// Of those, the players who didn't or couldn't do it ("each opponent
    /// who didn't", "each opponent who can't"; `Recipient::Declined`).
    pub declined: Vec<PlayerId>,
    /// The permanents the last choice of the resolution chose, with the
    /// player each was chosen for (`Effect::ChooseFor`,
    /// `Effect::PlayerChooses`; "creatures chosen this way", "the chosen
    /// creature they control").
    pub chosen: Vec<(PlayerId, ObjId)>,
    /// Those it could have chosen and didn't ("the rest",
    /// `Recipient::Rest`).
    pub unchosen: Vec<ObjId>,
    /// The mana value of the card a discover of this resolution found
    /// (CR 701.57a), for "the discovered card's mana value"
    /// (`CountExpr::DiscoveredMv`).
    pub discovered: Option<u32>,
    /// The spells and abilities the resolution countered (CR 701.5),
    /// for "each spell and ability countered this way"
    /// (`CountExpr::CounteredThisWay`).
    pub countered: u32,
    /// The sources of the abilities among them (CR 113.7), for "If an
    /// ability of an artifact ... is countered this way, that permanent
    /// ..." (`Recipient::CounteredSources`).
    pub countered_sources: Vec<ObjId>,
    /// The Auras and Equipment the resolution attached, each with what it
    /// became attached to (CR 701.3; `ThisWay::Attached`).
    pub attached: Vec<(ObjId, ObjId)>,
    /// "repeat this process" was reached this pass, and whether it was
    /// "repeat this process once" (`Effect::RepeatProcessAgain`).
    pub repeat_asked: Option<bool>,
    /// The permanents the resolution gained control of, each with its
    /// controller before (`Effect::GainControl`): "Gain control of target
    /// nonland permanent an opponent controls. That opponent draws three
    /// cards." (Rules of Acquisition; `Recipient::ControllerOf`).
    pub control_was: Vec<(ObjId, PlayerId)>,
}

/// A spell cast this turn (`GameState::cast_this_turn`): who cast it, its
/// card (the face cast), and its id on the stack.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CastRecord {
    pub caster: PlayerId,
    pub def: crate::card::CardRef,
    pub spell: ObjId,
}

/// A spell cast this turn as the readers of spells cast this turn judge it
/// (`GameState::casts_this_turn`): its characteristics and mana value as
/// it last existed on the stack.
#[derive(Copy, Clone, Debug)]
pub struct CastSeen {
    pub caster: PlayerId,
    pub def: crate::card::CardRef,
    pub chars: Characteristics,
    pub mana_value: u32,
}

/// A copy effect that ends (`GameState::temp_copies`).
#[derive(Copy, Clone, Debug)]
pub struct TempCopy {
    pub obj: ObjId,
    pub def: crate::card::CardRef,
    pub except: Option<crate::card::CardRef>,
    /// Its `GameObject::sized` before the copy.
    pub sized: u8,
    /// What the copy made it: a later copy effect isn't undone.
    pub copied: crate::card::CardRef,
    /// `None`: at the cleanup step; `Some(p)`: as `p`'s next turn begins.
    pub next_turn_of: Option<crate::ids::PlayerId>,
    /// "until this Aura leaves the battlefield" (`(source, false)`), "for
    /// as long as this Equipment remains attached to it" (`(source,
    /// true)`): ends with the state-based actions once the source has left
    /// (or is no longer attached to the copy), not with the turn (CR
    /// 611.2b).
    pub linked: Option<(ObjId, bool)>,
    /// "until the next end step": ends as the next end step begins.
    pub end_step: bool,
}

/// Something noted about a permanent as it entered
/// (`GameState::enter_notes`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EnterNote {
    /// It devoured this permanent (its old id, for last-known
    /// information; CR 702.82c).
    Devoured(ObjId),
    /// Its tribute was paid (CR 702.104b).
    TributePaid,
}

/// A merged permanent (CR 730.2) or a copy of one (`GameState::merged`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    /// The permanent: the object the mutating spells merged with (CR
    /// 730.2c: it stays the same object). Its own card is the topmost
    /// component (`GameObject::card`).
    pub perm: ObjId,
    /// The components under the top one, top first: objects held out of
    /// every zone (`Zone::PhasedOut` with no `phased_out` entry) that go
    /// where the permanent goes as it leaves the battlefield (CR 730.3).
    /// Empty for a copy of a merged permanent.
    pub cards: SmallVec<[ObjId; 3]>,
    /// The definitions whose abilities the permanent has besides its own
    /// (CR 702.140e), as copiable values (CR 730.2a, 707.2): those of
    /// `cards`, or of what a copy copied.
    pub defs: SmallVec<[CardRef; 3]>,
    /// The definition these abilities go with: while a later copy effect
    /// gives the permanent another one, they don't apply (CR 707.2).
    pub top: CardRef,
    /// "the number of times this creature has mutated" (0 for a copy).
    pub mutations: u8,
    /// The flags of `defs`, part of the permanent's (`flags_of`).
    pub flags: crate::card::DefFlags,
}

/// A card a permanent exiled (`GameState::linked_exiles`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LinkedExile {
    /// The permanent whose ability exiled it, as the object it was on the
    /// battlefield (its leaves-the-battlefield trigger has the same id).
    pub source: ObjId,
    /// The card in exile.
    pub card: ObjId,
    /// Exiled "until" the source leaves the battlefield (CR 610.3).
    pub until: bool,
    /// Exiled from a hand "until": it returns there (CR 610.3), not to
    /// the battlefield.
    pub to_hand: bool,
    /// The card last chosen by the source's "Choose a creature card
    /// exiled with Koh" (`Effect::ChooseLinked`), whose abilities "the
    /// last chosen card" names (`CountExpr::LastChosen`).
    pub chosen: bool,
    /// The turn it was exiled with the source ("cards exiled with Maralen
    /// this turn", `PlayExiledMore::this_turn`).
    pub turn: u32,
}

impl Moved {
    /// Whether this zone change was `verb` ("exiled", "discarded").
    pub fn is(&self, verb: crate::card::ThisWay) -> bool {
        use crate::card::ThisWay;
        match verb {
            ThisWay::Exiled => self.to == Zone::Exile && self.from != Zone::Exile,
            ThisWay::Sacrificed => self.sacrificed,
            ThisWay::Destroyed => self.destroyed,
            ThisWay::Discarded => self.from == Zone::Hand && self.to != Zone::Hand,
            ThisWay::Milled => self.from == Zone::Library && self.to == Zone::Graveyard,
            ThisWay::PutInHand => self.to == Zone::Hand && self.from != Zone::Hand,
            ThisWay::Tapped => self.from == Zone::Battlefield && self.to == Zone::Battlefield,
            ThisWay::Shuffled => self.to == Zone::Library && self.from != Zone::Library,
            // Not a zone change: a card revealed from a hand to pay a
            // cost ("the revealed card's mana value"); a count reads the
            // resolution's revealed cards (`CountExpr::ThisWay`).
            // A permanent chosen to pay a behold cost ("the creature you
            // chose or the card you revealed") is noted Stack to Stack.
            ThisWay::Revealed => {
                self.from == self.to && matches!(self.from, Zone::Hand | Zone::Stack)
            }
            ThisWay::PutInGraveyard => self.to == Zone::Graveyard && self.from != Zone::Graveyard,
            ThisWay::PutOntoBattlefield => {
                self.to == Zone::Battlefield && self.from != Zone::Battlefield
            }
            // Not zone changes (`ThisWayLog::damaged`, `damaged_players`,
            // `searched`).
            ThisWay::Damaged
            | ThisWay::DamagedPlayer
            | ThisWay::Searched
            | ThisWay::ExcessDamaged
            | ThisWay::Countered
            | ThisWay::Attached => false,
            ThisWay::Drawn => self.from == Zone::Library && self.to == Zone::Hand,
            // Not a zone change: kept on top by a scry or surveil.
            ThisWay::PutOnTop => self.from == Zone::Library && self.to == Zone::Library,
        }
    }
}

/// Last-known information about an object that left its zone (CR 113.7a).
#[derive(Clone, Debug)]
pub struct LastKnown {
    pub object: GameObject,
    pub characteristics: Characteristics,
    /// The object it became in its new zone (CR 400.7), if it moved rather
    /// than ceased to exist.
    pub moved_to: Option<ObjId>,
    /// It was an attacking or a blocking creature as it left the
    /// battlefield ("If it was attacking", CR 608.2h).
    pub attacking: bool,
    pub blocking: bool,
}

/// A turn in which this many spells and abilities resolve is a loop, and
/// the game is a draw. CR 104.4b makes a loop of mandatory actions a
/// draw; a loop a player could leave must be given a finite count instead
/// (CR 732.2a), which the engine does not model, so a player who never
/// stops draws too. No turn of ordinary play comes near this, and each
/// repetition may add an until-end-of-turn effect, so the cap also bounds
/// how long one turn can take.
pub const MAX_RESOLUTIONS_PER_TURN: u32 = 1000;

#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum GameResult {
    Win { winner: PlayerId },
    Draw,
}

/// Where the engine is between decisions.
#[derive(Clone, Debug)]
pub enum Flow {
    /// Mulligan round: each player who has not kept decides in turn order.
    Mulligan {
        /// Players who have kept (permanently).
        kept: [bool; 2],
        /// Players who chose to mulligan this round.
        mulled: [bool; 2],
        /// Players who have decided this round.
        decided: [bool; 2],
        current: PlayerId,
    },
    /// Players who mulliganed put cards on the bottom, one decision each.
    Bottoming {
        current: PlayerId,
        remaining: u8,
    },
    /// Before the first turn (CR 103.6a): each player in turn may begin the
    /// game with "If this card is in your opening hand" cards on the
    /// battlefield, one question per card; `asked` are those decided.
    OpeningHand {
        asked: Vec<ObjId>,
    },
    /// The untap step (CR 502.3): the active player decides, one question
    /// per tapped permanent with "You may choose not to untap this
    /// creature during your untap step", whether it stays tapped; `asked`
    /// are those decided, `keep` those that stay tapped.
    ChoosingUntap {
        asked: Vec<ObjId>,
        keep: Vec<ObjId>,
    },
    /// Perform the turn-based actions of the current step.
    BeginStep,
    /// `priority` holds priority and must act.
    Priority,
    /// Choosing targets for a spell being cast (CR 601.2c) or an ability
    /// being activated (CR 602.2b); `sacrifice` is the permanent chosen for
    /// a "sacrifice a Goblin" cost, paid once targets are chosen.
    Casting {
        spell: ObjId,
        next_target: usize,
        sacrifice: Option<ObjId>,
        /// The card chosen for a "discard a card" cost, once chosen.
        discard: Option<ObjId>,
    },
    DeclareAttackers {
        chosen: Vec<ObjId>,
        incremental: bool,
    },
    DeclareBlockers {
        chosen: Vec<(ObjId, ObjId)>,
        incremental: bool,
    },
    /// Combat damage assignments still needing a player's division.
    AssignDamage {
        queue: Vec<ObjId>,
        assigned: Vec<DamageAssignment>,
    },
    /// Cleanup discard to maximum hand size (CR 514.1).
    Discarding,
    /// `player` controls several triggered abilities waiting to go on the
    /// stack and chooses their order (CR 603.3b).
    OrderTriggers {
        player: PlayerId,
    },
    /// Choosing the mode of a modal spell being cast (CR 601.2b), before
    /// its targets.
    ChoosingMode {
        spell: ObjId,
        /// An activated ability's: what its cost chose (as `ChoosingX`).
        sacrifice: Option<ObjId>,
        discard: Option<ObjId>,
    },
    /// Choosing X for a spell being cast (CR 601.2b), after the mode and
    /// before targets, or for an activated ability with {X} in its cost
    /// (CR 602.2b), with the permanent or card its cost chose.
    ChoosingX {
        spell: ObjId,
        sacrifice: Option<ObjId>,
        discard: Option<ObjId>,
    },
    /// Turning a face-down permanent face up for a morph cost that
    /// discards a card or returns a permanent (CR 702.37e): the player
    /// chooses which.
    TurningFaceUp {
        obj: ObjId,
    },
    /// Suspending a card with "Suspend X" (CR 702.62a): the player chooses
    /// X (1 or more) before paying.
    Suspending {
        card: ObjId,
    },
    /// Choosing whether to pay a spell's kicker (CR 702.33), after the mode
    /// and before X.
    ChoosingKicker {
        spell: ObjId,
    },
    /// Choosing whether to promise a gift (CR 702.174a), after the kicker.
    ChoosingGift {
        spell: ObjId,
    },
    /// Choosing which of a spell's two additional costs to pay
    /// ("sacrifice a creature or pay {3}", CR 601.2b), after the mode.
    ChoosingAdditional {
        spell: ObjId,
    },
    /// Choosing whether to pay a spell's buyback cost (CR 702.27), after
    /// kicker and before X.
    ChoosingBuyback {
        spell: ObjId,
    },
    /// Choosing whether to pay a spell's offspring cost (CR 702.175a),
    /// after buyback and before X.
    ChoosingOffspring {
        spell: ObjId,
    },
    /// Choosing whether to bargain a spell, and what to sacrifice (CR
    /// 702.166a), after offspring and before X.
    ChoosingBargain {
        spell: ObjId,
    },
    /// Choosing whether to pay a spell's casualty cost, and what to
    /// sacrifice (CR 702.153a), after bargain.
    ChoosingCasualty {
        spell: ObjId,
    },
    /// Choosing how many times to pay a spell's multikicker cost (CR
    /// 702.33c), where a kicker is chosen.
    ChoosingMultikicker {
        spell: ObjId,
    },
    /// Choosing how many times to pay a spell's replicate cost (CR
    /// 702.56a), after offspring.
    ChoosingReplicate {
        spell: ObjId,
    },
    /// Choosing whether to cast a spell using teamwork, after casualty.
    ChoosingTeamwork {
        spell: ObjId,
    },
    /// Choosing whether to pay a spell's optional additional cost, after
    /// teamwork.
    ChoosingOptionalCost {
        spell: ObjId,
    },
    /// Choosing whether to conspire a spell (CR 702.78a), after bargain.
    ChoosingConspire {
        spell: ObjId,
    },
    /// Choosing how many Phyrexian mana symbols of a spell to pay with
    /// life (CR 601.2b), as its total cost is paid, with the permanent or
    /// card its additional cost chose.
    ChoosingPhyrexian {
        spell: ObjId,
        sacrifice: Option<ObjId>,
        discard: Option<ObjId>,
    },
    /// Choosing cards to splice onto an Arcane spell (CR 702.47a), one at
    /// a time, after bargain and before X.
    ChoosingSplice {
        spell: ObjId,
    },
    /// Choosing hand cards for "you may exile any number of white cards
    /// from your hand" (`CardDef::hand_exile_less`), one at a time, after
    /// splice and before X.
    ChoosingHandExile {
        spell: ObjId,
    },
    /// Attackers declared; each chooses the player or planeswalker it
    /// attacks (CR 508.1a) when the defender controls a planeswalker.
    AttackTargets {
        chosen: Vec<(ObjId, Target)>,
        remaining: Vec<ObjId>,
    },
    /// Attackers declared; the attacking player forms bands (CR 702.22c):
    /// `band` is the one being formed, its leader (with banding) first;
    /// `led` the attackers that have led one.
    FormBands {
        band: Vec<ObjId>,
        led: Vec<ObjId>,
    },
    /// All players passed with an empty stack: the step ends.
    EndStep,
    GameOver,
}

#[derive(Clone, Debug)]
pub struct DamageAssignment {
    pub source: ObjId,
    pub target: Target,
    pub amount: u32,
}

/// Records of the turn so far that static conditions read, one bit per
/// player unless noted; `TurnLog::default()` as each turn begins.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TurnLog {
    /// How many events of each kind each player had this turn (life for
    /// the life kinds), by `TurnEvent` and player index: what
    /// `StaticCondition::Happened` and `CountExpr::Happened` read. Counted
    /// in one place per kind (`GameState::log_event`).
    pub tally: [[u32; 4]; crate::card::TurnEvent::COUNT],
    /// The card types among the objects of each kind's events, by player,
    /// for the kinds a count asks types of (`TurnCount::types`): the
    /// permanents put into a graveyard from the battlefield, the cards put
    /// into a graveyard, and the permanents sacrificed.
    pub types: [[crate::card::TypeSet; 4]; crate::card::TurnEvent::COUNT],
    /// Generic mana face-down spells each player casts this turn cost less
    /// ("face-down spells you cast this turn cost {1} less to cast").
    pub face_down_less: [u8; 4],
}

impl Default for TurnLog {
    fn default() -> Self {
        TurnLog {
            tally: [[0; 4]; crate::card::TurnEvent::COUNT],
            types: [[crate::card::TypeSet::EMPTY; 4]; crate::card::TurnEvent::COUNT],
            face_down_less: [0; 4],
        }
    }
}

/// Day and night (CR 731): neither until something makes it day.
#[derive(Copy, Clone, Default, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DayNight {
    #[default]
    Neither,
    Day,
    Night,
}

/// A player's dungeon in the command zone (CR 309): the dungeon card's
/// object and the room their venture marker is in (an index into the
/// definition's `rooms`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DungeonMarker {
    pub obj: ObjId,
    pub room: u8,
}

/// Player designations and progress tracks: the monarch (CR 725), the
/// initiative (CR 726), day and night (CR 731), the city's blessing (CR
/// 702.131), speed (CR 702.179), the Ring (CR 701.54), and dungeons (CR
/// 309). Inline and `Copy`, since the state is cloned constantly; `live`
/// stays false until any designation that has triggered abilities exists,
/// so event emission pays one test without them.
#[derive(Copy, Clone, Default, Debug, PartialEq, Eq, Hash)]
pub struct Designations {
    /// Any of the monarch, the initiative, speed, or the Ring exists:
    /// their inherent triggered abilities may trigger.
    pub live: bool,
    pub monarch: Option<PlayerId>,
    pub initiative: Option<PlayerId>,
    pub day_night: DayNight,
    /// The previous turn's active player, for the day/night check at the
    /// untap step (CR 502.2).
    pub last_active: Option<PlayerId>,
    /// Players with the city's blessing, one bit each.
    pub blessed: u8,
    /// Players with an enduring story (CR 702.195b), one bit each.
    pub storied: u8,
    /// Each player's speed (CR 702.179b: 0 is "no speed").
    pub speed: [u8; 4],
    /// Players whose speed-increasing ability triggered this turn (CR
    /// 702.179d: "only once each turn"), one bit each.
    pub sped: u8,
    /// How many times the Ring has tempted each player (CR 701.54c).
    pub tempted: [u8; 4],
    /// Each player's Ring-bearer, as chosen (CR 701.54a); it stops being
    /// one as it leaves the battlefield or changes control.
    pub ring_bearer: [Option<ObjId>; 4],
    /// Each player's emblem named The Ring (CR 701.54c), the source of
    /// its triggered abilities.
    pub ring: [Option<ObjId>; 4],
    pub dungeon: [Option<DungeonMarker>; 4],
    /// Dungeons each player has completed (CR 309.7).
    pub completed: [u8; 4],
    /// The command-zone objects standing for the monarch's, the
    /// initiative's, and speed's sourceless triggered abilities (CR 725.2,
    /// 726.2, 702.179d), each made the first time one is needed.
    pub inherent: [Option<ObjId>; 3],
}

impl Designations {
    pub fn blessed(&self, p: PlayerId) -> bool {
        self.blessed & (1 << p.index().min(7)) != 0
    }

    pub fn storied(&self, p: PlayerId) -> bool {
        self.storied & (1 << p.index().min(7)) != 0
    }

    pub fn speed(&self, p: PlayerId) -> u8 {
        self.speed[p.index().min(3)]
    }

    pub fn tempted(&self, p: PlayerId) -> u8 {
        self.tempted[p.index().min(3)]
    }

    pub fn completed(&self, p: PlayerId) -> u8 {
        self.completed[p.index().min(3)]
    }

    pub fn dungeon(&self, p: PlayerId) -> Option<DungeonMarker> {
        self.dungeon[p.index().min(3)]
    }
}

/// An Arcane spell with cards spliced onto it (CR 702.47a): the cards
/// revealed from hand (and their definitions, whose effects the spell
/// has even if the cards leave the hand, CR 702.47b), and all the
/// spell's targets, its own first, then each spliced card's in order.
#[derive(Clone, Debug)]
pub struct Spliced {
    pub spell: ObjId,
    pub cards: SmallVec<[(ObjId, crate::card::CardRef); 2]>,
    pub targets: Vec<crate::card::TargetSpec>,
}

#[derive(Clone)]
// Independent dirty flags and switches, not a state machine.
#[allow(clippy::struct_excessive_bools)]
pub struct GameState {
    pub pool: Arc<CardPool>,
    /// Bumped on every change to the state.
    pub version: u64,
    /// Bumped only on changes that can alter derived characteristics (the
    /// battlefield, counters, continuous effects, attachments, control,
    /// copy effects, graveyards for characteristic-defining abilities).
    /// The characteristics cache is keyed on it, so damage, life, tapping,
    /// and drawing do not invalidate it.
    pub cversion: u64,
    /// Whether anything a state-based action looks at (CR 704.5) may have
    /// changed since the last check: set by `cbump`, damage, life changes,
    /// and drawing from an empty library; cleared by a check that found
    /// nothing to do. Tapping and mana leave it alone, so most priority
    /// passes skip the check.
    pub sba_dirty: bool,
    /// Tokens that left the battlefield and are not yet removed (CR 704.5d).
    pub stray_tokens: Vec<ObjId>,
    /// Emblems in the command zone (CR 114), sources of static abilities.
    pub emblems: Vec<ObjId>,
    /// Planeswalkers whose loyalty ability was activated this turn (CR
    /// 606.3: one per planeswalker per turn).
    pub loyalty_activated: Vec<ObjId>,
    /// Static draw replacements whose effects are happening now ("If you
    /// would draw a card, reveal the top card ... Otherwise, draw a
    /// card.", Enduring Renewal): the draw they make isn't replaced by
    /// the same ability again (CR 614.5). Empty but while one applies.
    pub replacing_draw: Vec<(ObjId, crate::card::AbilityId)>,
    /// "Activate only once each turn" abilities used this turn.
    pub activated_once: Vec<(ObjId, crate::card::AbilityId)>,
    /// "a land and ... a permanent spell of each permanent type from your
    /// graveyard" (`GraveRider::each_type`, Muldrotha): each permission's
    /// permanent types used this turn, as bits of `CardType` (CR 601.3).
    pub grave_types_used: Vec<(ObjId, crate::card::AbilityId, u16)>,
    /// Creature spells cast from the top of a library by a permission with
    /// "that creature enters with an additional +1/+1 counter on it"
    /// (`TopPlayMore::counter`), while they're on the stack.
    pub top_counter_spells: Vec<ObjId>,
    /// Triggered abilities limited each turn (`TurnLimit`): one entry each
    /// time one triggered (`TurnLimit::Triggers`) or its controller did
    /// what it limits (`TurnLimit::Do`) this turn. A new object has a new
    /// id, so it starts fresh (CR 400.7).
    pub limited_this_turn: Vec<(ObjId, crate::card::AbilityId)>,
    /// "it enters with additional counters on it equal to ... the copied
    /// permanent has on it" (Dominion Saboteur): the entering object and
    /// the counters it is to enter with, from its copy choice until it
    /// enters.
    pub copy_counters: Vec<(ObjId, crate::card::CounterKind, u32)>,
    /// "For as long as Lwaxana Troi remains tapped, if a triggered ability
    /// of that creature triggers, that ability triggers an additional
    /// time." (`Effect::TriggerAgainWhileTapped`): (the tapped source, the
    /// creature), dropped as the source untaps; a source that has left
    /// the battlefield is no longer that object (CR 400.7) and counts for
    /// nothing.
    pub trigger_again_links: Vec<(ObjId, ObjId)>,
    /// Abilities of each source resolved this turn, once per resolution
    /// ("if this is the second time this ability has resolved this turn").
    pub resolved_this_turn: Vec<(ObjId, crate::card::AbilityId)>,
    /// While an ability resolves: how many times its source's ability has
    /// resolved this turn, counting this time (0 otherwise).
    pub resolution_number: u8,
    /// While a `TurnLimit::Do` ability resolves: its source and ability,
    /// for its first "you may".
    pub doing_once: Option<(ObjId, crate::card::AbilityId)>,
    /// "Create an X/X ... token, where X is ...": the X `Effect::TokenPtX`
    /// fixed just before, for the next `Effect::CreateToken` (CR 111.3).
    pub token_pt: Option<i32>,
    /// "Activate only once" abilities used (exhaust, CR 702.177a;
    /// power-up, CR 702.193a): never cleared, since the object a new
    /// zone makes is a new object with a new id (CR 400.7).
    pub activated_ever: Vec<(ObjId, crate::card::AbilityId)>,
    /// Modes chosen for "choose one that hasn't been chosen [this turn]"
    /// abilities (`Mode::once`): the source, its ability, the mode, and
    /// whether the entry lapses as the turn ends. A new object has a new
    /// id, so it starts fresh (CR 400.7).
    pub modes_chosen: Vec<(ObjId, crate::card::AbilityId, u8, bool)>,
    /// Creatures declared as attackers this turn (boast, CR 702.142a);
    /// one put onto the battlefield attacking was never declared.
    pub attackers_this_turn: Vec<ObjId>,
    /// Creatures that attacked a battle this turn (CR 310.5: "as long as
    /// it attacked a battle this turn").
    pub battle_attackers_this_turn: Vec<ObjId>,
    /// The creatures each player attacked with during their last turn
    /// ("if it attacked during your last turn").
    pub attacked_last_turn: Vec<(PlayerId, ObjId)>,
    /// Creatures declared as blockers this turn ("that blocked this
    /// turn").
    pub blockers_this_turn: Vec<ObjId>,
    /// Sources that dealt damage this turn ("that dealt damage this
    /// turn"), each once.
    pub dealt_damage_this_turn: Vec<ObjId>,
    /// (source, player) pairs: the source dealt damage to the player this
    /// turn ("target creature that dealt damage to you this turn"), each
    /// once.
    pub damaged_players_this_turn: Vec<(ObjId, PlayerId)>,
    /// The same for combat damage alone ("each nonland permanent ...
    /// whose controller was dealt combat damage by this creature this
    /// turn", Steel Hellkite), each once.
    pub combat_damaged_players_this_turn: Vec<(ObjId, PlayerId)>,
    /// Counters put on permanents this turn, with the player who put them
    /// and whether they were +1/+1 counters ("as long as you've put one or
    /// more +1/+1 counters on this creature this turn"), each once; kept
    /// only with such a card in the pool (`CardPool::HISTORY_COUNTERS`).
    pub counters_put_this_turn: Vec<(ObjId, PlayerId, bool)>,
    /// The Sagas their controller put a lore counter on this turn (as one
    /// entered, as their first main phase began, or by an effect):
    /// "During any turn you put a lore counter on this Saga"
    /// (`PlayUntil::LoreCounterTurns`). Cleared as each turn begins.
    pub lore_put_this_turn: Vec<ObjId>,
    /// The groups of cards resolutions exiled that a delayed trigger they
    /// created counts ("for each of those cards that are still exiled",
    /// `CountExpr::ThoseStillExiled`): the delayed ability's
    /// `trigger_amount` is its group's index plus one.
    pub remembered_exiles: Vec<SmallVec<[ObjId; 4]>>,
    /// Sources that have dealt damage, and whether combat damage, since
    /// they became the objects they are ("as long as it hasn't dealt
    /// damage yet"), each once; kept only with such a card in the pool
    /// (`CardPool::HISTORY_DAMAGE`).
    pub dealt_damage_ever: Vec<(ObjId, bool)>,
    /// Players dealt noncombat damage during the previous turn, one bit
    /// each ("if an opponent was dealt noncombat damage last turn").
    pub noncombat_last_turn: u8,
    /// Players who lost life during the previous turn, one bit each ("if
    /// you lost life last turn").
    pub lost_life_last_turn: u8,
    /// Players who had a creature enter the battlefield under their
    /// control during the previous turn (`TurnEvent::CreatureEntered`),
    /// one bit each ("if you had another creature enter the battlefield
    /// under your control last turn", Ephara, God of the Polis).
    pub creature_entered_last_turn: u8,
    /// Permanents that entered the battlefield this turn, with the player
    /// they entered under the control of ("another Knight entered the
    /// battlefield under your control this turn").
    pub entered_this_turn: Vec<(PlayerId, ObjId)>,
    /// (source, creature) pairs: the source dealt damage to the creature
    /// this turn ("a creature dealt damage by this creature this turn"),
    /// each once.
    pub damaged_by_this_turn: Vec<(ObjId, ObjId)>,
    /// Sources that dealt combat damage to a creature this turn ("if
    /// equipped creature didn't deal combat damage to a creature this
    /// turn", Thirsting Axe), each once.
    pub combat_damaged_creature_this_turn: Vec<ObjId>,
    /// (source, player, amount): the damage each source dealt each player
    /// this turn ("if it has dealt 10 or more damage to that player this
    /// turn", Vessel of the All-Consuming).
    pub damage_to_players_this_turn: Vec<(ObjId, PlayerId, u32)>,
    /// Cards encoded on creatures (CR 702.99b): the exiled card and the
    /// creature, each as the object it was when encoded; an entry lapses
    /// once either has moved (702.99c).
    pub encoded: Vec<(ObjId, ObjId)>,
    /// Phased-out permanents (CR 702.26), with the player they phased out
    /// under and whether they phased out with what they're attached to.
    pub phased_out: Vec<PhasedOut>,
    /// Objects about to enter as a copy until end of turn (Cursed Mirror,
    /// `EntersCopy::until_eot`), with the copiable values they go back
    /// to: a `TempCopy` once they are on the battlefield.
    pub copy_eot_pending: Vec<(ObjId, CardRef, Option<CardRef>, u8)>,
    /// The permanents the last `Effect::PhaseOut` phased out directly, for
    /// an `Effect::NoPhaseIn` after it ("they can't phase in").
    pub last_phased: Vec<ObjId>,
    /// Mounts saddled this turn (CR 702.171b: until end of turn, or until
    /// it leaves the battlefield, which makes it a new object).
    pub saddled: Vec<ObjId>,
    /// (Vehicle or Mount, creature) for each creature tapped to pay a crew
    /// or saddle cost this turn (CR 702.122, 702.171): "creature that
    /// crewed it this turn", "creatures that saddled it this turn". The
    /// pair names the creature as the object it was then; one that has
    /// left the battlefield still counts ("for each creature that crewed
    /// it this turn", Luxurious Locomotive).
    pub crewed: Vec<(ObjId, ObjId)>,
    /// The first timestamp of this turn: a permanent whose timestamp is
    /// not older entered this turn (power-up, CR 702.193a), as a
    /// permanent's timestamp is the time it entered (CR 613.7e).
    pub turn_started_at: Timestamp,
    /// The first timestamp after each player's most recent turn ended
    /// ("entered since your last turn ended", Premature Burial).
    pub last_turn_ended_at: Vec<(PlayerId, Timestamp)>,
    /// X as chosen for spells on the stack (CR 107.3), kept off
    /// `GameObject` so the hot struct stays at 120 bytes.
    pub x_values: Vec<(ObjId, u32)>,
    /// An ability on the stack and the second object of the event that
    /// triggered it (`PendingTrigger::trigger_other`); kept off
    /// `GameObject` like `x_values`, and removed with the ability.
    pub trigger_others: Vec<(ObjId, ObjId)>,
    /// X of the spell each permanent was as it resolved, for its own
    /// enters triggers (CR 107.3m; the permanent's own X is 0). Cleared
    /// at cleanup: such a trigger resolves the turn it triggered.
    pub entered_x: Vec<(ObjId, u32)>,
    /// X of the resolution that made a reflexive ability trigger ("You
    /// may pay {X}. When you do, ..."), by the pending trigger's
    /// timestamp, for the ability's X once it is on the stack.
    pub reflexive_x: Vec<(Timestamp, u32)>,
    /// What the resolution that made a reflexive ability trigger
    /// sacrificed or otherwise moved ("You may sacrifice another
    /// creature. When you do, ... equal to that creature's power"), by
    /// the pending trigger's timestamp: the ability's "this way" record
    /// once it is on the stack (`paid_costs`).
    pub reflexive_moved: Vec<(Timestamp, Vec<Moved>)>,
    /// The objects of the batch a pending "one or more ..." trigger
    /// triggered on (CR 603.2c), by the pending trigger's timestamp, for
    /// an ability naming them (`Recipient::BatchKept`: "put them onto the
    /// battlefield tapped"); moved to `stack_batches` as it goes on the
    /// stack. Empty unless such an ability triggered.
    pub batch_kept: Vec<(Timestamp, Vec<ObjId>)>,
    /// Those objects, by the stack object of the ability: the
    /// resolution's `ThisWayLog::batch`.
    pub stack_batches: Vec<(ObjId, Vec<ObjId>)>,
    /// The Aura or Equipment that granted a pending triggered ability
    /// naming it (`Recipient::Granter`), by the pending trigger's
    /// timestamp; moved to `granters` as it goes on the stack.
    pub pending_granters: Vec<(Timestamp, ObjId)>,
    /// The granter of each ability on the stack that names it, keyed by
    /// the stack object: the resolution's `ThisWayLog::granter`. Empty
    /// unless a card with such an ability is in the game.
    pub granters: Vec<(ObjId, ObjId)>,
    /// Ninjutsu abilities on the stack (CR 702.49c): the card to enter
    /// attacking, and what the creature returned for the cost was
    /// attacking.
    pub ninjutsu: Vec<(ObjId, Target)>,
    /// Spells being cast for their harmonize cost (CR 702.180a), the
    /// creature chosen to tap, and its power then: the generic mana the
    /// cost is reduced by.
    pub harmonized: Vec<(ObjId, ObjId, u32)>,
    /// Spells being cast and the hand cards chosen for their "you may
    /// exile any number of white cards from your hand" additional cost
    /// (`CardDef::hand_exile_less`), exiled as the costs are paid.
    pub hand_exile_picks: Vec<(ObjId, ObjId)>,
    /// Spells being cast or on the stack and how many of their Phyrexian
    /// mana symbols the caster chose to pay with life (CR 601.2b): for
    /// compleated (CR 702.150a). Kept from the choice until the spell
    /// leaves the stack; a spell paying none is dropped once paid.
    pub phyrexian_life: Vec<(ObjId, u8)>,
    /// Bargained spells being cast (CR 702.166a) and the permanent to
    /// sacrifice as their costs are paid.
    pub bargains: Vec<(ObjId, ObjId)>,
    /// How spells and abilities on the stack divide damage or counters
    /// among their targets (CR 601.2d), in target order from the variable
    /// group's first target; kept off `GameObject` like `x_values`.
    pub divisions: Vec<(ObjId, Vec<u32>)>,
    /// Creatures paired by soulbond (CR 702.95b), each pair once.
    pub pairs: Vec<(ObjId, ObjId)>,
    /// Spells with cards spliced onto them (CR 702.47a), kept off
    /// `GameObject` like `x_values`.
    pub splices: Vec<Spliced>,
    /// Goaded creatures and who goaded them (CR 701.15a), until that
    /// player's next turn; the creature's "attacks each combat if able"
    /// is an ordinary until-your-next-turn effect, this list the
    /// requirement to attack a player other than the goader (701.15b).
    pub goads: Vec<(ObjId, PlayerId)>,
    pub turn_number: u32,
    /// Spells and abilities that have resolved this turn; at
    /// `MAX_RESOLUTIONS_PER_TURN` the game is a draw.
    pub resolutions_this_turn: u32,
    /// Generic mana the next spell each player casts this turn costs less
    /// ("the next spell you cast this turn costs {1} less to cast"), by
    /// player index like `spells_this_turn`; zero in most games.
    pub next_spell_less: [u16; 4],
    /// "The next red or green creature spell you cast this turn can be
    /// cast without paying its mana cost" (`Effect::NextSpellFree`): the
    /// player and the spells' filter, and whether it lasts the turn
    /// (`Effect::SpellsFreeThisTurn`: "Until end of turn, you may cast
    /// spells from your hand without paying their mana costs.") rather than
    /// being used up; empty in most games.
    pub next_spell_free: Vec<(PlayerId, crate::card::ObjFilter, bool)>,
    /// "You may play a card you own from outside the game this turn."
    /// (Wish; `Effect::OutsidePlayThisTurn`): one entry for each such
    /// permission, used up by the card played and ending with the turn.
    pub outside_plays: Vec<PlayerId>,
    /// Players (by index bit) whose next spell this turn can't be
    /// countered (`Effect::NextSpellUncounterable`); zero in most games.
    pub next_uncounterable: u8,
    /// Keywords spells on the stack gained ("That spell gains deathtouch
    /// and lifelink", `Effect::SpellGains`): the spell and what it gained,
    /// for as long as it is that object (CR 400.7); emptied each turn.
    pub spell_gains: Vec<(ObjId, crate::card::KeywordSet)>,
    /// +1/+1 counters spells on the stack will enter with ("that creature
    /// enters with an additional +1/+1 counter on it",
    /// `Effect::SpellEntersWith`): the spell and how many; emptied each
    /// turn.
    pub spell_counters: Vec<(ObjId, u32)>,
    /// Bloodthirst spells on the stack gained ("it gains bloodthirst 3",
    /// `Effect::SpellBloodthirst`): the spell and N; emptied each turn.
    pub spell_bloodthirst: Vec<(ObjId, u32)>,
    /// "Artifact spells you cast this turn cost {1} less to cast", "The
    /// next noncreature spell you cast this turn has affinity for
    /// artifacts" (`Effect::SpellsThisTurn`); empty in most games.
    pub turn_spell_changes: Vec<TurnSpellChange>,
    /// Total mana each player has spent to cast spells this turn (expend,
    /// CR 700.14), and what it was before their latest spell was paid
    /// for: "Whenever you expend 4" triggers on the spell that crosses 4.
    pub mana_spent_this_turn: [u16; 4],
    pub mana_spent_before_cast: [u16; 4],
    /// "Target creature blocks this creature this turn if able": (blocker,
    /// attacker) requirements for this turn (CR 509.1c).
    pub block_demands: Vec<(ObjId, ObjId)>,
    /// "Target creature can't block this creature this turn": (blocker,
    /// attacker) restrictions for this turn (CR 509.1b).
    pub block_bans: Vec<(ObjId, ObjId)>,
    /// Permanents that can't be regenerated this turn (CR 701.15).
    pub no_regen: Vec<ObjId>,
    /// Creatures that assign no combat damage this turn (CR 510.1a).
    pub no_combat_damage: Vec<ObjId>,
    /// Those creatures as they last existed (CR 700.4): the object they
    /// were, their controller, and their characteristics, for "for each
    /// Zubera that died this turn". Empty, unallocated, on most turns.
    /// Each creature that died this turn: its controller, its last
    /// characteristics, and whether it was a token ("nontoken creature").
    pub died_this_turn: Vec<(ObjId, PlayerId, Characteristics, bool)>,
    /// The permanents sacrificed this turn as they last existed, with the
    /// player who sacrificed them, for "if you've sacrificed a Food this
    /// turn" (CR 701.21). Empty, unallocated, on most turns.
    pub sacrificed_this_turn: Vec<(ObjId, PlayerId, Characteristics)>,
    /// The players who dealt combat damage to a player this turn with a
    /// creature of each prowl card's creature types (CR 702.76a), kept
    /// only with a prowl card in the pool.
    pub prowl_damage: Vec<(PlayerId, crate::card::Subtype)>,
    /// What happened as permanents entered, for their later abilities:
    /// what each devoured (CR 702.82c), whether tribute was paid (CR
    /// 702.104b). Keyed by the permanent; pruned as turns begin once it
    /// has left the battlefield.
    pub enter_notes: Vec<(ObjId, EnterNote)>,
    /// Cards with mayhem discarded this turn, as the graveyard objects
    /// they became (castable for their mayhem cost until the turn ends).
    pub mayhem_discarded: Vec<ObjId>,
    /// Graveyard cards given flashback until end of turn
    /// (`Effect::GrantFlashback`), castable for their mana cost while
    /// they stay there.
    pub granted_flashback: Vec<ObjId>,
    /// Of `granted_flashback`, the cards whose flashback cost is {0}
    /// ("gains flashback {0} until end of turn"): cast without paying
    /// their mana costs (`AltCast::Free`, with flashback).
    pub granted_flashback_free: Vec<ObjId>,
    /// Graveyard cards given "You may cast this card from your graveyard"
    /// until end of turn (`Effect::GrantGraveyardCast`), castable for their
    /// costs while they stay there and not exiled as they leave the stack.
    pub granted_graveyard_cast: Vec<ObjId>,
    /// Graveyard cards given harmonize until end of turn, castable for
    /// their mana cost (as their harmonize cost) while they stay there.
    pub granted_harmonize: Vec<ObjId>,
    /// Graveyard cards given embalm until end of turn, its cost their
    /// mana cost (CR 702.128a; `CardPool::embalm_grant`), while they stay
    /// there.
    pub granted_embalm: Vec<ObjId>,
    /// The spells cast this turn, by caster ("if you've cast a noncreature
    /// spell this turn"); inline, so copying the state rarely allocates.
    /// Read through `casts_this_turn`, which adds `cast_as`.
    pub cast_this_turn: SmallVec<[CastRecord; 4]>,
    /// The spells cast this game, by caster and card, kept only with a
    /// card in the pool that reads it (`CardPool::HISTORY_CAST_NAMES`;
    /// "you've cast another spell named Approach of the Second Sun this
    /// game").
    pub cast_this_game: Vec<(PlayerId, crate::card::CardRef)>,
    /// The spells of `cast_this_turn` (by position) whose characteristics
    /// or mana value on the stack differed from their card's printed ones
    /// (CR 601.2i, 608.2h: a creature spell Leyline of Transformation gave
    /// a type, a spell cast transformed with its front face's mana value,
    /// CR 712.8c, a spell with X, CR 202.3e): those values, as the spell
    /// last existed on the stack. Empty in almost every game.
    pub cast_as: Vec<(u16, Characteristics, u32)>,
    /// More of what happened this turn, reset as each turn begins.
    pub turn_log: TurnLog,
    /// The monarch, the initiative, day and night, speed, the Ring, and
    /// dungeons.
    pub desig: Designations,
    /// Casting from exile's bookkeeping, boxed: most games never need it,
    /// and the state is copied for every mid-event snapshot.
    pub exile_casts: Option<Box<ExileCasts>>,
    /// Suspended cards in exile, so upkeeps skip the scan without any.
    pub suspended_count: u32,
    /// Cards in graveyards with a triggered ability that works there
    /// (CR 113.6k), so trigger detection skips the graveyards without any.
    pub graveyard_trigger_cards: u32,
    /// Cards in graveyards with a static ability that works there
    /// (`CardDef::graveyard_statics`), so the layer system skips the
    /// graveyards without any.
    pub graveyard_static_cards: u32,
    /// Cards in exile with a triggered or activated ability that works
    /// there (`CardDef::exile_works`), so trigger detection and priority
    /// skip exile without any.
    pub exile_works_cards: u32,
    /// Cards with dredge in the game, in any zone (CR 702.52): with any,
    /// a draw may ask whether to dredge instead.
    pub dredge_cards: u32,
    /// Cards in the game, in any zone, whose additional or alternative
    /// cost takes several permanents of the caster's choice
    /// (`CardDef::picks_many_cost`): casting one asks which as it is
    /// paid.
    pub pick_cost_cards: u32,
    /// Cards in the game with an "As this enters, choose ..." ability, or
    /// Auras (CR 303.4f: one put onto the battlefield without resolving
    /// asks what it enchants): with any, every way onto the battlefield
    /// may ask a question.
    pub enters_choice_cards: u32,
    /// Cards in the game with "If this would be put into a graveyard from
    /// anywhere, ..." (Legacy Weapon): with another replacement in play
    /// their move to a graveyard asks which applies first, wherever the
    /// card is.
    pub own_graveyard_replacers: u32,
    /// Whether a shield counter has been put on a permanent this game
    /// (CR 122.1c; never cleared): with one, another replacement of
    /// damage or destruction may meet the counter's.
    pub shield_counters: bool,
    /// Whether a keyword counter for a triggered keyword (an exalted
    /// counter, CR 122.1b) has been put on a permanent this game (never
    /// cleared): with one, trigger detection looks at every permanent's
    /// keywords, as it does once abilities may have been granted.
    pub trigger_counters: bool,
    /// How many times a permanent has become prepared this game (CR
    /// 722.3a), never decreased: with none, priority skips looking for
    /// prepared permanents.
    pub prepared_ever: u32,
    pub spells_last_turn: [u8; 4],
    pub active_player: PlayerId,
    pub starting_player: PlayerId,
    pub step: Step,
    pub priority: PlayerId,
    pub consecutive_passes: u8,
    pub players: Vec<PlayerState>,
    pub objects: SlotMap<ObjId, GameObject>,
    pub battlefield: Vec<ObjId>,
    /// Index 0 is the bottom; the last element is the top.
    pub stack: Vec<ObjId>,
    pub combat: Option<CombatState>,
    pub effects: Vec<ContinuousEffect>,
    /// Replacement and prevention effects from resolved spells (CR 614.3).
    pub replacements: Vec<ReplacementEffect>,
    /// "Can't" effects from resolved spells (CR 614.17).
    pub rules: Vec<RuleEffect>,
    /// "Target player can't play lands this turn": until end of turn.
    pub player_rules: Vec<PlayerRuleEffect>,
    /// Spell bans from resolved effects (`Effect::CastBan`); empty in
    /// most games.
    pub cast_bans: Vec<CastBanEffect>,
    /// "You can cast only one more spell this turn." (`Effect::OneMoreSpell`):
    /// each player and the number of spells they may have cast this turn;
    /// emptied each turn.
    pub cast_caps: Vec<(PlayerId, u32)>,
    /// "Until your next turn, your opponents can't cast spells with the
    /// chosen name." (`Effect::BanChosenName`): until that player's next
    /// turn begins (CR 611.2b).
    pub name_rules: Vec<NameRule>,
    /// Players controlled by other players (CR 723), pending or during
    /// their turn.
    pub player_control: Vec<PlayerControl>,
    /// "Until your next turn, your opponents can't cast spells from
    /// anywhere other than their hands." (Avatar's Wrath): the players
    /// whose opponents can't, until each one's next turn begins.
    pub hand_only_casts: Vec<PlayerId>,
    /// (attacking player, attacked player) pairs this turn: a player
    /// attacked, or a planeswalker they control was (Sandswirl
    /// Wanderglyph's "each opponent who attacked you or a planeswalker
    /// you control this turn").
    pub attacked_this_turn: Vec<(PlayerId, PlayerId)>,
    /// "They can't attack you or planeswalkers you control this turn.":
    /// (attacking player, protected player) pairs until end of turn.
    pub attack_bans: Vec<(PlayerId, PlayerId)>,
    /// "Target creature can't be the target of spells or abilities your
    /// opponents control this turn" (`Effect::CantBeTargeted`): the
    /// permanent, the effect's controller, and what can't target it;
    /// until end of turn. Empty in almost every game.
    pub untargetable: Vec<(ObjId, PlayerId, crate::card::TargetBan)>,
    /// Keywords players gained (`PlayerGrant`).
    pub player_grants: Vec<PlayerGrant>,
    /// Players who may activate loyalty abilities of their planeswalkers
    /// matching the filter any time they could cast an instant, until end
    /// of turn (`Effect::LoyaltyAnyTime`).
    pub loyalty_any_time: Vec<(PlayerId, crate::card::ObjFilter)>,
    /// Players who may activate the loyalty abilities of their
    /// planeswalkers matching the filter twice this turn rather than only
    /// once (`Effect::LoyaltyTwice`, CR 606.3).
    pub loyalty_twice: Vec<(PlayerId, crate::card::ObjFilter)>,
    /// Planeswalkers that may activate one more loyalty ability this turn
    /// "as though none of its loyalty abilities have been activated this
    /// turn" (`Effect::LoyaltyAgain`, The Chain Veil), once per entry.
    pub loyalty_again: Vec<ObjId>,
    /// Battlefield objects whose definition has a replacement or
    /// prevention ability, so that events on plain boards cost nothing.
    pub replacement_sources: u32,
    /// Cards the active player had drawn this turn as their draw step
    /// began, so "except the first one you draw in each of your draw
    /// steps" (Bard, King of Dale) knows the first (CR 504.1).
    pub drawn_before_draw_step: u32,
    /// Battlefield objects whose definition has a control-changing static
    /// ability (Control Magic), and stored effects with a control part;
    /// `sync_control` does nothing while both are zero.
    pub control_sources: u32,
    pub control_effects: u32,
    /// Permanents that entered under the control of a player other than
    /// their owner (a stolen permanent spell, a creature card returned
    /// "under your control", CR 110.2a): `sync_control` starts each from
    /// that player, not the owner. Stale entries are dropped there.
    pub entered_under: Vec<(ObjId, PlayerId)>,
    /// Spells on the stack an effect made a color ("Target instant or
    /// sorcery spell becomes the color of your choice.", Vodalian Mystic):
    /// `characteristics` reads it for a spell (effects apply only on the
    /// battlefield there). Stale entries are dropped as one is added.
    pub spell_colors: Vec<(ObjId, ColorSet)>,
    /// A control source or effect just went away: the next `sync_control`
    /// must run even though the counts say nothing applies.
    pub control_dirty: bool,
    /// Legendary permanents on the battlefield, for the legend rule's
    /// snapshot gate (see `may_need_mid_decision`).
    pub legendary_count: u32,
    /// An effect or static ability has named a permanent or made it
    /// legendary in this game (`Modification::SetName`, `AddSupertype`;
    /// `DefFlags::has_renames`): names and the legend rule then read
    /// characteristics. Never cleared: such an effect can outlast its
    /// source (Origin of Spider-Man).
    pub renamed: bool,
    /// Battlefield objects whose definition has a token-creation
    /// replacement that may ask (`DefFlags::has_token_copies`): creating
    /// tokens may then need a mid-event decision.
    pub token_copy_sources: u32,
    /// Battlefield objects whose definition has or grants "can't be
    /// sacrificed" (`DefFlags::has_cant_sac`).
    pub cant_sac_sources: u32,
    /// Battlefield objects whose definition has an activated ability, so
    /// that listing a player's options costs nothing extra without any.
    pub activated_sources: u32,
    /// Battlefield objects whose definition has a life-dependent CDA, so
    /// that life changes bump `cversion` only when one is in play.
    pub life_cda_sources: u32,
    /// Battlefield permanents with a static ability whose condition looks
    /// at tapped permanents (see `DefFlags::TAP_STATIC`).
    pub tap_static_sources: u32,
    /// Battlefield permanents with a static ability changing spell costs.
    pub cost_change_sources: u32,
    /// Battlefield permanents with a restricted mana ability (CR 106.6),
    /// so payment looks for such sources only when one is in play.
    pub restricted_mana_sources: u32,
    /// Restricted mana in players' pools (CR 106.6), one entry per mana:
    /// "Add two mana in any combination of colors. Spend this mana only to
    /// cast legendary spells." It is not in `PlayerState::mana_pool`;
    /// payment offers each unit as a source where its restriction allows
    /// (see the engine's `restricted_sources`), and it empties with the
    /// pool (CR 500.4). Empty in almost every game.
    pub restricted_pool: Vec<RestrictedMana>,
    /// Riders of the restricted mana the payment being made has spent
    /// (`RestrictedMana::rider`), for the spell being cast to trigger.
    pub spent_riders: Vec<(PlayerId, ManaRider)>,
    /// The payment being made has spent mana whose restriction says "and
    /// that spell can't be countered" (`SpendWays::UNCOUNTERABLE`).
    pub spent_uncounterable: bool,
    /// Spells cast with such mana (Cavern of Souls): they can't be
    /// countered. Emptied as steps end, when the stack is empty.
    pub uncounterable_spells: Vec<ObjId>,
    /// Battlefield permanents with a triggered mana ability (CR 605.1b,
    /// `DefFlags::MANA_TRIGGER`): tapping for mana and payment look for
    /// them only then.
    pub mana_trigger_sources: u32,
    /// Delayed triggered mana abilities lasting until end of turn ("Until
    /// end of turn, whenever a player taps an Island for mana", High
    /// Tide), counted in `mana_trigger_sources` too until the cleanup step
    /// ends them.
    pub eot_mana_triggers: u32,
    /// The mana the permanent whose triggered mana abilities are
    /// resolving was just tapped for (`Effect::AddManaProduced`: "one
    /// mana of any type that land produced").
    pub tapped_produced: crate::mana::ManaPool,
    /// Battlefield permanents with a static ability reading this turn's
    /// history or step (`DefFlags::TURN_STATIC`).
    pub turn_static_sources: u32,
    /// Battlefield permanents with a state trigger
    /// (`DefFlags::STATE_TRIGGER`, CR 603.8).
    pub state_trigger_sources: u32,
    /// Battlefield permanents with ascend, start your engines!, or
    /// becoming day as they enter (`DefFlags::MARKS`): state-based
    /// actions look for them only then.
    pub mark_sources: u32,
    /// Permanents with banding (CR 702.22): combat looks for bands only
    /// while there are some.
    pub banding_sources: u32,
    /// Battlefield permanents with an attack or block condition
    /// (`DefFlags::ATTACK_RULE`): declarations check them only then.
    pub attack_rule_sources: u32,
    /// Face-down permanents on the battlefield, so listing options skips
    /// the turn-face-up check without any.
    pub face_down_count: u32,
    /// Permanents an effect turned face down (Ixidron; CR 708.2): one
    /// that wasn't manifested or cloaked turns face up only by its morph
    /// or disguise cost, not its mana cost (CR 701.34a, 701.58b). The ids
    /// go stale as the permanents leave (a new object, CR 400.7).
    pub turned_face_down: Vec<ObjId>,
    /// Room permanents on the battlefield (CR 709.5): priority looks for
    /// locked doors to unlock only when there are any.
    pub room_count: u32,
    /// Permanents on the battlefield that let their controller play from
    /// the top of the library or reveal it (`DefFlags::TOP_PLAY`):
    /// priority and the views look only when there are any.
    pub top_play_sources: u32,
    /// Permanents on the battlefield with a static ability reading the
    /// top card of a library (`DefFlags::TOP_STATIC`): the characteristics
    /// cache then keys on the library tops (`top_key`).
    pub top_static_sources: u32,
    /// Permanents on the battlefield with a static ability that gives
    /// spells and cards off the battlefield types
    /// (`Modification::OffBattlefieldToo`, `DefFlags::ZONE_TYPES`): 0 in
    /// almost every game, and then `base_characteristics` stays a plain
    /// copy of the printed values.
    pub zone_type_sources: u32,
    /// Permanents on the battlefield with a static ability that changes
    /// types, subtypes or colors (`DefFlags::TYPE_STATICS`): a permanent
    /// about to enter is then judged through the layers as it would exist
    /// on the battlefield (CR 614.12, `entering_characteristics`).
    pub type_static_sources: u32,
    /// Permanents on the battlefield with a static ability reading the
    /// cards their controller owns in exile (`DefFlags::EXILE_STATIC`):
    /// moves into and out of exile then bump the characteristics cache.
    pub exile_static_sources: u32,
    /// Permanents on the battlefield with a static ability reading the
    /// number of cards in a library (`DefFlags::LIBRARY_STATIC`): moves
    /// into and out of libraries then bump the characteristics cache.
    pub library_static_sources: u32,
    /// Permissions to play from the top of a library until end of turn
    /// (`Effect::TopPermission`), by player.
    pub top_grants: Vec<(PlayerId, crate::card::TopPlay)>,
    /// Permissions to cast spells from a graveyard until end of turn
    /// (`Effect::GraveCastTurn`): the player, the cards, the rider.
    pub grave_turn_grants: Vec<(PlayerId, crate::card::ObjFilter, crate::card::GraveRider)>,
    /// Spells being cast or on the stack that a permission to cast from a
    /// graveyard let be cast (`GrantedWay::Cast`, `Effect::GraveCastTurn`),
    /// with its rider: its cost is paid with the spell's, and a finality
    /// counter put on the permanent it becomes.
    pub grave_cast_spells: Vec<(ObjId, crate::card::GraveRider)>,
    /// Each player's starting life total (CR 103.4): the game's, or 20
    /// for a prepared position.
    pub starting_life: i32,
    /// Permanents on the battlefield with an activated ability another
    /// player may activate (`DefFlags::FOREIGN_ACTIVATED`): priority looks
    /// at other players' permanents only when there are any.
    pub foreign_activated_sources: u32,
    /// Battlefield permanents with a cast trigger "using mana produced by
    /// this" (`DefFlags::MANA_FROM_WATCH`): payment records its sources
    /// only then.
    pub mana_from_watchers: u32,
    /// Battlefield permanents whose abilities from the cards exiled with
    /// them may be activated only once each turn (`CardDef::granted_once`,
    /// Locus of Enlightenment): mana sources and payment check
    /// `GameState::once_granted` only then.
    pub granted_once_sources: u32,
    /// The permanents tapped for mana (or whose mana abilities were
    /// activated) while the last spell whose payment was recorded was
    /// paid for, with that spell (null while it is paid for); only while
    /// `mana_from_watchers` is nonzero. "Whenever you cast a permanent
    /// spell using mana produced by Tecutlan".
    pub cast_sources: Vec<(ObjId, ObjId)>,
    /// Keywords effects gave permanent spells until end of turn ("If that
    /// mana is spent on a creature spell, it gains haste until end of
    /// turn."), with each effect's source and controller: the permanent
    /// the spell becomes gets them as it enters. Cleared as the turn ends.
    /// The last field: for as long as the permanent is that object ("it
    /// gains haste", Hall of the Bandit Lord), not until end of turn.
    pub spell_grants: Vec<(ObjId, crate::card::KeywordSet, ObjId, PlayerId, bool)>,
    /// Sagas with chapter abilities on the battlefield (CR 714): the
    /// precombat main phase and state-based actions look for them only
    /// when there are any.
    pub saga_count: u32,
    /// Battlefield permanents with a player-level static ability
    /// (`AbilityDef::PlayerStatic`): land plays, player targeting, and
    /// casting look for them only when there are any.
    pub player_static_sources: u32,
    /// Player-level static abilities an effect has granted to a permanent
    /// ("he ... gains \"You may play lands from your graveyard\"", Nog,
    /// Ambitious Cadet), counted for good as each is granted (each also
    /// counts in `player_static_sources`): `player_statics_of` looks past
    /// printed abilities only while there are any.
    pub granted_player_statics: u32,
    /// State-triggered abilities an effect has granted to a permanent
    /// ("It gains \"When you don't control a legendary Vampire, exile
    /// this creature.\"", Olivia, Crimson Bride), counted for good as
    /// each is granted (each also counts in `state_trigger_sources`):
    /// `check_state_triggers` looks past printed abilities only while
    /// there are any (CR 603.8).
    pub granted_state_triggers: u32,
    /// Battlefield permanents with a permission to play exiled cards by a
    /// counter on them (`DefFlags::COUNTER_PLAY`): offers walk the exile
    /// zones for such cards only while there are any.
    pub counter_play_sources: u32,
    /// Spells on the stack to be exiled with a counter as they resolve,
    /// instead of going to the graveyard (`Effect::ExileWithCounter` with
    /// `on_resolve`, CR 608.2n).
    pub exile_on_resolve: Vec<(ObjId, crate::card::CounterKind)>,
    /// A cast just undone (CR 726) and the state version then: it is not
    /// offered again until something changes, so an agent can't loop on it.
    pub undone_cast: Option<(ObjId, u64)>,
    /// Activated abilities granted to cards in exile, each with its card
    /// ("That nonland card gains \"Exile a card from your hand: ...
    /// Activate only during your turn and only if this card is
    /// exiled.\"", Q, Stacking the Deck): offered to the card's owner at
    /// priority while it stays exiled (a card leaving exile is a new
    /// object, CR 400.7, and its entries are dropped as others are added).
    pub exile_abilities: Vec<(ObjId, crate::card::AbilityId)>,
    /// Battlefield permanents with a static ability granting abilities,
    /// plus grants made this turn by effects: while nonzero, any permanent
    /// may have activated or triggered abilities its definition lacks.
    pub grant_sources: u32,
    /// Of `grant_sources`, those whose grant could be a triggered ability
    /// (`DefFlags::grants_triggers`): trigger detection reads them.
    pub trigger_grant_sources: u32,
    pub eot_grants: u32,
    /// Grants made with a duration longer than the turn ("until your next
    /// turn", "for as long as ..."): `eot_grants` starts each turn here.
    pub lasting_grants: u32,
    /// The duration a resolving `Effect::Lasting` gives the effects it
    /// creates in place of "until end of turn" (CR 611.2b).
    pub lasting: Option<crate::card::Lasting>,
    /// Effects whose duration is linked to an object
    /// (`Duration::linked`): while nonzero the state-based actions end
    /// those whose object left, untapped, or changed control.
    pub linked_durations: u32,
    /// Effects created "until end of combat" (`Duration::UntilEndOfCombat`)
    /// since the last combat phase ended: nonzero means the end of combat
    /// has some to expire.
    pub combat_durations: u32,
    pub mid: MidDecision,
    pub lki: IdMap<LastKnown>,
    /// What the resolving spell or ability has done so far, for "this
    /// way" (`ThisWayCond`); `None` outside a resolution, so zone changes
    /// then record nothing.
    pub this_way: Option<ThisWayLog>,
    /// The sacrifices and discards paid as costs of spells and abilities
    /// on the stack (CR 601.2h, 602.2b), keyed by the stack object: what
    /// "the sacrificed creature" refers to as it resolves.
    pub paid_costs: Vec<(ObjId, Vec<Moved>)>,
    /// Permanents exiled this turn as a craft cost's materials, as they
    /// were on the battlefield (`TriggerSpec::ExiledWhileCrafting`).
    pub craft_exiled: Vec<ObjId>,
    /// Spells being cast by a permanent's permission to cast the cards
    /// exiled with it that adds "by removing N counters from among
    /// creatures you control" (`PlayExiledMore::remove`), and N.
    pub exile_cast_costs: Vec<(ObjId, u8)>,
    /// Cards exiled by a permanent's ability for its linked ability's "the
    /// exiled card" (CR 607.2a), or until it leaves the battlefield (CR
    /// 610.3); see `Effect::ExileLinked`. Empty on most boards: zone
    /// changes check it only when it isn't.
    pub linked_exiles: Vec<LinkedExile>,
    /// The cards delve exiled while paying for the spell being cast (CR
    /// 702.66a), linked to it once the payment is done ("each instant and
    /// sorcery card exiled with it", Murktide Regent, CR 607.2a). Empty
    /// except during a delve payment.
    pub delve_exiled: Vec<ObjId>,
    /// Melded permanents (CR 712.4a) and the other card that represents
    /// each, kept in exile while melded; it goes where the permanent goes
    /// as it leaves the battlefield (CR 712.21). Empty on most boards:
    /// zone changes check it only when it isn't.
    pub melded: Vec<(ObjId, ObjId)>,
    /// Merged permanents (CR 730.2, mutate) and copies of them. Empty on
    /// most boards: zone changes, copies and the layers check it only
    /// when it isn't.
    pub merged: Vec<Merged>,
    /// Copy effects with a duration ("becomes a copy of ... until end of
    /// turn"): the permanent, the definition and `except` it had before,
    /// the definition the copy gave it, and when it ends (with the
    /// player for "until your next turn").
    pub temp_copies: Vec<TempCopy>,
    /// While an ability of a permanent whose card refers to "cards exiled
    /// with" it resolves (`CardDef::links_exile`): that permanent, so what
    /// the resolution exiles is linked to it (CR 607.2a).
    pub linking: Option<ObjId>,
    /// The mana spent to cast spells whose text asks about it (CR
    /// 601.2h; `CardDef::spent`), keyed by the spell and then by the
    /// permanent it became ("if {B} was spent to cast it"). Kept until the
    /// turn ends, for intervening "if"s that resolve after the permanent
    /// left.
    pub spent_mana: Vec<(ObjId, SpentMana)>,
    /// The creatures tapped for convoke (CR 702.51a) to cast spells with
    /// convoke of their own, keyed by the spell and then by the permanent
    /// it became ("each creature that convoked it", CR 702.51c); kept
    /// until the turn ends.
    pub convoked: Vec<(ObjId, SmallVec<[ObjId; 4]>)>,
    /// Activated abilities on the stack whose source their own costs
    /// moved ("{T}, Sacrifice this: draw a card at the beginning of the
    /// next upkeep"): `Recipient::Source` still follows it, as before
    /// (`EffectCtx::source_left` is for a source gone in response).
    pub cost_moved_source: Vec<ObjId>,
    /// While a payment is being recorded, what it has spent so far.
    pub spending: Option<SpentMana>,
    /// Battlefield permanents with a condition on the mana spent to cast
    /// the spell that triggers them (`DefFlags::watches_spent`): while
    /// nonzero, every cast records what was spent.
    pub spent_watchers: u32,
    /// Battlefield permanents with valiant (`DefFlags::has_valiant`):
    /// while nonzero, targeting records `targeted_by_controller`.
    pub valiant_watchers: u32,
    /// Battlefield permanents with `DefFlags::has_object_firsts`: while
    /// nonzero, `object_events` is kept.
    pub object_first_watchers: u32,
    /// Battlefield permanents with `DefFlags::watches_player_targets`:
    /// while nonzero, targeting a player emits `Event::PlayerTargeted`.
    pub player_target_watchers: u32,
    /// Battlefield permanents with `DefFlags::denies_counters`: while
    /// nonzero, putting counters on a permanent checks for
    /// `Keyword::CantHaveCounters`.
    pub counter_deniers: u32,
    /// An "As this enters, choose ..." choice made early, while its own
    /// "enters with a counter for each creature of the chosen type"
    /// replacement was counting (CR 614.12: the choice comes first): the
    /// zone change uses it instead of asking again (Banner of Kinship).
    pub entering_chosen: Option<(ObjId, Chosen)>,
    /// Equipment state-based actions unattached this turn, with what it
    /// was attached to (CR 704.5n): "attach an Equipment that was attached
    /// to Zack Fair" after Zack Fair was sacrificed.
    pub unattached_from: Vec<(ObjId, ObjId)>,
    /// While a delayed trigger is matched against an event: its source and
    /// what its creator chose (`DelayedTrigger::chosen`), read by
    /// `with_source_chosen`.
    pub watch_chosen: Option<(ObjId, Chosen)>,
    /// How many times each object became tapped or had counters put on it
    /// this turn ("if it's the first time that creature has become tapped
    /// this turn", `Condition::FirstTime`).
    pub object_events: Vec<(ObjId, crate::card::ObjEvent, u16)>,
    /// Permanents that became the target of a spell or ability their
    /// controller controlled this turn (valiant's "for the first time
    /// each turn"), recorded only while `valiant_watchers` is nonzero.
    pub targeted_by_controller: Vec<ObjId>,
    /// Triggered abilities waiting to be put on the stack (CR 603.3).
    pub pending_triggers: Vec<PendingTrigger>,
    /// Delayed triggered abilities waiting for their event (CR 603.7).
    pub delayed_triggers: Vec<DelayedTrigger>,
    /// A permanent with a "When the chosen creature leaves the
    /// battlefield" trigger and the permanent its "choose a creature ..."
    /// chose (Zenos yae Galvus); empty in most games.
    pub chosen_links: Vec<(ObjId, ObjId)>,
    /// Paradigm spells that have resolved (CR 702.192a): their controller,
    /// the card, and the exiled card that is the source of the delayed
    /// trigger copying it (the copy is made even if that card has left
    /// exile).
    pub paradigms: Vec<(PlayerId, crate::card::CardRef, ObjId)>,
    /// Epic spells that have resolved (CR 702.50a): what each copy of one
    /// copies, its controller unable to cast spells for the rest of the
    /// game; empty in most games.
    pub epics: Vec<EpicSpell>,
    /// Battlefield objects whose definition has a triggered ability, so
    /// that events on trigger-free boards cost nothing to detect over.
    pub trigger_sources: u32,
    /// Set during a batch of simultaneous zone changes: the battlefield as
    /// it was before the batch (CR 603.10a).
    pub lookback: Option<Vec<Lookback>>,
    pub rng: ChaCha8Rng,
    pub next_timestamp: Timestamp,
    /// The first timestamp of the current event (CR 603.2c): a "one or
    /// more" trigger waiting with an earlier one triggered on an earlier
    /// event and isn't joined. Each effect of a resolution and each pass
    /// of state-based actions starts one.
    pub batch_from: Timestamp,
    /// Batched triggers ("one or more ... enter") whose condition must
    /// hold for every object of the batch ("if none of them were cast",
    /// `StaticCondition::NoManaSpent`) and failed for one: the ability, its
    /// source, and the batch's `batch_from`. Empty in most games.
    pub failed_batches: Vec<(crate::card::AbilityId, ObjId, Timestamp)>,
    pub flow: Flow,
    /// Set when a cleanup step must repeat (CR 514.3a).
    pub cleanup_repeat: bool,
    /// Set by a resolving "End the turn." (CR 724.1): once the resolution
    /// is over, the game skips to the cleanup step.
    pub end_turn: bool,
    /// Extra turns to come (CR 500.7), the next last: each player takes
    /// them directly after the current turn, the most recently created
    /// first.
    pub extra_turns: Vec<PlayerId>,
    /// The extra turns (by their place in `extra_turns`) during which
    /// power-up abilities can't be activated (Kang the Conqueror).
    pub no_powerup_extra: Vec<usize>,
    /// "During that turn, power-up abilities can't be activated": this
    /// turn is such an extra turn.
    pub no_powerup_turn: bool,
    /// This turn is an extra turn (CR 500.7): "Medomai can't attack
    /// during extra turns." (`StaticCondition::ExtraTurn`).
    pub extra_turn_now: bool,
    /// The controller of the spell or ability whose effect is being
    /// applied: who puts counters it puts ("Whenever you put one or more
    /// +1/+1 counters on a creature", CR 122.6).
    pub effect_controller: Option<PlayerId>,
    /// While extra turns run: whose regular turn comes after them.
    pub resume_player: Option<PlayerId>,
    /// Additional phases added after the current phase (CR 500.8), each
    /// by the step that begins it (`BeginningOfCombat` or
    /// `PostcombatMain`, CR 505.1a), in the order they come.
    pub extra_phases: Vec<Step>,
    /// "Only land creatures can attack during that combat phase": the
    /// restriction waiting for the next additional combat phase, and the
    /// one on the combat phase under way (CR 508.1c).
    pub pending_combat_attackers: Option<crate::card::ObjFilter>,
    pub combat_attackers: Option<crate::card::ObjFilter>,
    /// While additional phases run: the step the turn goes on with after
    /// them (what would have followed the phase they were added after).
    pub resume_step: Option<Step>,
    /// Combat phases begun this turn ("if it's the first combat phase of
    /// the turn").
    pub combats_this_turn: u8,
    /// End steps begun this turn ("if it's the first end step of the
    /// turn").
    pub end_steps_this_turn: u8,
    /// Upkeep steps begun this turn ("enchanted player's first upkeep
    /// each turn", Paradox Haze).
    pub upkeeps_this_turn: u8,
    /// Attackers are being tapped as they're declared (CR 508.1f): "if it
    /// isn't being declared as an attacker" (Verity Circle).
    pub declaring_attackers: bool,
    /// The block event being emitted is the first of its declaration
    /// ("Whenever one or more creatures block", Tide of War).
    pub first_block_event: bool,
    /// The coins that came up heads in the last "Flip five coins."
    /// (`CountExpr::CoinsHeads`).
    pub coins_heads: u8,
    /// Additional steps added directly after the current step (CR
    /// 500.10), in the order they come.
    pub extra_steps: Vec<Step>,
    /// An additional beginning phase of only an upkeep step is under way
    /// ("additional upkeep steps after this phase"): the phase ends with
    /// that step.
    pub upkeep_phase: bool,
    pub result: Option<GameResult>,
    pub log: Vec<Event>,
    pub logging: bool,
    pub cache: DerivedCache,
    /// Each player's untapped mana sources, keyed by (`cversion`,
    /// `tap_epoch`, turn): priority listings ask for them again and again
    /// with nothing changed.
    pub mana_cache: std::cell::RefCell<[(u64, u32, u32, ManaSources); 2]>,
    /// Bumped on every tap and untap (which leave `cversion` alone) of a
    /// permanent the first or second player controls, that player's: a
    /// tap changes only its controller's mana sources.
    pub tap_epoch: [u32; 2],
    /// The last decision's option list, emptied, for the next priority
    /// listing to fill (`Engine::step`); not part of the game.
    pub(crate) spare_options: Vec<crate::decision::Choice>,
}

impl GameState {
    pub fn num_players(&self) -> usize {
        self.players.len()
    }

    pub fn player(&self, p: PlayerId) -> &PlayerState {
        &self.players[p.index()]
    }

    pub fn player_mut(&mut self, p: PlayerId) -> &mut PlayerState {
        &mut self.players[p.index()]
    }

    /// The next player in turn order (CR 101.4).
    pub fn next_player(&self, p: PlayerId) -> PlayerId {
        PlayerId(u8::try_from((p.index() + 1) % self.num_players()).unwrap_or(0))
    }

    /// The single opponent in a two-player game.
    pub fn opponent(&self, p: PlayerId) -> PlayerId {
        self.next_player(p)
    }

    /// A battle's protector (CR 310.9): a Siege's is its controller's
    /// opponent (CR 310.12a), another battle's its controller (CR
    /// 310.9a). With two players the choice is forced, and a change of
    /// control re-chooses it the same way (CR 310.11), so it is derived.
    pub fn protector(&self, id: ObjId) -> Option<PlayerId> {
        let o = self.objects.get(id)?;
        // Copiable values, not finished characteristics: a static
        // ability's condition asks this from inside the layer pass ("as
        // long as defending player controls ...", attacking a
        // planeswalker), and no effect makes a permanent a battle or a
        // Siege.
        let c = self.base_characteristics(o);
        if !c.is_battle() {
            return None;
        }
        Some(if c.has_subtype(crate::card::Subtype::SIEGE) {
            self.opponent(o.controller)
        } else {
            o.controller
        })
    }

    /// The turn log's count of one kind of event for `p` (`TurnLog::tally`).
    pub fn tallied(&self, kind: crate::card::TurnEvent, p: PlayerId) -> u32 {
        self.turn_log.tally[kind as usize][p.index().min(3)]
    }

    /// Whether `source` is a spell `you` cast this turn, or the permanent
    /// such a spell became, matching (`TurnCount::other` of spells cast):
    /// a spell as its cast was recorded, a permanent by its card's printed
    /// values with the types `you`'s spells are given (`add_zone_types_for`).
    fn own_cast(
        &self,
        you: PlayerId,
        source: ObjId,
        matches: impl Fn(&Characteristics, u32) -> bool,
    ) -> bool {
        if let Some(i) = self.cast_this_turn.iter().rposition(|r| r.spell == source) {
            let seen = self.cast_seen(i);
            return seen.caster == you && matches(&seen.chars, seen.mana_value);
        }
        self.objects
            .get(source)
            .or_else(|| self.lki.get(&source).map(|l| &l.object))
            .is_some_and(|o| {
                o.cast.cast_from().is_some()
                    && o.controller == you
                    && (o.zone == Zone::Stack || o.timestamp >= self.turn_started_at)
                    && {
                        let mut c = self.printed(o.def);
                        self.add_zone_types_for(you, &mut c);
                        matches(&c, self.mana_value(o))
                    }
            })
    }

    /// The spells cast this turn, in order, each as it last existed on the
    /// stack (CR 601.2i, 608.2h): its finished characteristics there (the
    /// type Leyline of Transformation gave it) and mana value (a spell cast
    /// transformed has its front face's, CR 712.8c; X counts, CR 202.3e).
    /// What every reader of spells cast this turn judges.
    pub fn casts_this_turn(&self) -> impl DoubleEndedIterator<Item = CastSeen> + '_ {
        (0..self.cast_this_turn.len()).map(|i| self.cast_seen(i))
    }

    /// `casts_this_turn`'s `i`th spell.
    pub fn cast_seen(&self, i: usize) -> CastSeen {
        let r = self.cast_this_turn[i];
        if !self.cast_as.is_empty()
            && let Some((_, chars, mv)) = self.cast_as.iter().find(|(j, ..)| usize::from(*j) == i)
        {
            return CastSeen {
                caster: r.caster,
                def: r.def,
                chars: *chars,
                mana_value: *mv,
            };
        }
        CastSeen {
            caster: r.caster,
            def: r.def,
            chars: self.printed(r.def),
            mana_value: self.pool.get(r.def).mana_cost.mana_value(),
        }
    }

    /// Records the spell `spell` of `cast_this_turn` as it is on the stack
    /// with characteristics `chars` (as it is cast, and again as it leaves
    /// the stack: CR 608.2h, the spell as it last existed there), in
    /// `cast_as` only where that differs from its card's printed values.
    pub fn note_cast_as(&mut self, spell: ObjId, chars: Characteristics) {
        let Some(i) = self.cast_this_turn.iter().rposition(|r| r.spell == spell) else {
            return;
        };
        let def = self.cast_this_turn[i].def;
        let mv = self.spell_mana_value(spell);
        let at = u16::try_from(i).unwrap_or(u16::MAX);
        let same = chars == self.printed(def) && mv == self.pool.get(def).mana_cost.mana_value();
        match (self.cast_as.iter().position(|(j, ..)| *j == at), same) {
            (Some(k), true) => {
                self.cast_as.remove(k);
            }
            (Some(k), false) => self.cast_as[k] = (at, chars, mv),
            (None, false) => self.cast_as.push((at, chars, mv)),
            (None, true) => {}
        }
    }

    /// A spell's mana value on the stack: `mana_value`, with X as chosen
    /// (CR 202.3e).
    pub fn spell_mana_value(&self, spell: ObjId) -> u32 {
        let Some(o) = self.objects.get(spell) else {
            return 0;
        };
        let mut mv = self.mana_value(o);
        let cost = &self.pool.get(o.def).mana_cost;
        if o.zone == Zone::Stack && cost.has_x() {
            let xs = cost
                .symbols()
                .iter()
                .filter(|s| **s == crate::mana::ManaSymbol::X)
                .count();
            mv += u32::try_from(xs).unwrap_or(1) * self.x_of(spell);
        }
        mv
    }

    /// A filtered turn count (`TurnCount::filter`) of `p`'s events, or with
    /// none every player's, from the turn's list of the objects involved:
    /// attackers and entered permanents judged as they are or as they last
    /// existed, dead creatures as they last existed (CR 700.4), and spells
    /// as they were cast. The layer system judges attackers and entered
    /// permanents with the characteristics it has so far instead
    /// (`layers::listed`).
    pub fn listed(
        &self,
        c: &crate::card::TurnCount,
        f: &crate::card::ObjFilter,
        p: Option<PlayerId>,
        you: PlayerId,
        source: ObjId,
    ) -> u32 {
        use crate::card::TurnEvent;
        let whose = |controller: PlayerId| p.is_none_or(|p| controller == p);
        // "if a creature not named Ebondeath, Dracolich died this turn"
        // (CR 201.4b): the source's name filled in.
        let named;
        let f = if let Some(crate::card::Same {
            of: crate::card::SameOf::Source,
            what: crate::card::SameWhat::Name | crate::card::SameWhat::NotName,
        }) = f.same
        {
            let def = self
                .objects
                .get(source)
                .map(|o| o.def)
                .or_else(|| self.lki.get(&source).map(|l| l.object.def));
            named = f.with_same(
                def,
                crate::mana::ColorSet::default(),
                None,
                crate::card::TypeSet::EMPTY,
            );
            &named
        } else {
            f
        };
        let n = match c.kind {
            TurnEvent::Attacked | TurnEvent::CombatAttacked => self
                .attackers_this_turn
                .iter()
                // "attacked this combat": declared in the current combat,
                // still attacking or removed from combat since.
                .filter(|id| {
                    c.kind == TurnEvent::Attacked
                        || self
                            .combat
                            .as_ref()
                            .is_some_and(|cb| cb.attacker(**id).is_some() || cb.left.contains(*id))
                })
                .filter(|id| {
                    let (controller, ch) = match self.objects.get(**id) {
                        Some(o) => (o.controller, self.characteristics(**id)),
                        None => match self.lki.get(id) {
                            Some(l) => (l.object.controller, Some(l.characteristics)),
                            None => return false,
                        },
                    };
                    whose(controller)
                        && ch.is_some_and(|ch| f.matches(**id, controller, &ch, None, Some(you)))
                })
                .count(),
            // `Relation::Other` in the filter excludes the source.
            TurnEvent::Entered => self
                .entered_this_turn
                .iter()
                .filter(|&&(controller, id)| {
                    let ch = match self.objects.get(id) {
                        Some(_) => self.characteristics(id),
                        None => self.lki.get(&id).map(|l| l.characteristics),
                    };
                    whose(controller)
                        && ch.is_some_and(|ch| {
                            f.matches(id, controller, &ch, Some(source), Some(you))
                        })
                })
                .count(),
            TurnEvent::Died => self
                .died_this_turn
                .iter()
                .filter(|(id, controller, ch, token)| {
                    whose(*controller)
                        && f.matches(*id, *controller, ch, None, Some(you))
                        // "for each creature put into your graveyard from
                        // the battlefield this turn" (Fresh Meat): owned
                        // by `you`, whoever controlled it (CR 404.1).
                        && (!f.status.you_own
                            || self.lki.get(id).map(|l| l.object.owner) == Some(you))
                        // "for each nontoken creature that died this turn"
                        // (Gadrak, the Crown-Scourge).
                        && f.status.token.is_none_or(|t| t == *token)
                })
                .count(),
            TurnEvent::Sacrificed => self
                .sacrificed_this_turn
                .iter()
                .filter(|(id, who, ch)| whose(*who) && f.matches(*id, *who, ch, None, Some(you)))
                .count(),
            TurnEvent::Cast => {
                // "a spell with mana value 4 or greater": the mana value
                // `matches_characteristics` leaves to the caller, the
                // spell's as it was on the stack (`casts_this_turn`).
                let matches = |c: &Characteristics, mv: u32| {
                    f.matches_characteristics(c)
                        && f.mana_value
                            .is_none_or(|(cmp, n)| cmp.holds(mv, u32::from(n)))
                };
                let n = self
                    .casts_this_turn()
                    .filter(|s| whose(s.caster) && matches(&s.chars, s.mana_value))
                    .count();
                // "Another": the source's own cast (as a spell, or as the
                // permanent it became) is not counted.
                n.saturating_sub(usize::from(c.other && self.own_cast(you, source, matches)))
            }
            _ => 0,
        };
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    /// A turn count (`TurnCount`) of `p`'s events alone, for `you` about
    /// `source`.
    fn turn_count_of(
        &self,
        c: &crate::card::TurnCount,
        p: PlayerId,
        you: PlayerId,
        source: ObjId,
    ) -> u32 {
        if let Some(f) = &c.filter {
            return self.listed(c, f, Some(p), you, source);
        }
        if !c.types.is_empty() {
            let had = self.turn_log.types[c.kind as usize][p.index().min(3)];
            return u32::from(had.intersects(c.types));
        }
        let n = self.tallied(c.kind, p);
        // "Another": the source's own event this turn is not counted.
        let own = c.other
            && match c.kind {
                crate::card::TurnEvent::CreatureEntered => {
                    self.objects.get(source).is_some_and(|o| {
                        o.zone == Zone::Battlefield
                            && o.controller == p
                            && o.timestamp >= self.turn_started_at
                            && self.base_characteristics(o).is_creature()
                    })
                }
                crate::card::TurnEvent::Cast => self.own_cast(p, source, |_, _| true),
                _ => false,
            };
        n.saturating_sub(u32::from(own))
    }

    /// What a turn count (`TurnCount`) counts, for `you` about `source`:
    /// your events, the opponents who had one or more, or every player's.
    pub fn turn_count(&self, c: &crate::card::TurnCount, you: PlayerId, source: ObjId) -> u32 {
        use crate::card::TurnWho;
        match c.who {
            TurnWho::You => self.turn_count_of(c, you, you, source),
            TurnWho::Opponent => {
                let n = self
                    .players_in_game()
                    .filter(|p| *p != you && self.turn_count_of(c, *p, you, source) > 0)
                    .count();
                u32::try_from(n).unwrap_or(u32::MAX)
            }
            TurnWho::Anyone if c.filter.is_some() => {
                let f = c.filter.as_deref().expect("a filter");
                self.listed(c, f, None, you, source)
            }
            TurnWho::Anyone if !c.types.is_empty() => {
                let had = self.turn_log.types[c.kind as usize]
                    .iter()
                    .fold(crate::card::TypeSet::EMPTY, |a, t| a.union(*t));
                u32::from(had.intersects(c.types))
            }
            TurnWho::Anyone => {
                let n = self.turn_log.tally[c.kind as usize]
                    .iter()
                    .fold(0u32, |a, n| a.saturating_add(*n));
                // "for each other spell cast this turn" (Storm Entity): not
                // the source's own cast.
                let own = c.other
                    && c.kind == crate::card::TurnEvent::Cast
                    && self.own_cast(you, source, |_, _| true);
                n.saturating_sub(u32::from(own))
            }
            TurnWho::Opponents => self
                .players_in_game()
                .filter(|p| *p != you)
                .fold(0u32, |a, p| {
                    a.saturating_add(self.turn_count_of(c, p, you, source))
                }),
        }
    }

    /// Whether a turn count compared with `n` holds for `you` about
    /// `source` (`StaticCondition::Happened`): for `TurnWho::Opponent`,
    /// for any one opponent.
    pub fn turn_count_holds(
        &self,
        c: &crate::card::TurnCount,
        cmp: crate::card::Cmp,
        n: u32,
        you: PlayerId,
        source: ObjId,
    ) -> bool {
        match c.who {
            crate::card::TurnWho::Opponent => self
                .players_in_game()
                .any(|p| p != you && cmp.holds(self.turn_count_of(c, p, you, source), n)),
            _ => cmp.holds(self.turn_count(c, you, source), n),
        }
    }

    /// The names an object has (CR 201.2, 709.5): a Room permanent's are
    /// its unlocked doors' (none with both locked), a Room card elsewhere
    /// has both halves' names, anything else its definition's name.
    pub fn room_names(&self, id: ObjId) -> smallvec::SmallVec<[&str; 2]> {
        let Some(o) = self.objects.get(id) else {
            return smallvec::SmallVec::new();
        };
        let def = self.pool.get(o.def);
        let Some(doors) = def.doors.as_deref() else {
            return smallvec::smallvec![def.name.as_str()];
        };
        let open = if o.zone == Zone::Battlefield {
            doors.unlocked(o.def)
        } else {
            [true, true]
        };
        [doors.left, doors.right]
            .into_iter()
            .zip(open)
            .filter(|(_, u)| *u)
            .map(|(d, _)| self.pool.get(d).name.as_str())
            .collect()
    }

    /// The different names among unlocked doors of Rooms `p` controls
    /// (Promising Stairs).
    pub fn unlocked_door_names(&self, p: PlayerId) -> usize {
        if self.room_count == 0 {
            return 0;
        }
        let mut names: Vec<&str> = Vec::new();
        for id in &self.battlefield {
            let o = &self.objects[*id];
            if o.controller != p || self.pool.get(o.def).doors.is_none() {
                continue;
            }
            for n in self.room_names(*id) {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        names.len()
    }

    /// Unlocked doors among Rooms `p` controls (CR 709.5j).
    pub fn unlocked_doors(&self, p: PlayerId) -> u32 {
        if self.room_count == 0 {
            return 0;
        }
        self.battlefield
            .iter()
            .filter_map(|id| {
                let o = &self.objects[*id];
                (o.controller == p).then_some(())?;
                let doors = self.pool.get(o.def).doors.as_deref()?;
                Some(u32::from(doors.unlocked(o.def)[0]) + u32::from(doors.unlocked(o.def)[1]))
            })
            .sum()
    }

    pub fn obj(&self, id: ObjId) -> Option<&GameObject> {
        self.objects.get(id)
    }

    pub fn def_of(&self, id: ObjId) -> Option<&CardDef> {
        self.objects.get(id).map(|o| self.pool.get(o.def))
    }

    pub fn name_of(&self, id: ObjId) -> &str {
        let Some(o) = self.objects.get(id) else {
            return "?";
        };
        // "... named Legitimate Businessperson" (`Modification::SetName`).
        if self.renamed
            && o.zone == Zone::Battlefield
            && let Some(n) = self.characteristics(id).and_then(|c| c.name)
        {
            return self.pool.name_text(n);
        }
        self.obj_name(o)
    }

    /// An object's name: its definition's, or, for a copy whose exception
    /// keeps its own name ("except his name is Absorbing Man", CR 707.9b),
    /// the name of the card whose copy effect made it.
    pub fn obj_name(&self, o: &GameObject) -> &str {
        if let Some(x) = o.except {
            let xd = self.pool.get(x);
            if xd.copy_except.as_ref().is_some_and(|c| c.own_name) {
                return xd.name.as_str();
            }
        }
        self.pool.get(o.def).name.as_str()
    }

    pub fn tick(&mut self) -> Timestamp {
        let t = self.next_timestamp;
        self.next_timestamp += 1;
        t
    }

    pub fn bump(&mut self) {
        self.version += 1;
    }

    /// Combat status changed: refresh characteristics only if a static
    /// ability on the battlefield looks at attacking or blocking.
    pub fn combat_bump(&mut self) {
        self.version += 1;
        if self
            .battlefield
            .iter()
            .any(|id| self.pool.get(self.objects[*id].def).combat_static)
        {
            self.cversion += 1;
        }
    }

    /// A change that can alter derived characteristics (see `cversion`).
    pub fn cbump(&mut self) {
        self.version += 1;
        self.cversion += 1;
        self.sba_dirty = true;
    }

    /// A change a state-based action may act on that does not alter
    /// characteristics (damage, life, a draw from an empty library).
    pub fn sba_touch(&mut self) {
        self.sba_dirty = true;
    }

    /// X of a spell on the stack (CR 107.3); 0 if none was chosen.
    pub fn x_of(&self, spell: ObjId) -> u32 {
        self.x_values
            .iter()
            .find(|(id, _)| *id == spell)
            .map_or(0, |(_, x)| *x)
    }

    /// The division a stack object announced (CR 601.2d); empty if none.
    pub fn division_of(&self, id: ObjId) -> Vec<u32> {
        if self.divisions.is_empty() {
            return Vec::new();
        }
        self.divisions
            .iter()
            .find(|(s, _)| *s == id)
            .map(|(_, d)| d.clone())
            .unwrap_or_default()
    }

    /// Record an event: triggered abilities that watch it trigger (CR 603.2),
    /// then it is logged.
    pub fn emit(&mut self, event: Event) {
        // Cheap test first: nothing on the battlefield (or just leaving it)
        // can have a triggered ability on most boards.
        let may_trigger = event.watch_bit() != 0
            && (self.trigger_sources > 0
                || self.graveyard_trigger_cards > 0
                || self.exile_works_cards > 0
                || self.lookback.is_some()
                || self.trigger_grant_sources > 0
                || self.eot_grants > 0)
            || ((!self.delayed_triggers.is_empty() || self.suspended_count > 0)
                && matches!(event, Event::StepBegin { .. }))
            // "Whenever a creature blocks this turn": a delayed trigger
            // may watch any event (rare: only while one waits).
            || (!self.delayed_triggers.is_empty() && event.watch_bit() != 0)
            // An emblem's triggered abilities (CR 114.4); emblems are rare.
            || (!self.emblems.is_empty() && event.watch_bit() != 0)
            || matches!(&event, Event::ZoneChange { def, .. } if self.pool.get(*def).has_triggers())
            // "When you cycle this card": the card itself watches.
            || matches!(&event, Event::Cycled { def, .. } if self.pool.get(*def).has_triggers())
            // "When you cast this spell": the spell itself watches.
            || matches!(&event, Event::Cast { def, .. } if self.pool.get(*def).may_watch(&event));
        if may_trigger {
            self.detect_triggers(&event);
        }
        // The monarch's, the initiative's, speed's, and the Ring's own
        // triggered abilities, once any of them exists.
        if self.desig.live {
            self.designation_triggers(&event);
        }
        if self.logging {
            self.log.push(event);
        }
    }

    /// The object `id` is now, following zone changes (CR 400.7), if it
    /// still exists.
    pub fn current_object(&self, mut id: ObjId) -> Option<ObjId> {
        for _ in 0..8 {
            if self.objects.contains_key(id) {
                return Some(id);
            }
            id = self.lki.get(&id)?.moved_to?;
        }
        None
    }

    /// Like `current_object`, but a move out of a graveyard or exile
    /// breaks the trail (CR 400.7): "exile this, then return it" finds the
    /// exiled card and "when this dies, return it" the card in the
    /// graveyard, but not that card once it has moved again.
    pub fn current_object_from_battlefield(&self, mut id: ObjId) -> Option<ObjId> {
        for _ in 0..8 {
            if self.objects.contains_key(id) {
                return Some(id);
            }
            let l = self.lki.get(&id)?;
            if matches!(l.object.zone, Zone::Graveyard | Zone::Exile) {
                return None;
            }
            id = l.moved_to?;
        }
        None
    }

    /// CR 701.27g: a double-faced permanent on the battlefield with its
    /// back face up ("transformed permanent").
    pub fn is_transformed(&self, o: &GameObject) -> bool {
        o.zone == Zone::Battlefield && o.def != o.card && {
            let d = self.pool.get(o.card);
            matches!(
                d.layout,
                crate::card::Layout::Transform | crate::card::Layout::ModalDfc
            ) && d.faces.first() == Some(&o.def)
        }
    }

    /// Name of an object, including one that has left the game.
    pub fn name_of_or_lki(&self, id: ObjId) -> &str {
        let def = self
            .objects
            .get(id)
            .map(|o| o.def)
            .or_else(|| self.lki.get(&id).map(|l| l.object.def));
        def.map_or("?", |d| self.pool.get(d).name.as_str())
    }

    /// Targets a stack object needs: a spell's cast targets (of its chosen
    /// mode) or an ability's.
    pub fn targets_of(&self, id: ObjId) -> &[TargetSpec] {
        // CR 702.47a: a spliced spell has the spliced cards' targets too.
        if !self.splices.is_empty()
            && let Some(s) = self.splices.iter().find(|s| s.spell == id)
        {
            return &s.targets;
        }
        self.objects
            .get(id)
            .map_or(&[], |o| targets_in(&self.pool, o))
    }

    /// The modes a stack object chooses among: a modal spell's, or a modal
    /// triggered ability's.
    pub fn modes_of(&self, id: ObjId) -> Option<&[crate::card::Mode]> {
        let o = self.objects.get(id)?;
        if let Some(a) = o.ability {
            return match self.pool.ability(a.ability).effects() {
                [crate::card::Effect::Modes(modes)] => Some(modes),
                _ => None,
            };
        }
        self.pool.get(o.def).modes()
    }

    /// Whether mode `i` of `source`'s ability can't be chosen again: a
    /// "choose one that hasn't been chosen [this turn]" mode already
    /// chosen (`Mode::once`).
    pub fn mode_used(
        &self,
        source: ObjId,
        ability: crate::card::AbilityId,
        i: usize,
        m: &crate::card::Mode,
    ) -> bool {
        m.once != crate::card::ModeOnce::Any
            && self
                .modes_chosen
                .iter()
                .any(|e| e.0 == source && e.1 == ability && usize::from(e.2) == i)
    }

    /// How many modes were chosen for stack object `id` (CR 700.2: "the
    /// number of times you chose a mode for that spell"): the parts of its
    /// chosen set, a mode chosen more than once counted each time; 0 for an
    /// object with no modes, or with the empty set ("choose up to ...").
    pub fn modes_chosen_of(&self, id: ObjId) -> usize {
        let Some(o) = self.objects.get(id) else {
            return 0;
        };
        let Some(m) = self
            .modes_of(id)
            .and_then(|ms| ms.get(usize::from(o.cast.mode())))
        else {
            return 0;
        };
        if m.effects.is_empty() && m.targets.is_empty() {
            return 0;
        }
        1 + usize::from(m.split.is_some()) + usize::from(m.split2.is_some()) + m.more.len()
    }

    /// For the chosen "both" mode (CR 700.2): from which effect, and
    /// which target, the second mode's part starts.
    pub fn mode_split_of(&self, id: ObjId) -> Option<(usize, usize)> {
        let o = self.objects.get(id)?;
        let m = self.modes_of(id)?.get(usize::from(o.cast.mode()))?;
        m.split.map(|(e, t)| (usize::from(e), usize::from(t)))
    }

    /// `mode_split_of`, with a spree mode's third part too (CR
    /// 702.172a): where each part after the first starts.
    pub fn mode_splits_of(&self, id: ObjId) -> SmallVec<[(usize, usize); 2]> {
        let mut out = SmallVec::new();
        let Some(o) = self.objects.get(id) else {
            return out;
        };
        let Some(m) = self
            .modes_of(id)
            .and_then(|ms| ms.get(usize::from(o.cast.mode())))
        else {
            // A fused split spell: the right half's part (CR 702.102d).
            if let Some((e, t)) = self.pool.get(o.def).fused {
                out.push((usize::from(e), usize::from(t)));
            }
            return out;
        };
        for (e, t) in m
            .split
            .into_iter()
            .chain(m.split2)
            .chain(m.more.iter().copied())
        {
            out.push((usize::from(e), usize::from(t)));
        }
        out
    }

    /// Effects a stack object applies on resolution.
    pub fn effects_of(&self, id: ObjId) -> &[crate::card::Effect] {
        self.objects
            .get(id)
            .map_or(&[], |o| effects_in(&self.pool, o))
    }

    /// The precomputed flags of an object's definition, including what a
    /// copy effect's exceptions add (CR 707.9b).
    /// Whether `o` counts as legendary for the legend rule's count: its
    /// definition is, or a copy exception makes it so ("except it's
    /// legendary", CR 707.9b).
    pub fn legend_of(&self, o: &GameObject) -> bool {
        self.pool.get(o.def).is_legendary()
            || o.except.is_some_and(|x| {
                self.pool
                    .get(x)
                    .copy_except
                    .as_ref()
                    .is_some_and(|c| c.legendary)
            })
    }

    pub fn flags_of(&self, o: &GameObject) -> crate::card::DefFlags {
        let f = self.pool.get(o.def).flags();
        let f = match o.except {
            Some(x) => f.union(self.pool.get(x).except_flags),
            None => f,
        };
        if o.marks & OBJ_MERGED != 0 {
            return f.union(self.merged_flags_of(o));
        }
        f
    }

    /// A merged permanent's (or a copy of one's) components' flags (CR
    /// 702.140e): `o` found by its place in `objects`; nothing for an
    /// object no longer there (see `merged_flags`).
    #[cold]
    #[inline(never)]
    fn merged_flags_of(&self, o: &GameObject) -> crate::card::DefFlags {
        self.merged
            .iter()
            .find(|m| self.objects.get(m.perm).is_some_and(|x| std::ptr::eq(x, o)))
            .map_or_else(crate::card::DefFlags::default, |m| m.flags)
    }

    /// `merged_flags_of` by id: an object just taken out of `objects` as
    /// it moves (its entry not yet gone).
    pub fn merged_flags(&self, id: ObjId) -> crate::card::DefFlags {
        self.merged
            .iter()
            .find(|m| m.perm == id)
            .map_or_else(crate::card::DefFlags::default, |m| m.flags)
    }

    /// Whether an object's triggered abilities (printed or added by a copy
    /// exception) could see `event`, by event kind.
    pub fn may_watch(&self, def: CardRef, except: Option<CardRef>, event: &Event) -> bool {
        self.may_watch_bit(def, except, event.watch_bit())
    }

    /// `may_watch` for an event's `Event::watch_bit`, worked out once.
    #[inline]
    pub fn may_watch_bit(&self, def: CardRef, except: Option<CardRef>, bit: u32) -> bool {
        self.pool.get(def).may_watch_bit(bit, false)
            || except.is_some_and(|x| self.pool.get(x).may_watch_bit(bit, true))
    }

    /// Whether a "can't" effect of this kind is in force (CR 614.17).
    pub fn rule_in_force(&self, kind: RuleKind) -> bool {
        let both = matches!(kind, RuleKind::NoDraw | RuleKind::NoLifeGain);
        self.rules.iter().any(|r| r.kind == kind)
            || self.player_static_sources > 0
                && self.player_statics().any(|(_, k)| {
                    k == crate::card::PlayerStaticKind::Rule(kind)
                        || both
                            && k == crate::card::PlayerStaticKind::Rule(RuleKind::NoDrawOrLifeGain)
                })
    }

    /// Whether a player-level "can't" for `players` (relative to its
    /// source `src`, controlled by `who`) applies to `p`.
    pub(crate) fn rule_players_include(
        &self,
        players: crate::card::RulePlayers,
        who: PlayerId,
        src: ObjId,
        p: PlayerId,
    ) -> bool {
        match players {
            crate::card::RulePlayers::Each => true,
            crate::card::RulePlayers::You => who == p,
            crate::card::RulePlayers::Opponents => who != p,
            crate::card::RulePlayers::Enchanted => self.attached_player_of(src) == Some(p),
            crate::card::RulePlayers::AttackedYou => {
                who != p && self.attacked_this_turn.contains(&(p, who))
            }
        }
    }

    /// Whether `p` can't gain life (CR 119.7): "Players can't gain
    /// life.", "Your opponents can't gain life [this turn].", "Enchanted
    /// player can't gain life."
    pub fn cant_gain_life(&self, p: PlayerId) -> bool {
        self.rule_in_force(RuleKind::NoLifeGain)
            || !self.player_rules.is_empty()
                && (self.player_rule(p, PlayerRuleKind::CantGainLife)
                    || self.player_rule(p, PlayerRuleKind::CantGainLifeForGame))
            || self.player_static_sources > 0
                && self.player_statics_of().any(|(who, kind, src)| {
                    matches!(kind, crate::card::PlayerStaticKind::CantGainLife(ps)
                        if self.rule_players_include(ps, who, src, p))
                })
    }

    /// Whether `p` can't draw a card now (CR 121.1): "Players can't draw
    /// cards.", or a "can't draw more than one card each turn" once they
    /// have drawn one.
    pub fn cant_draw(&self, p: PlayerId) -> bool {
        self.rule_in_force(RuleKind::NoDraw)
            || self.player_static_sources > 0
                && self.tallied(crate::card::TurnEvent::Drew, p) >= 1
                && self.player_statics_of().any(|(who, kind, src)| {
                    matches!(kind, crate::card::PlayerStaticKind::DrawLimit(ps)
                        if self.rule_players_include(ps, who, src, p))
                })
    }

    /// Whether a static ability skips `p`'s `step` (CR 500.11): "Skip
    /// your draw step.", "Players skip their upkeep steps."
    pub fn step_skipped(&self, p: PlayerId, step: crate::turn::Step) -> bool {
        self.player_static_sources > 0
            && self.player_statics_of().any(|(who, kind, src)| {
                matches!(kind, crate::card::PlayerStaticKind::SkipStep { players, step: s }
                    if s == step && self.rule_players_include(players, who, src, p))
            })
    }

    /// Whether `p` may cast no more spells this turn: "Each player can't
    /// cast more than one spell each turn." once they have cast one, or
    /// "Your opponents can't cast spells during your turn." (CR 101.2).
    pub fn cast_forbidden(&self, p: PlayerId) -> bool {
        !self.player_rules.is_empty() && self.player_rule(p, PlayerRuleKind::CantCastSpells)
            // CR 702.50a: "For the rest of the game, you can't cast spells."
            || !self.epics.is_empty() && self.epics.iter().any(|e| e.controller == p)
            || !self.cast_caps.is_empty()
                && self
                    .cast_caps
                    .iter()
                    .any(|(q, n)| *q == p && self.tallied(crate::card::TurnEvent::Cast, p) >= *n)
            || self.player_static_sources > 0
                && (self.cant_cast_spells(p)
                    || self.tallied(crate::card::TurnEvent::Cast, p) >= 1
                        && self.player_statics_of().any(|(who, kind, src)| {
                            matches!(kind, crate::card::PlayerStaticKind::CastLimit(ps)
                            if self.rule_players_include(ps, who, src, p))
                        }))
    }

    /// Whether the legend rule (CR 704.5j) doesn't apply to `p`'s
    /// permanents: "The "legend rule" doesn't apply [to permanents you
    /// control] [this turn]."
    /// Who makes `p`'s choices and decisions now (CR 723.5): the player
    /// controlling them this turn (the latest such effect, CR 723.1a), or
    /// `p`.
    pub fn decider(&self, p: PlayerId) -> PlayerId {
        if self.player_control.is_empty() {
            return p;
        }
        // CR 506.1: the combat phase's steps.
        let combat = matches!(
            self.step,
            Step::BeginningOfCombat
                | Step::DeclareAttackers
                | Step::DeclareBlockers
                | Step::FirstStrikeDamage
                | Step::CombatDamage
                | Step::EndOfCombat
        );
        self.player_control
            .iter()
            .rev()
            .find(|c| {
                c.controlled == p && c.turn == Some(self.turn_number) && (!c.combat_only || combat)
            })
            .map_or(p, |c| c.controller)
    }

    /// 'The "legend rule" doesn't apply to Spiders you control.' (CR
    /// 704.5j): permanent `id` matches such an ability's filter.
    pub fn legend_rule_exempt(&self, id: ObjId) -> bool {
        self.player_static_sources > 0 && {
            let Some(o) = self.objects.get(id) else {
                return false;
            };
            self.player_statics_of().any(|(who, kind, src)| {
                let crate::card::PlayerStaticKind::NoLegendRuleFor { filter } = kind else {
                    return false;
                };
                self.characteristics(id).is_some_and(|c| {
                    self.pool
                        .filter(filter)
                        .matches(id, o.controller, &c, Some(src), Some(who))
                })
            })
        }
    }

    pub fn legend_rule_off(&self, p: PlayerId) -> bool {
        !self.player_rules.is_empty() && self.player_rule(p, PlayerRuleKind::NoLegendRule)
            || self.player_static_sources > 0
                && self.player_statics().any(|(who, kind)| {
                    matches!(kind, crate::card::PlayerStaticKind::NoLegendRule { yours }
                        if !yours || who == p)
                })
    }

    /// Whether `p` can't play cards from their hand, and whether they
    /// can't cast spells from anywhere else (`PlayerStaticKind::PlayFrom`).
    pub fn play_from_bans(&self, p: PlayerId) -> (bool, bool) {
        let (mut hand, mut other) = (false, false);
        if self.player_static_sources > 0 {
            for (who, kind, src) in self.player_statics_of() {
                if let crate::card::PlayerStaticKind::PlayFrom { players, hand: h } = kind
                    && self.rule_players_include(players, who, src, p)
                {
                    if h {
                        hand = true;
                    } else {
                        other = true;
                    }
                }
            }
        }
        (hand, other)
    }

    /// Whether `p` can't cast card `id` from the zone it's in
    /// (`play_from_bans`).
    pub fn play_from_banned(&self, id: ObjId, p: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.objects.get(id).is_some_and(|o| {
                let (hand, other) = self.play_from_bans(p);
                if o.zone == Zone::Hand { hand } else { other }
            })
    }

    /// Whether `p` can't play lands: "You can't play lands." (CR 305.1).
    pub fn lands_banned(&self, p: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.player_statics_of().any(|(who, kind, src)| {
                matches!(kind, crate::card::PlayerStaticKind::CantPlayLands(ps)
                    if self.rule_players_include(ps, who, src, p))
            })
    }

    /// Whether face-down permanent `id` can't be turned face up now (CR
    /// 702.37e): an Aura's "As long as enchanted creature is face down, it
    /// can't be turned face up.", or "Permanents your opponents control
    /// can't be turned face up during your turn."
    pub fn face_up_banned(&self, id: ObjId) -> bool {
        self.player_static_sources > 0 && {
            let ctl = self.objects.get(id).map(|o| o.controller);
            self.player_statics_of().any(|(who, kind, src)| match kind {
                crate::card::PlayerStaticKind::FaceUpBan(crate::card::FaceUpBan::Enchanted) => {
                    self.objects.get(src).and_then(|s| s.attached_to) == Some(id)
                }
                crate::card::PlayerStaticKind::FaceUpBan(
                    crate::card::FaceUpBan::OpponentsYourTurn,
                ) => self.active_player == who && ctl.is_some_and(|c| c != who),
                _ => false,
            })
        }
    }

    /// The state an attack ban's filter asks of `attacker`, for the ban's
    /// controller `who`: "Each creature that's enchanted by an Aura you
    /// control can't attack you" (Eriette of the Charmed Apple).
    fn attack_ban_status_ok(
        &self,
        f: &crate::card::ObjFilter,
        attacker: ObjId,
        who: PlayerId,
    ) -> bool {
        if !f.needs_state() {
            return true;
        }
        if !f.status.aura_yours {
            return self.status_ok(f, attacker);
        }
        let mut g = f.clone();
        g.status.aura_yours = false;
        g.status.enchanted = None;
        self.status_ok(&g, attacker) && self.enchanted_by_aura_of(attacker, who)
    }

    /// Whether an Aura `p` controls is attached to `id` (CR 303.4).
    pub fn enchanted_by_aura_of(&self, id: ObjId, p: PlayerId) -> bool {
        self.battlefield.iter().any(|a| {
            self.objects[*a].attached_to == Some(id)
                && self.objects[*a].controller == p
                && self
                    .characteristics(*a)
                    .is_some_and(|c| c.has_subtype(crate::card::Subtype::AURA))
        })
    }

    /// Whether `attacker` can't attack `at` (a player or a planeswalker):
    /// "Creatures with flying can't attack you [or planeswalkers you
    /// control]." (CR 508.1c).
    pub fn attack_banned(&self, attacker: ObjId, at: Target) -> bool {
        if !self.attack_bans.is_empty()
            && let Some(a) = self.objects.get(attacker)
        {
            let protected = match at {
                Target::Player(p) => Some(p),
                Target::Object(pw) => self
                    .objects
                    .get(pw)
                    .filter(|_| {
                        self.characteristics(pw)
                            .is_some_and(|c| c.is_planeswalker())
                    })
                    .map(|o| o.controller),
            };
            if protected.is_some_and(|q| self.attack_bans.contains(&(a.controller, q))) {
                return true;
            }
        }
        self.player_static_sources > 0 && {
            let Some(a) = self.objects.get(attacker) else {
                return false;
            };
            let Some(c) = self.characteristics(attacker) else {
                return false;
            };
            self.player_statics_of().any(|(who, kind, src)| {
                let crate::card::PlayerStaticKind::CantAttackYou {
                    attackers,
                    planeswalkers,
                    block_only: false,
                    ..
                } = kind
                else {
                    return false;
                };
                let protected = match at {
                    Target::Player(p) => p == who,
                    Target::Object(pw) => {
                        planeswalkers
                            && self.objects.get(pw).is_some_and(|o| o.controller == who)
                            && self
                                .characteristics(pw)
                                .is_some_and(|pc| pc.is_planeswalker())
                    }
                };
                // "Creatures of the chosen color without flying can't
                // attack you." (Teferi's Moat): the color the source chose.
                let f = &*self.with_source_chosen_filter(self.pool.filter(attackers), src);
                protected
                    && f.matches(attacker, a.controller, &c, Some(src), Some(who))
                    && self.attack_ban_status_ok(f, attacker, who)
            })
        }
    }

    /// Whether `blocker` can't block `attacker` by a player's static
    /// ability: "Creatures with flying can't attack you or block creatures
    /// you control." (Storm, Windrider; CR 509.1b).
    pub fn block_banned(&self, blocker: ObjId, attacker: ObjId) -> bool {
        self.player_static_sources > 0 && {
            let (Some(b), Some(a)) = (self.objects.get(blocker), self.objects.get(attacker)) else {
                return false;
            };
            let Some(c) = self.characteristics(blocker) else {
                return false;
            };
            self.player_statics_of().any(|(who, kind, src)| {
                let crate::card::PlayerStaticKind::CantAttackYou {
                    attackers,
                    block_yours: true,
                    ..
                } = kind
                else {
                    return false;
                };
                let f = self.pool.filter(attackers);
                // "Creatures with power less than this creature's power"
                // (Champion of Lambholt): filled in from the source.
                let f = &*if f.same.is_some() || f.status.bound.is_some() {
                    self.source_filter(f, Some(src), None)
                } else {
                    std::borrow::Cow::Borrowed(f)
                };
                a.controller == who
                    && f.matches(blocker, b.controller, &c, Some(src), Some(who))
                    && self.attack_ban_status_ok(f, blocker, who)
            })
        }
    }

    /// Whether no more than one creature can attack (with `block`, block)
    /// each combat (`PlayerStaticKind::OneCombatant`, Silent Arbiter).
    pub fn one_combatant_limit(&self, block: bool) -> bool {
        self.player_static_sources > 0
            && self
                .player_statics()
                .any(|(_, kind)| kind == crate::card::PlayerStaticKind::OneCombatant { block })
    }

    /// Whether no more than one creature can attack the planeswalker `pw`
    /// each combat (`PlayerStaticKind::OneAttackerPerPlaneswalker`, Tomik,
    /// Orzhov Lawmage).
    pub fn one_attacker_limit(&self, pw: ObjId) -> bool {
        self.player_static_sources > 0
            && self.objects.get(pw).is_some_and(|o| {
                self.characteristics(pw)
                    .is_some_and(|c| c.is_planeswalker())
                    && self.player_statics_of().any(|(who, kind, src)| {
                        (who == o.controller
                            && kind == crate::card::PlayerStaticKind::OneAttackerPerPlaneswalker)
                            // "No more than one creature can attack The
                            // Eternal Wanderer each combat."
                            || (src == pw
                                && kind == crate::card::PlayerStaticKind::OneAttackerOnThis)
                    })
            })
    }

    /// Whether a "can't" effect of this kind applies to `p` this turn.
    pub fn player_rule(&self, p: PlayerId, kind: PlayerRuleKind) -> bool {
        self.player_rules
            .iter()
            .any(|r| r.player == p && r.kind == kind)
    }

    /// The player-level static abilities in force: each with its
    /// source's controller (CR 611.3a: a condition is judged for them).
    pub(crate) fn player_statics(
        &self,
    ) -> impl Iterator<Item = (PlayerId, crate::card::PlayerStaticKind)> + '_ {
        self.player_statics_of().map(|(p, k, _)| (p, k))
    }

    /// `player_statics` with each ability's source.
    pub(crate) fn player_statics_of(
        &self,
    ) -> impl Iterator<Item = (PlayerId, crate::card::PlayerStaticKind, ObjId)> + '_ {
        let ids = self.player_static_ids();
        // Only while an effect has granted one, or a permanent (or emblem)
        // whose static grants one is here: the scan reads every
        // permanent's characteristics.
        let granted = self.granted_player_statics > 0
            || (self.pool.static_player_grants
                && ids
                    .iter()
                    .any(|id| self.pool.get(self.objects[*id].def).grants_player_static));
        ids.into_iter()
            .flat_map(move |id| {
                let o = &self.objects[id];
                self.pool
                    .get(o.def)
                    .ability_ids
                    .iter()
                    .filter_map(move |a| match self.pool.ability(*a) {
                        crate::card::AbilityDef::PlayerStatic { kind, condition }
                            if condition.is_none_or(|c| {
                                self.condition_now(self.pool.condition(c), o.controller, id)
                            }) =>
                        {
                            Some((o.controller, *kind, id))
                        }
                        _ => None,
                    })
            })
            .chain(
                granted
                    .then(|| self.granted_player_statics_of())
                    .into_iter()
                    .flatten(),
            )
    }

    /// The battlefield permanents and emblems whose definitions have a
    /// player-level static ability (or grant one), worked out once per
    /// `cversion` (which every change to the battlefield, the emblems, or
    /// a permanent's definition bumps): `player_statics_of` is asked once
    /// per permanent in some loops ("activate as though it had haste",
    /// "can't activate"), and a scan of a battlefield of a thousand tokens
    /// each time made those loops quadratic.
    fn player_static_ids(&self) -> SmallVec<[ObjId; 4]> {
        let key = self.cversion + 1;
        let fresh = || -> SmallVec<[ObjId; 4]> {
            self.battlefield
                .iter()
                .chain(self.emblems.iter())
                .filter(|id| {
                    self.pool
                        .get(self.objects[**id].def)
                        .flags()
                        .has_player_static()
                })
                .copied()
                .collect()
        };
        {
            let cached = self.cache.4.borrow();
            if cached.0 == key {
                #[cfg(debug_assertions)]
                if self.debug_cache_sample() {
                    assert_eq!(
                        cached.1,
                        fresh(),
                        "stale player-static sources: a battlefield change did not cbump"
                    );
                }
                return cached.1.clone();
            }
        }
        let ids = fresh();
        *self.cache.4.borrow_mut() = (key, ids.clone());
        ids
    }

    /// The player-level static abilities effects granted to permanents
    /// (CR 613.1f: an ability gained in layer 6; one printed on the
    /// permanent is `player_statics_of`'s own).
    #[cold]
    #[inline(never)]
    fn granted_player_statics_of(
        &self,
    ) -> SmallVec<[(PlayerId, crate::card::PlayerStaticKind, ObjId); 2]> {
        let mut out = SmallVec::new();
        for &id in &self.battlefield {
            let Some(c) = self.characteristics(id) else {
                continue;
            };
            let o = &self.objects[id];
            let printed = &self.pool.get(o.def).ability_ids;
            for a in &c.abilities {
                if printed.contains(a) {
                    continue;
                }
                if let crate::card::AbilityDef::PlayerStatic { kind, condition } =
                    self.pool.ability(*a)
                    && condition.is_none_or(|c| {
                        self.condition_now(self.pool.condition(c), o.controller, id)
                    })
                {
                    out.push((o.controller, *kind, id));
                }
            }
        }
        out
    }

    /// Whether `caster`, choosing targets for a spell they cast or an
    /// ability they activate, must choose a Flagbearer if able: an
    /// opponent has the Flagbearer rule (`PlayerStaticKind::Flagbearer`).
    /// Whether `p` may activate abilities of creatures they control as
    /// though those creatures had haste (`PlayerStaticKind::
    /// ActivateAsHaste`, CR 302.6).
    pub fn activates_as_haste(&self, p: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.player_statics().any(|(who, kind)| {
                who == p && kind == crate::card::PlayerStaticKind::ActivateAsHaste
            })
    }

    pub fn flagbearer_rule(&self, caster: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.player_statics().any(|(who, kind)| {
                who != caster && kind == crate::card::PlayerStaticKind::Flagbearer
            })
    }

    /// Whether a spell or ability `caster` controls from `source` may
    /// target permanent `id` despite "can't be the target of spells or
    /// abilities your opponents control" and "can't be the target of
    /// spells" (`TargetBan`), from an effect or an Aura's static ability.
    /// Free while no such effect or player static is around.
    fn target_ban_ok(&self, id: ObjId, caster: PlayerId, source: Option<ObjId>) -> bool {
        use crate::card::TargetBan;
        if self.untargetable.is_empty() && self.player_static_sources == 0 {
            return true;
        }
        // A spell is its own source (an ability's is its permanent).
        let spell = || {
            source
                .and_then(|s| self.objects.get(s))
                .is_some_and(|o| o.zone == Zone::Stack && o.ability.is_none())
        };
        let banned = |who: PlayerId, ban: TargetBan| match ban {
            TargetBan::Opponents => who != caster,
            TargetBan::Spells => spell(),
            TargetBan::OpponentSpellsColored(colors) => {
                who != caster
                    && spell()
                    && source
                        .and_then(|s| self.characteristics(s))
                        .is_some_and(|c| c.colors.iter().any(|x| colors.contains(x)))
            }
        };
        if self
            .untargetable
            .iter()
            .any(|(o, who, ban)| *o == id && banned(*who, *ban))
        {
            return false;
        }
        self.player_static_sources == 0
            || !self.player_statics_of().any(|(who, kind, src)| {
                matches!(kind, crate::card::PlayerStaticKind::EnchantedUntargetable(ban)
                    if self.objects.get(src).and_then(|s| s.attached_to) == Some(id)
                        && banned(who, ban))
            })
    }

    /// Whether `p` may play another land now (CR 305.2): one a turn, plus
    /// additional plays from effects and static abilities.
    pub fn may_play_another_land(&self, p: PlayerId) -> bool {
        let ps = self.player(p);
        let played = ps.lands_played_this_turn;
        if played < 1 {
            return true;
        }
        let mut allowed = 1 + ps.extra_land_plays;
        if played < allowed {
            return true;
        }
        if self.player_static_sources > 0 {
            for (who, kind) in self.player_statics() {
                if let crate::card::PlayerStaticKind::ExtraLands { n, each_player } = kind
                    && (each_player || who == p)
                {
                    allowed += n;
                }
            }
        }
        played < allowed
    }

    /// Whether `caster`'s spells and abilities may target player `p`
    /// ("You have hexproof", "You have shroud": CR 702.11c, 702.18c).
    /// Keywords a player gained from an effect ("You gain shroud until
    /// end of turn") also count, and protection from a color keeps
    /// spells and abilities from sources of that color from targeting
    /// them (CR 702.16b).
    pub fn player_targetable(&self, p: PlayerId, caster: PlayerId, source: Option<ObjId>) -> bool {
        if !self.player_grants.is_empty() {
            let ks = self.player_keywords(p);
            if ks.contains(Keyword::Shroud)
                || ks.contains(Keyword::Hexproof)
                    && caster != p
                    && !self.exposed_to(p, caster, false, true)
                || source.is_some_and(|s| self.player_protected_from(p, s))
            {
                return false;
            }
        }
        self.player_static_sources == 0
            || !self.player_statics().any(|(who, kind)| {
                who == p
                    && match kind {
                        crate::card::PlayerStaticKind::Shroud => true,
                        crate::card::PlayerStaticKind::Hexproof => {
                            caster != p && !self.exposed_to(p, caster, false, true)
                        }
                        crate::card::PlayerStaticKind::ProtectionFromOpponents => caster != p,
                        _ => false,
                    }
            })
    }

    /// How much less `p`'s unlock costs cost ("Unlock costs you pay cost
    /// {1} less.", CR 709.5e).
    pub fn unlock_reduction(&self, p: PlayerId) -> u32 {
        if self.player_static_sources == 0 {
            return 0;
        }
        self.player_statics()
            .filter(|(who, _)| *who == p)
            .map(|(_, kind)| match kind {
                crate::card::PlayerStaticKind::UnlockCost { by } => u32::from(by),
                _ => 0,
            })
            .sum()
    }

    /// The cost `p` pays to unlock a door whose half costs `cost`, after
    /// "Unlock costs you pay cost {1} less" (generic mana only).
    pub fn unlock_cost(
        &self,
        p: PlayerId,
        cost: &crate::mana::ManaCost,
    ) -> crate::mana::ManaRequirement {
        let mut req = cost.requirements(0);
        let by = self.unlock_reduction(p);
        req.generic = req.generic.saturating_sub(by);
        req
    }

    /// "You may play lands from your graveyard." applies to `p`.
    pub fn lands_from_graveyard(&self, p: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.player_statics().any(|(who, kind)| {
                who == p && kind == crate::card::PlayerStaticKind::LandsFromGraveyard
            })
    }

    /// Whether a static ability of a permanent `p` controls gives them
    /// `kind` (a kind without data: "The top card of your library has
    /// plot.").
    pub fn has_player_static(&self, p: PlayerId, kind: crate::card::PlayerStaticKind) -> bool {
        self.player_static_sources > 0
            && self.player_statics().any(|(who, k)| who == p && k == kind)
    }

    /// The mana `p` doesn't lose as steps and phases end by static
    /// abilities (CR 500.4), as bits: `1 << Color as u8` for each color
    /// ("You don't lose unspent red mana ..."), bit 5 colorless, all six
    /// for "Players don't lose unspent mana ..." (Upwelling, any
    /// controller's).
    pub fn kept_mana(&self, p: PlayerId) -> u8 {
        use crate::card::PlayerStaticKind as K;
        if self.player_static_sources == 0 {
            return 0;
        }
        let mut bits = 0u8;
        for (who, kind) in self.player_statics() {
            match kind {
                K::PlayersKeepMana => bits = 0x3f,
                K::KeepRedMana if who == p => bits |= 1 << (crate::mana::Color::Red as u8),
                K::KeepGreenMana if who == p => bits |= 1 << (crate::mana::Color::Green as u8),
                _ => {}
            }
        }
        bits
    }

    /// Whether player `p` has protection from player `q` ("You have
    /// protection from each of your opponents.", CR 702.16j): from each
    /// object `q` controls.
    pub fn protected_from_player(&self, p: PlayerId, q: PlayerId) -> bool {
        p != q
            && self.player_static_sources > 0
            && self.player_statics().any(|(who, kind)| {
                who == p && kind == crate::card::PlayerStaticKind::ProtectionFromOpponents
            })
    }

    /// The keywords player `p` has gained from effects (`PlayerGrant`).
    pub fn player_keywords(&self, p: PlayerId) -> crate::card::KeywordSet {
        self.player_grants
            .iter()
            .filter(|g| g.player == p)
            .fold(crate::card::KeywordSet::NONE, |a, g| a.union(g.keywords))
    }

    /// Whether player `p` has protection from a color of `source` (CR
    /// 702.16): as it is, or as it last existed.
    pub fn player_protected_from(&self, p: PlayerId, source: ObjId) -> bool {
        if self.player_grants.is_empty() {
            return false;
        }
        if self.player_grants.iter().any(|g| {
            g.player == p
                && g.protection.is_some_and(|a| {
                    let crate::card::AbilityDef::Protection(f) = self.pool.ability(a) else {
                        return false;
                    };
                    let ctl = self
                        .objects
                        .get(source)
                        .map(|o| o.controller)
                        .or_else(|| self.lki.get(&source).map(|l| l.object.controller));
                    let c = self
                        .characteristics(source)
                        .or_else(|| self.lki.get(&source).map(|l| l.characteristics));
                    c.zip(ctl)
                        .is_some_and(|(c, ctl)| f.matches(source, ctl, &c, None, Some(p)))
                })
        }) {
            return true;
        }
        let ks = self.player_keywords(p);
        if !ks.intersects(crate::card::KeywordSet::PROTECTION) {
            return false;
        }
        let colors = self
            .characteristics(source)
            .map(|c| c.colors)
            .or_else(|| self.lki.get(&source).map(|l| l.characteristics.colors));
        colors.is_some_and(|cs| {
            crate::mana::Color::ALL
                .into_iter()
                .any(|c| cs.contains(c) && ks.contains(Keyword::protection_from(c)))
        })
    }

    /// Whether `p` doesn't lose the game for having 0 or less life ("You
    /// don't lose the game for having 0 or less life.", CR 704.5a).
    pub fn no_zero_life_loss(&self, p: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.player_statics().any(|(who, kind)| {
                who == p && kind == crate::card::PlayerStaticKind::NoZeroLifeLoss
            })
    }

    /// Whether creatures `p` controls are exposed by an opponent's
    /// `PlayerStaticKind::ExposeOpponentsCreatures` (Nowhere to Run):
    /// targeted as though they didn't have hexproof, their ward abilities
    /// not triggering.
    pub fn creatures_exposed(&self, p: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.player_statics().any(|(who, kind)| {
                who != p && kind == crate::card::PlayerStaticKind::ExposeOpponentsCreatures
            })
    }

    /// Whether `caster`'s spells and abilities ignore the hexproof of a
    /// creature (`creature`), another permanent, or (`player`) a player
    /// that `owner_side` controls or is, by `caster`'s own
    /// `PlayerStaticKind::ExposeToYou` (Glaring Spotlight, Kaya, Bane of
    /// the Dead).
    pub fn exposed_to(
        &self,
        owner_side: PlayerId,
        caster: PlayerId,
        creature: bool,
        player: bool,
    ) -> bool {
        self.player_static_sources > 0
            && owner_side != caster
            && self.player_statics().any(|(who, kind)| {
                who == caster
                    && matches!(kind, crate::card::PlayerStaticKind::ExposeToYou { permanents }
                        if permanents || (creature && !player))
            })
    }

    /// Whether `id` may be sacrificed: not if it has "This token can't be
    /// sacrificed." (CR 701.21).
    pub fn can_be_sacrificed(&self, id: ObjId) -> bool {
        self.cant_sac_sources == 0
            || !self.characteristics(id).is_some_and(|c| {
                c.abilities.iter().any(|a| {
                    matches!(
                        self.pool.ability(*a),
                        crate::card::AbilityDef::CantBeSacrificed
                    )
                })
            })
    }

    /// Whether planeswalkers `p` controls stay on the battlefield with 0
    /// loyalty ("Planeswalkers you control aren't put into their owners'
    /// graveyards for having 0 loyalty.", CR 704.5i).
    pub fn keeps_zero_loyalty(&self, p: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.player_statics().any(|(who, kind)| {
                who == p && kind == crate::card::PlayerStaticKind::KeepZeroLoyalty
            })
    }

    /// Whether `p` can't lose the game, and their opponents can't win it
    /// ("You can't lose the game and your opponents can't win the game.").
    /// "Your opponents can't lose the game." (Abyssal Persecutor) of
    /// another player counts too, and "You can't lose the game this turn"
    /// (Angel's Grace).
    pub fn cant_lose(&self, p: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.player_statics().any(|(who, kind)| {
                who == p && kind == crate::card::PlayerStaticKind::CantLose
                    || who != p && kind == crate::card::PlayerStaticKind::CantWin
            })
            || !self.player_rules.is_empty() && self.player_rule(p, PlayerRuleKind::CantLose)
    }

    /// The least life damage may leave `p` at ("damage that would reduce
    /// your life total to less than 1 reduces it to 1 instead", CR
    /// 614.1a): the highest floor in force, if any.
    pub fn life_floor(&self, p: PlayerId) -> Option<i32> {
        let rule = (!self.player_rules.is_empty()
            && self.player_rule(p, PlayerRuleKind::LifeFloorOne))
        .then_some(1);
        let stat = (self.player_static_sources > 0)
            .then(|| {
                self.player_statics()
                    .filter_map(|(who, kind)| match kind {
                        crate::card::PlayerStaticKind::LifeFloor { n, .. } if who == p => {
                            Some(i32::from(n))
                        }
                        _ => None,
                    })
                    .max()
            })
            .flatten();
        rule.max(stat)
    }

    /// Whether `p`'s life total can't change ("Your life total can't
    /// change.", CR 119.7-119.8): no life gained or lost, none paid but 0.
    pub fn life_cant_change(&self, p: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.has_player_static(p, crate::card::PlayerStaticKind::LifeCantChange)
            || !self.player_rules.is_empty() && self.player_rule(p, PlayerRuleKind::LifeCantChange)
    }

    /// The most life `p` can pay (CR 119.4): their life total, or none
    /// above 0 while it can't change (CR 119.8: "You can't pay any amount
    /// of life except 0.").
    pub fn payable_life(&self, p: PlayerId) -> i32 {
        let life = self.player(p).life;
        if self.life_cant_change(p) {
            life.min(0)
        } else {
            life
        }
    }

    /// The chosen-name bans in force ("Spells with the chosen name can't
    /// be cast.", "Activated abilities of sources with the chosen name
    /// can't be activated ..."): each with the name's definition and the
    /// source's controller.
    fn name_bans(
        &self,
    ) -> impl Iterator<Item = (crate::card::NameBan, crate::card::CardRef, PlayerId)> + '_ {
        self.battlefield
            .iter()
            .filter(|id| {
                self.pool
                    .get(self.objects[**id].def)
                    .flags()
                    .has_player_static()
            })
            .filter_map(move |id| {
                let o = &self.objects[*id];
                let name = o.chosen.card_ref()?;
                let ctl = o.controller;
                Some(
                    self.pool
                        .get(o.def)
                        .ability_ids
                        .iter()
                        .filter_map(move |a| match self.pool.ability(*a) {
                            crate::card::AbilityDef::PlayerStatic {
                                kind: crate::card::PlayerStaticKind::ChosenName(ban),
                                ..
                            } => Some((*ban, name, ctl)),
                            _ => None,
                        }),
                )
            })
            .flatten()
    }

    /// Whether a spell with `def`'s name can't be cast (CR 201.3: "The
    /// chosen card name can't be cast.").
    /// With `p` the caster: a resolved "until your next turn" ban
    /// (`GameState::name_rules`) too.
    pub fn name_cant_be_cast(&self, def: crate::card::CardRef, p: PlayerId) -> bool {
        let name = &self.pool.get(def).name;
        (self.player_static_sources > 0
            && (self.name_bans().any(|(ban, d, ctl)| {
                (ban == crate::card::NameBan::Cast
                    || (ban == crate::card::NameBan::CastOpponents && ctl != p))
                    && self.pool.get(d).name == *name
            }) || self.player_statics_of().any(|(who, kind, src)| {
                // "Your opponents can't cast spells with the same name as
                // the exiled card." (CR 607.2a): a card exiled face down
                // has no name (CR 406.3a).
                matches!(kind, crate::card::PlayerStaticKind::ExiledName { players, .. }
                    if self.rule_players_include(players, who, src, p))
                    && self.exiled_with(src).any(|c| {
                        let o = &self.objects[c];
                        !o.exiled_face_down() && self.pool.get(o.def).name == *name
                    })
            })))
            || self.name_rules.iter().any(|r| {
                (!r.opponents || r.until != p)
                    && r.only.is_none_or(|o| o == p)
                    && self.pool.get(r.name).name == *name
            })
    }

    /// Whether a land with `def`'s name can't be played: "lands with the
    /// chosen name can't be played" (Conjurer's Ban, `NameRule::lands`).
    pub fn name_cant_be_played(&self, def: crate::card::CardRef, p: PlayerId) -> bool {
        let name = &self.pool.get(def).name;
        self.name_rules.iter().any(|r| {
            r.lands && (!r.opponents || r.until != p) && self.pool.get(r.name).name == *name
        })
    }

    /// Whether a spell `def` (a card or a face of one) can't be cast:
    /// "Noncreature spells with mana value equal
    /// to the chosen number can't be cast." (`PlayerStaticKind::CantCast`,
    /// CR 601.2), judged from `def`'s printed characteristics.
    /// "You can't cast noncreature spells." (`CantCastBy`) for its
    /// players: `p` is the player who would cast it.
    pub fn spell_cant_be_cast(&self, def: crate::card::CardRef, p: PlayerId) -> bool {
        !self.cast_bans.is_empty() && self.cast_banned(def, p)
            || self.player_static_sources > 0
                && self.player_statics_of().any(|(who, kind, src)| {
                    let spells = match kind {
                        crate::card::PlayerStaticKind::CantCast { spells } => spells,
                        crate::card::PlayerStaticKind::CantCastBy { players, spells }
                            if self.rule_players_include(players, who, src, p) =>
                        {
                            spells
                        }
                        // A second matching spell this turn.
                        crate::card::PlayerStaticKind::CastLimitOf { players, spells }
                            if self.rule_players_include(players, who, src, p) =>
                        {
                            return self.printed_matches(spells, def, src)
                                && self.casts_this_turn().any(|s| {
                                    s.caster == p
                                        && self.chars_match(spells, &s.chars, s.mana_value, src)
                                });
                        }
                        _ => return false,
                    };
                    self.printed_matches(spells, def, src)
                })
    }

    /// Whether an `Effect::CastBan` in force now forbids `p` casting the
    /// spell `def` (judged by its printed characteristics, X as 0).
    fn cast_banned(&self, def: crate::card::CardRef, p: PlayerId) -> bool {
        let c = self.printed(def);
        let mv = self.pool.get(def).mana_cost.mana_value();
        self.cast_bans.iter().any(|b| {
            b.player == p
                && b.starts
                    .is_none_or(|t| self.active_player == p && self.turn_number > t)
                && {
                    let side = |g: &crate::card::ObjFilter| {
                        g.matches_characteristics(&c)
                            && g.mana_value
                                .is_none_or(|(cmp, n)| cmp.holds(mv, u32::from(n)))
                    };
                    let mut alt = Some(&b.spells);
                    let mut hit = false;
                    while let Some(g) = alt {
                        let mut one = g.clone();
                        one.or = None;
                        if side(&one) {
                            hit = true;
                            break;
                        }
                        alt = g.or.as_deref();
                    }
                    hit
                }
        })
    }

    /// Whether card `def`'s printed characteristics match the pooled
    /// filter `spells`, with source `src`'s choices filled in (a ban's
    /// filter: the mana value from the printed cost, X as 0 off the stack,
    /// CR 202.3e; the filter's other alternatives whole).
    fn printed_matches(&self, spells: u16, def: crate::card::CardRef, src: ObjId) -> bool {
        let mv = self.pool.get(def).mana_cost.mana_value();
        self.chars_match(spells, &self.printed(def), mv, src)
    }

    /// `printed_matches` for characteristics `c` with mana value `mv` (a
    /// spell cast this turn, `casts_this_turn`).
    fn chars_match(&self, spells: u16, c: &Characteristics, mv: u32, src: ObjId) -> bool {
        let f = self.with_source_chosen_filter(self.pool.filter(spells), src);
        // "Noncreature spells with {X} in their mana costs can't be cast."
        // (Gaddock Teeg): the card's own qualities too.
        let side = |g: &crate::card::ObjFilter| {
            g.matches_characteristics(c)
                && g.mana_value
                    .is_none_or(|(cmp, n)| cmp.holds(mv, u32::from(n)))
                && Self::card_quals_ok(&g.status, self.pool.get(c.def))
        };
        let mut alt = Some(&*f);
        while let Some(g) = alt {
            let mut one = g.clone();
            one.or = None;
            if side(&one) {
                return true;
            }
            alt = g.or.as_deref();
        }
        false
    }

    /// Whether card `id` can't enter the battlefield from its zone:
    /// "Creature cards in graveyards and libraries can't enter the
    /// battlefield." (`PlayerStaticKind::CantEnterFrom`).
    pub fn enter_banned(&self, id: ObjId) -> bool {
        let Some(o) = self.objects.get(id) else {
            return false;
        };
        let zone = o.zone;
        let def = o.def;
        matches!(zone, Zone::Graveyard | Zone::Library)
            && self.player_static_sources > 0
            && self.player_statics_of().any(|(_, kind, src)| {
                matches!(kind, crate::card::PlayerStaticKind::CantEnterFrom { cards, zones }
                    if zones.has(zone) && self.printed_matches(cards, def, src))
            })
    }

    /// Whether card `id` can't be cast from the zone it's in: "Players
    /// can't cast spells from graveyards or libraries."
    /// (`PlayerStaticKind::CantCastFrom`).
    /// Whether `p` can't cast `id` from where it is: "Until your next turn,
    /// your opponents can't cast spells from anywhere other than their
    /// hands." (`hand_only_casts`).
    pub fn cast_from_hand_only(&self, id: ObjId, p: PlayerId) -> bool {
        !self.hand_only_casts.is_empty()
            && self.objects.get(id).is_some_and(|o| o.zone != Zone::Hand)
            && self.hand_only_casts.iter().any(|q| *q != p)
    }

    pub fn cast_from_banned(&self, id: ObjId) -> bool {
        let Some(o) = self.objects.get(id) else {
            return false;
        };
        let zone = o.zone;
        let def = o.def;
        matches!(zone, Zone::Graveyard | Zone::Library | Zone::Exile)
            && self.player_static_sources > 0
            && self.player_statics_of().any(|(_, kind, src)| {
                matches!(kind, crate::card::PlayerStaticKind::CantCastFrom { spells, zones }
                    if zones.has(zone) && self.printed_matches(spells, def, src))
            })
    }

    /// `f` with the choice `src` made as it entered filled in ("the chosen
    /// number"); other filters as they are.
    fn with_source_chosen_filter<'f>(
        &self,
        f: &'f crate::card::ObjFilter,
        src: ObjId,
    ) -> std::borrow::Cow<'f, crate::card::ObjFilter> {
        if !f.chosen {
            return std::borrow::Cow::Borrowed(f);
        }
        let chosen = self.objects.get(src).map(|o| o.chosen).unwrap_or_default();
        std::borrow::Cow::Owned(f.with_chosen(chosen))
    }

    /// Whether an activated ability (`mana`: a mana ability) of `source`
    /// can't be activated by a chosen-name ban (Pithing Needle).
    pub fn name_cant_activate(&self, source: ObjId, mana: bool) -> bool {
        self.player_static_sources > 0 && {
            let Some(o) = self.objects.get(source) else {
                return false;
            };
            let name = &self.pool.get(o.def).name;
            self.name_bans().any(|(ban, d, _)| {
                (match ban {
                    crate::card::NameBan::ActivateNonMana => !mana,
                    crate::card::NameBan::Activate => true,
                    crate::card::NameBan::Cast | crate::card::NameBan::CastOpponents => false,
                }) && self.pool.get(d).name == *name
            })
        }
    }

    /// Whether `p` can't cast spells now: an opponent's "Your opponents
    /// can't cast spells during your turn." during that opponent's turn.
    pub fn cant_cast_spells(&self, p: PlayerId) -> bool {
        self.player_static_sources > 0
            && self.player_statics_of().any(|(who, kind, src)| match kind {
                crate::card::PlayerStaticKind::Silence {
                    players, during, ..
                } => {
                    self.silence_now(during, who, p, src)
                        && self.rule_players_include(players, who, src, p)
                }
                _ => false,
            })
    }

    /// Whether a `Silence` static of a source `who` controls applies now
    /// ("During combat", "During your turn").
    fn silence_now(
        &self,
        during: crate::card::SilenceWhen,
        who: PlayerId,
        p: PlayerId,
        src: ObjId,
    ) -> bool {
        match during {
            crate::card::SilenceWhen::Attacking => self.defending_player_of(src, who) == Some(p),
            crate::card::SilenceWhen::YourTurn => self.active_player == who,
            crate::card::SilenceWhen::NotOwnTurn => self.active_player != p,
            // CR 307.1: a main phase of their own turn, the stack empty.
            crate::card::SilenceWhen::NotSorcery => {
                self.active_player != p
                    || !self.stack.is_empty()
                    || !matches!(
                        self.step,
                        crate::turn::Step::PrecombatMain | crate::turn::Step::PostcombatMain
                    )
            }
            // CR 506.1: the combat phase's steps.
            crate::card::SilenceWhen::Combat => matches!(
                self.step,
                crate::turn::Step::BeginningOfCombat
                    | crate::turn::Step::DeclareAttackers
                    | crate::turn::Step::DeclareBlockers
                    | crate::turn::Step::FirstStrikeDamage
                    | crate::turn::Step::CombatDamage
                    | crate::turn::Step::EndOfCombat
            ),
        }
    }

    /// `activation_silenced` for a mana ability.
    pub fn mana_silenced(&self, p: PlayerId, source: ObjId) -> bool {
        self.activation_silenced(p, source, true, false)
    }

    /// Whether `p` can't activate an activated ability (`mana`: a mana
    /// ability; `loyalty`: a loyalty ability) of `source` now: "During
    /// combat, players can't ... activate abilities that aren't mana
    /// abilities.", "During your turn, your opponents can't ... activate
    /// abilities of artifacts, creatures, or enchantments." (CR 101.2),
    /// "Enchanted player can't activate abilities that aren't mana
    /// abilities or loyalty abilities."
    pub fn activation_silenced(
        &self,
        p: PlayerId,
        source: ObjId,
        mana: bool,
        loyalty: bool,
    ) -> bool {
        self.player_static_sources > 0
            && self.player_statics_of().any(|(who, kind, src)| match kind {
                crate::card::PlayerStaticKind::OnlyManaLoyalty(players) => {
                    !mana && !loyalty && self.rule_players_include(players, who, src, p)
                }
                crate::card::PlayerStaticKind::Silence {
                    players,
                    during,
                    activate,
                } => {
                    (match activate {
                        crate::card::ActivateBan::None => false,
                        crate::card::ActivateBan::NonMana => !mana,
                        crate::card::ActivateBan::ArtifactsCreaturesEnchantments => {
                            self.objects
                                .get(source)
                                .is_some_and(|o| o.zone == Zone::Battlefield)
                                && self.characteristics(source).is_some_and(|c| {
                                    c.types.contains(CardType::Creature)
                                        || c.types.contains(CardType::Artifact)
                                        || c.types.contains(CardType::Enchantment)
                                })
                        }
                    }) && self.silence_now(during, who, p, src)
                        && self.rule_players_include(players, who, src, p)
                }
                _ => false,
            })
    }

    /// Whether a definition, one of its faces, or one of its Room door
    /// states is legendary.
    fn may_be_legendary(&self, r: crate::card::CardRef) -> bool {
        let d = self.pool.get(r);
        d.is_legendary()
            || d.faces.iter().any(|f| self.pool.get(*f).is_legendary())
            || d.doors.as_ref().is_some_and(|x| {
                [x.root, x.left, x.right, x.both, x.none]
                    .into_iter()
                    .any(|s| self.pool.get(s).is_legendary())
            })
    }

    /// With two or more replacement effects in play, whether two of them
    /// could apply to one event, so that its player chooses the order (CR
    /// 616.1): two whose events are of one kind (`replaces_kind`). A
    /// battlefield "as this enters" effect applies only to its own permanent
    /// entering and is not counted (`DefFlags::has_replacements`); the
    /// entering permanent's own are judged where it enters.
    #[cold]
    #[inline(never)]
    fn replacements_may_meet(&self) -> bool {
        let mut seen = 0u16;
        let mut meets = |r: &crate::card::Replaces| {
            let k = replaces_kind(r);
            let met = seen & k != 0;
            seen |= k;
            met
        };
        if self.replacements.iter().any(|e| meets(&e.ability.replaces)) {
            return true;
        }
        // A permanent may have a replacement ability granted to it (as
        // `replace::candidates` looks).
        let granted = self.grant_sources > 0;
        for id in &self.battlefield {
            let o = &self.objects[*id];
            if !granted && !self.flags_of(o).has_replacements() {
                continue;
            }
            let Some(c) = self.characteristics(*id) else {
                continue;
            };
            for a in &c.abilities {
                if let crate::card::AbilityDef::Replacement(r) = self.pool.ability(*a)
                    && meets(&r.replaces)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Whether a shield counter on a permanent (CR 122.1c) and another
    /// replacement effect could apply to one event: a permanent has a
    /// shield counter, and some replacement effect replaces damage or
    /// destruction (or is of a kind `replaces_kind` does not sort). Asked
    /// only after a shield counter has been put on a permanent this game.
    #[cold]
    #[inline(never)]
    fn shield_may_meet(&self) -> bool {
        if !self
            .battlefield
            .iter()
            .any(|id| self.objects[*id].counters(CounterKind::Shield) > 0)
        {
            return false;
        }
        // `replaces_kind`'s bits for damage and for destruction.
        let meets = |r: &crate::card::Replaces| replaces_kind(r) & (1 | 1 << 7) != 0;
        if self.replacements.iter().any(|e| meets(&e.ability.replaces)) {
            return true;
        }
        let granted = self.grant_sources > 0;
        self.battlefield.iter().any(|id| {
            let o = &self.objects[*id];
            (granted || self.flags_of(o).has_replacements())
                && self.characteristics(*id).is_some_and(|c| {
                    c.abilities.iter().any(|a| {
                        matches!(self.pool.ability(*a),
                            crate::card::AbilityDef::Replacement(r) if meets(&r.replaces))
                    })
                })
        })
    }

    /// With two or more legendary permanents on the battlefield, whether
    /// an action with nothing new entering could meet the legend rule (CR
    /// 704.5j): two of them already share a name (a change of control, or
    /// an effect ending, can bring them under one player), or some
    /// permanent is not plainly its card (a copy, a transformed or
    /// face-down permanent, a copy exception, a card with faces, a
    /// phased-out permanent), whose name and supertypes could change with
    /// no spell resolving. What enters is judged by the stack and
    /// land-play checks of `may_need_mid_decision`.
    #[cold]
    #[inline(never)]
    fn legends_may_meet(&self) -> bool {
        if !self.phased_out.is_empty() {
            return true;
        }
        let mut names: SmallVec<[&str; 8]> = SmallVec::new();
        for id in &self.battlefield {
            let o = &self.objects[*id];
            let d = self.pool.get(o.def);
            if o.def != o.card || o.except.is_some() || !d.faces.is_empty() {
                // One that could never be legendary (a Room, an adventurer
                // card, with no legendary face or door) meets no legend;
                // making it legendary or naming it is `renamed`'s.
                if o.except.is_some()
                    || self.may_be_legendary(o.def)
                    || self.may_be_legendary(o.card)
                {
                    return true;
                }
                continue;
            }
            if self.legend_of(o) {
                let name = self.obj_name(o);
                if names.contains(&name) {
                    return true;
                }
                names.push(name);
            }
        }
        false
    }

    /// Whether a card exiled "until this leaves the battlefield" (CR
    /// 610.3) could ask a question as it returns with nothing on the
    /// stack: a replacement could meet it, or the card chooses as it
    /// enters ("as this enters, choose", read ahead, entering as a copy),
    /// or it is legendary (CR 704.5j, against a legend in play or another
    /// returning with it).
    #[cold]
    #[inline(never)]
    fn linked_return_may_ask(&self, replacers: usize) -> bool {
        // A card returning to its owner's hand (Kitesail Freebooter) asks
        // nothing: no replacement effect applies to a move to a hand
        // (`GameState::applies` knows moves to a graveyard or the
        // battlefield only).
        self.linked_exiles.iter().any(|le| {
            le.until
                && !le.to_hand
                && (replacers >= 1
                    || self.objects.get(le.card).is_some_and(|o| {
                        [o.def, o.card].into_iter().any(|r| {
                            let d = self.pool.get(r);
                            d.flags().has_enters_choice()
                                || d.read_ahead
                                // An Aura returning asks what it
                                // enchants (CR 303.4f).
                                || d.enchant().is_some()
                                || d.has_mid_choice()
                                || d.is_legendary()
                        })
                    }))
        })
    }

    /// Whether applying an action could ask a player a question in the
    /// middle of an event: which of several replacement effects applies
    /// first (CR 616.1; two or more effects must exist), or which legendary
    /// permanent to keep under the legend rule (CR 704.5j; two legendary
    /// permanents, or one and a legendary spell about to resolve). The
    /// `Engine` snapshots the state before an action when this holds.
    pub fn may_need_mid_decision(&self, action: Option<&crate::decision::Choice>) -> bool {
        let replacers = self.replacement_sources as usize + self.replacements.len();
        // A land play puts a permanent onto the battlefield with no spell
        // on the stack: a legendary land can meet its namesake (CR 704.5j)
        // and any land can meet a replacement effect as it enters.
        let land_play = match action {
            Some(crate::decision::Choice::PlayLand(id)) => self.objects.get(*id).is_some_and(|o| {
                let d = self.pool.get(o.def);
                (self.legendary_count >= 1 && d.is_legendary())
                    || (replacers >= 1 && d.modifies_entering())
                    || d.flags().has_enters_choice()
                    || d.flags().has_renames()
            }),
            // A modal double-faced card's land face (CR 712.12).
            Some(crate::decision::Choice::CastFace { card, face }) => self
                .objects
                .get(*card)
                .and_then(|o| self.pool.get(o.def).faces.get(usize::from(*face)))
                .is_some_and(|f| {
                    let d = self.pool.get(*f);
                    d.is_land()
                        && ((self.legendary_count >= 1 && d.is_legendary())
                            || (replacers >= 1 && d.modifies_entering())
                            || d.flags().has_enters_choice())
                }),
            // A mana ability resolves as it is activated and may ask for a
            // color (CR 605.3).
            // Or its cost takes several permanents of the player's choice
            // ("Sacrifice X Goats"), each asked as it is paid.
            Some(crate::decision::Choice::Activate { ability, .. }) => {
                self.pool.ability_asks(*ability)
                    || matches!(self.pool.ability(*ability),
                        crate::card::AbilityDef::Activated(a) if a.cost.picks_many())
            }
            _ => false,
        };
        land_play
            // A card begun on the battlefield from the opening hand (CR
            // 103.6a) enters like any permanent: "As this enchantment
            // enters, choose a creature type" (Leyline of Transformation,
            // CR 614.12) asks then. Once per such card a game.
            || matches!(self.flow, Flow::OpeningHand { .. })
            // A mana-boost trigger (CR 605.1b) resolves while mana is paid
            // and may ask for a color, during any payment.
            || self.mana_trigger_sources > 0
            || self.dredge_cards > 0
            // A cost of several permanents of the player's choice asks
            // for each as it is paid (CR 601.2h): a spell's, at whichever
            // action finishes casting it, or an ability's being activated
            // (its X or targets still to choose).
            || (self.pick_cost_cards > 0
                && !matches!(action, None | Some(crate::decision::Choice::Pass)))
            || (!matches!(self.flow, Flow::Priority)
                && self
                    .stack
                    .last()
                    .and_then(|t| self.objects.get(*t))
                    .and_then(|o| o.ability)
                    .is_some_and(|a| {
                        matches!(self.pool.ability(a.ability),
                            crate::card::AbilityDef::Activated(ab) if ab.cost.picks_many())
                    }))
            || (self.own_graveyard_replacers > 0 && replacers >= 1)
            // "If you would draw a card, instead look at the top three
            // cards ...": any draw may ask (Tomorrow, Azami's Familiar).
            || (self.pool.draw_effects && replacers >= 1)
            // "you may prevent X of that damage" (Battletide Alchemist):
            // an optional replacement asks as it would apply.
            || (self.pool.may_replacements && replacers >= 1)
            // "flip two coins and ignore one" (Krark's Thumb) asks which
            // as a coin is flipped, by whatever resolves.
            || (self.pool.coin_ignorers
                && self.replacement_sources >= 1
                && !self.stack.is_empty()
                && !self.stack_stays(action))
            // "If damage is prevented this way, you may have Channel Harm
            // deal that much damage to target creature.": a spell's
            // stored prevention asks as whatever damage it meets is dealt.
            || (!self.replacements.is_empty()
                && self
                    .replacements
                    .iter()
                    .any(|r| r.ability.then.iter().any(crate::card::Effect::asks)))
            // A card exiled "until this leaves the battlefield" comes back
            // with no spell or ability on the stack, at whatever event
            // removes its exiler (combat damage, a sacrifice): if a card
            // in the game chooses as it enters, or a replacement or a
            // legend could meet it, any action may ask.
            // Only a card exiled "until" comes back by itself, and only
            // what that card is decides whether its entering asks (most
            // linked exiles in random games are other cards: checking
            // the whole game's counts snapshotted every action).
            || (!self.linked_exiles.is_empty() && self.linked_return_may_ask(replacers))
            // Two replacement effects that could apply to one event
            // (CR 616.1).
            || (replacers >= 2 && self.replacements_may_meet())
            // A shield counter is one too (CR 122.1c), counted in neither.
            || (self.shield_counters && replacers >= 1 && self.shield_may_meet())
            || (self.legendary_count >= 2 && self.legends_may_meet())
            // An effect can make a permanent legendary or name it at any
            // time (CR 704.5j then asks which to keep).
            || self.renamed
            || self.token_copy_sources > 0
            // What is on the stack asks only as it resolves: not during an
            // action that leaves it be (`stack_stays`).
            || (!self.stack.is_empty() && !self.stack_stays(action) && self.stack.iter().any(|id| {
                let o = &self.objects[*id];
                let d = self.pool.get(o.def);
                // A spell or ability that asks something as it resolves
                // ("you may", enter as a copy), a legendary spell that
                // could meet its namesake (CR 704.5j), or one that puts a
                // permanent onto the battlefield whose own "enters with"
                // replacement (CR 614.1c) could meet one already in play.
                // What an ability returns from exile or copies is not known
                // until it resolves, so it could also be a legend meeting
                // its namesake. A copy could become legendary, which
                // `has_mid_choice` covers. An ability is judged by itself:
                // a copy's exceptions can add one its definition does not
                // have.
                // With a card that chooses as it enters ("As this land
                // enters, choose a color", CR 614.12) in the game, so may
                // anything that puts a permanent onto the battlefield.
                let choosers = self.enters_choice_cards > 0;
                match o.ability {
                    Some(a) => {
                        self.pool.ability_asks(a.ability)
                            || ((replacers >= 1 || self.legendary_count >= 1 || choosers)
                                && self.pool.ability_enters(a.ability))
                    }
                    None => {
                        d.has_mid_choice()
                            // "All nonland permanents are legendary."
                            // (Leyline of Singularity): the legend rule
                            // asks as it enters, before `renamed` is set.
                            || d.flags().has_renames()
                            || (self.legendary_count >= 1 && d.is_legendary())
                            || (replacers >= 1 && d.modifies_entering())
                            // "Other Spiders you control have riot."
                            // (Spider-Punk): another permanent's "you may"
                            // as this one enters.
                            || (replacers >= 1 && choosers && self.others_enter_may())
                            // A spell that makes a token copy or returns
                            // a card to the battlefield (Self-Reflection
                            // copying a legendary creature) is judged like
                            // an ability that does.
                            || ((choosers || replacers >= 1 || self.legendary_count >= 1)
                                && d.ability_ids.iter().any(|a| self.pool.ability_enters(*a)))
                    }
                }
            }))
    }

    /// Whether a permanent on the battlefield has a "you may" replacement
    /// of other permanents entering ("Other Spiders you control have
    /// riot.", Spider-Punk). Only asked with an enters-choice card in the
    /// game and a replacement source on the battlefield.
    #[cold]
    #[inline(never)]
    fn others_enter_may(&self) -> bool {
        self.battlefield.iter().any(|id| {
            self.pool
                .get(self.objects[*id].def)
                .abilities
                .iter()
                .any(|a| {
                    a.enters_may()
                        && matches!(a, crate::card::AbilityDef::Replacement(r)
                        if matches!(r.replaces, crate::card::Replaces::OthersEnter { .. }))
                })
        })
    }

    /// Whether `action` leaves the stack as it is, nothing on it resolving:
    /// a pass that hands priority on (not the last of the players' passes
    /// in succession, CR 117.4), casting a spell or activating an ability
    /// (it goes on top, CR 601.2a, 602.2a; a mana ability resolves at once,
    /// and `may_need_mid_decision` judges it by itself), or choosing a
    /// target for one being cast (CR 601.2c).
    fn stack_stays(&self, action: Option<&crate::decision::Choice>) -> bool {
        use crate::decision::Choice;
        match action {
            Some(Choice::Pass) => {
                matches!(self.flow, Flow::Priority)
                    && usize::from(self.consecutive_passes) + 1 < self.players_in_game().count()
            }
            Some(
                Choice::Cast(_)
                | Choice::CastGraveyardWay(_)
                | Choice::CastEvoke(_)
                | Choice::CastDash(_)
                | Choice::CastFree(_)
                | Choice::CastWarp(_)
                | Choice::CastSneak(_)
                | Choice::CastAlt(_)
                | Choice::CastBestow(_)
                | Choice::CastMutate(_)
                | Choice::CastOverload(_)
                | Choice::CastAwaken(_)
                | Choice::CastWebSlinging(_)
                | Choice::CastImpending(_)
                | Choice::CastDisturb(_)
                | Choice::Activate { .. },
            ) => matches!(self.flow, Flow::Priority),
            Some(Choice::Target(_)) => matches!(self.flow, Flow::Casting { .. }),
            _ => false,
        }
    }

    /// The cards in `p`'s graveyard: a token there until the next
    /// state-based check is not a card (CR 111.8, 704.5d).
    /// Cards in every player's exile ("there are seven or more cards in
    /// exile"); a token there is not a card (CR 111.8).
    pub fn cards_in_exile(&self) -> usize {
        self.players
            .iter()
            .flat_map(|p| p.exile.iter())
            .filter(|id| self.objects[**id].kind != ObjKind::Token)
            .count()
    }

    pub fn cards_in_graveyard(&self, p: PlayerId) -> usize {
        self.player(p)
            .graveyard
            .iter()
            .filter(|id| self.objects[**id].kind != ObjKind::Token)
            .count()
    }

    /// Permanent types (CR 110.4a) among the cards in `p`'s graveyard.
    pub fn permanent_types_in_graveyard(&self, p: PlayerId) -> u32 {
        use crate::card::CardType;
        let permanent = crate::card::TypeSet::of([
            CardType::Artifact,
            CardType::Battle,
            CardType::Creature,
            CardType::Enchantment,
            CardType::Land,
            CardType::Planeswalker,
        ]);
        let mut types = crate::card::TypeSet::default();
        for g in &self.player(p).graveyard {
            let o = &self.objects[*g];
            if o.kind != ObjKind::Token {
                types = types.union(self.pool.get(o.def).types);
            }
        }
        u32::try_from(permanent.iter().filter(|t| types.contains(*t)).count()).unwrap_or(u32::MAX)
    }

    /// Graveyards with at least `n` cards in them ("for each graveyard with
    /// seven or more cards in it").
    pub fn graveyards_with_at_least(&self, n: u32) -> u32 {
        u32::try_from(
            self.players_in_game()
                .filter(|p| self.cards_in_graveyard(*p) >= n as usize)
                .count(),
        )
        .unwrap_or(u32::MAX)
    }

    /// Federation: "the number of creature types among non-Borg creatures
    /// you control" (CR 205.3m), each type once; a changeling has every
    /// creature type the pool knows.
    fn creature_types_among(&self, group: &[(ObjId, Characteristics)]) -> u32 {
        if group
            .iter()
            .any(|(_, c)| crate::layers::creature_type_count(c) == u32::MAX)
        {
            let first = 5 + crate::card::NONCREATURE_SUBTYPES.len();
            let all = self.pool.subtype_count().saturating_sub(first);
            return u32::try_from(all).unwrap_or(u32::MAX);
        }
        let mut seen: SmallVec<[crate::card::Subtype; 16]> = SmallVec::new();
        for (_, c) in group {
            for s in &c.subtypes {
                if s.is_creature_type() && !seen.contains(s) {
                    seen.push(*s);
                }
            }
        }
        u32::try_from(seen.len()).unwrap_or(u32::MAX)
    }

    /// A count over a group of permanents with their characteristics
    /// (`CountExpr::ColorsAmong` and the like): colors, card types,
    /// counters, kinds of counters, different powers, or the most that
    /// share a creature type. 0 for any other count.
    pub fn group_count(
        &self,
        expr: &crate::card::CountExpr,
        group: &[(ObjId, Characteristics)],
    ) -> u32 {
        use crate::card::CountExpr;
        let n = match expr {
            CountExpr::ColorsAmong(_) => {
                let mut seen = crate::mana::ColorSet::default();
                for (_, c) in group {
                    for col in c.colors.iter() {
                        seen = seen.with(col);
                    }
                }
                seen.iter().count()
            }
            // Federation: "the number of creature types among non-Borg
            // creatures you control" (CR 205.3m), each type once.
            CountExpr::CreatureTypesAmong(_) => return self.creature_types_among(group),
            CountExpr::CardTypesAmong(_) => {
                return group
                    .iter()
                    .fold(crate::card::TypeSet::default(), |acc, (_, c)| {
                        acc.union(c.types)
                    })
                    .len();
            }
            CountExpr::CountersAmong(kind, _) => {
                return group
                    .iter()
                    .map(|(id, _)| self.objects[*id].counters(*kind))
                    .fold(0u32, u32::saturating_add);
            }
            CountExpr::CounterKindsAmong(_) => {
                let mut kinds: SmallVec<[CounterKind; 8]> = SmallVec::new();
                for (id, _) in group {
                    for (k, n) in &self.objects[*id].counters {
                        if *n > 0 && !kinds.contains(k) {
                            kinds.push(*k);
                        }
                    }
                }
                kinds.len()
            }
            CountExpr::DifferentPowers(_) => {
                let mut v: SmallVec<[i32; 16]> = group.iter().map(|(_, c)| c.power()).collect();
                v.sort_unstable();
                v.dedup();
                v.len()
            }
            // CR 702.73a: a changeling (or "all creature types") shares
            // each type; with no other types they share them all.
            CountExpr::SharingCreatureType(_) => {
                let all = |c: &Characteristics| {
                    c.has(Keyword::Changeling)
                        || c.subtypes
                            .contains(&crate::card::Subtype::ALL_CREATURE_TYPES)
                };
                let every = group.iter().filter(|(_, c)| all(c)).count();
                let mut best = every;
                let mut seen: SmallVec<[crate::card::Subtype; 16]> = SmallVec::new();
                for (_, c) in group.iter().filter(|(_, c)| !all(c)) {
                    for s in &c.subtypes {
                        if s.is_creature_type() && !seen.contains(s) {
                            seen.push(*s);
                            let n = group
                                .iter()
                                .filter(|(_, d)| !all(d) && d.subtypes.contains(s))
                                .count();
                            best = best.max(n + every);
                        }
                    }
                }
                best
            }
            // CR 205.3j: planeswalker types, from the printed subtypes
            // (the interner keeps them among the creature types).
            CountExpr::PlaneswalkerTypesAmong(_) => {
                let mut seen: SmallVec<[crate::card::Subtype; 8]> = SmallVec::new();
                for (_, c) in group {
                    for s in &self.pool.get(c.def).subtype_ids {
                        if s.is_creature_type() && !seen.contains(s) {
                            seen.push(*s);
                        }
                    }
                }
                seen.len()
            }
            // "different color pairs among permanents ... that are exactly
            // two colors".
            CountExpr::ColorPairsAmong(_) => {
                let mut seen: SmallVec<[crate::mana::ColorSet; 10]> = SmallVec::new();
                for (_, c) in group {
                    if c.colors.count() == 2 && !seen.contains(&c.colors) {
                        seen.push(c.colors);
                    }
                }
                seen.len()
            }
            _ => 0,
        };
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    /// Current characteristics of an object, computed through the layers
    /// (CR 613). Cached per `cversion`. Objects off the battlefield have
    /// their copiable values and the types statics give them there
    /// (`add_zone_types`), the only effect the engine applies elsewhere.
    pub fn characteristics(&self, id: ObjId) -> Option<Characteristics> {
        let obj = self.objects.get(id)?;
        if obj.zone != Zone::Battlefield {
            let mut c = self.base_characteristics(obj);
            if !self.spell_colors.is_empty()
                && obj.zone == Zone::Stack
                && let Some((_, set)) = self.spell_colors.iter().rev().find(|(s, _)| *s == id)
            {
                c.colors = *set;
            }
            return Some(c);
        }
        // The hit path stays small: called about 4,000 times a game, its
        // register saves and stack frame were a fifth of its cost while the
        // miss path (a layer pass) was inline.
        let cache = self.cache.0.borrow();
        let Some((v, derived)) = cache.as_ref() else {
            drop(cache);
            return self.characteristics_miss(id, obj);
        };
        if *v != self.cversion
            || (self.top_static_sources > 0 && self.cache.2.get() != self.top_key())
        {
            drop(cache);
            return self.characteristics_miss(id, obj);
        }
        // `Printed` is only derived when no battlefield object has an
        // `except` (layers::compute_battlefield), so the printed values are
        // the copiable values here; skipping the check keeps this hot path
        // a plain copy.
        debug_assert!(
            !matches!(derived, Derived::Printed) || (obj.except.is_none() && obj.sized == 0)
        );
        let out = match derived {
            Derived::Printed => Some(self.printed(obj.def)),
            Derived::Battlefield(map) => map.get(&id).copied(),
        };
        drop(cache);
        #[cfg(debug_assertions)]
        self.check_cache_hit(id, obj, out);
        out
    }

    /// Debug builds: the cache is only as good as the `cbump` discipline;
    /// check a sample of hits against a fresh pass (a stale cache stays
    /// stale until the next bump, so sampling still catches it).
    #[cfg(debug_assertions)]
    fn check_cache_hit(&self, id: ObjId, obj: &GameObject, out: Option<Characteristics>) {
        if self.debug_cache_sample() {
            let fresh = match crate::layers::compute_battlefield(self) {
                Derived::Printed => Some(self.base_characteristics(obj)),
                Derived::Battlefield(map) => map.get(&id).copied(),
            };
            assert_eq!(
                out,
                fresh,
                "stale characteristics cache for {}: a change that affects characteristics did not cbump",
                self.pool.get(obj.def).name
            );
        }
    }

    /// Debug builds: whether this cache hit is one of the sample checked
    /// against a fresh pass. One in 16, or one in N on a battlefield of N
    /// over 256 permanents (a game of thousands of tokens): each check is
    /// a whole layer pass, so a fixed rate made a loop over the
    /// battlefield quadratic and such a game never ended.
    #[cfg(debug_assertions)]
    fn debug_cache_sample(&self) -> bool {
        let n = self.battlefield.len();
        let every = if n > 256 {
            u32::try_from(n).unwrap_or(u32::MAX)
        } else {
            16
        };
        self.cache
            .1
            .replace(self.cache.1.get().wrapping_add(1))
            .is_multiple_of(every)
    }

    /// The characteristics cache made current and borrowed, for a loop
    /// that asks for many battlefield objects' characteristics (the
    /// state-based pass, the mana sources): one freshness check for the
    /// loop instead of one per object, and a reference instead of a copy.
    /// Nothing may change the state while it is held.
    pub fn battlefield_chars(&self) -> BattlefieldChars<'_> {
        // The same freshness test as `characteristics`: a lookup made while
        // the view is held must hit, not recompute under the borrow.
        let fresh = matches!(&*self.cache.0.borrow(), Some((v, _)) if *v == self.cversion)
            && (self.top_static_sources == 0 || self.cache.2.get() == self.top_key());
        if !fresh {
            let derived = crate::layers::compute_battlefield(self);
            *self.cache.0.borrow_mut() = Some((self.cversion, derived));
            if self.top_static_sources > 0 {
                self.cache.2.set(self.top_key());
            }
        }
        BattlefieldChars {
            pool: &self.pool,
            cache: self.cache.0.borrow(),
        }
    }

    /// `characteristics` of a battlefield object when the cache is stale:
    /// a layer pass, cached for this `cversion`.
    #[cold]
    #[inline(never)]
    fn characteristics_miss(&self, id: ObjId, obj: &GameObject) -> Option<Characteristics> {
        let derived = crate::layers::compute_battlefield(self);
        debug_assert!(
            !matches!(derived, Derived::Printed) || (obj.except.is_none() && obj.sized == 0)
        );
        let out = match &derived {
            Derived::Printed => Some(self.printed(obj.def)),
            Derived::Battlefield(map) => map.get(&id).copied(),
        };
        *self.cache.0.borrow_mut() = Some((self.cversion, derived));
        if self.top_static_sources > 0 {
            self.cache.2.set(self.top_key());
        }
        out
    }

    /// The cards on top of the libraries, as a key: a static ability that
    /// reads them (`StaticCondition::TopCard`, `CountExpr::LibraryTop`) is
    /// stale once one changes, which no `cbump` marks (a draw, a shuffle,
    /// a card put on top). Exact for two players.
    pub fn top_key(&self) -> u64 {
        let mut k = 0u64;
        for (i, p) in self.players.iter().enumerate() {
            let top = p
                .library
                .last()
                .map_or(0, |t| u64::from(self.objects[*t].def.0) + 1);
            // "as long as you have six or more unspent mana"
            // (`StaticCondition::UnspentMana`): the pools change with no
            // `cbump`, so their sizes are mixed in too.
            let mana = u64::from(self.unspent_mana(PlayerId(u8::try_from(i).unwrap_or(0))));
            // "for each unspent green mana you have" (Omnath, Locus of
            // Mana): the colors' amounts too.
            let colors = p
                .mana_pool
                .colored
                .iter()
                .fold(0u64, |a, n| a.wrapping_mul(31).wrapping_add(u64::from(*n)));
            k = k.rotate_left(32) ^ top ^ (mana << 20) ^ colors.rotate_left(40);
        }
        k
    }

    /// The mana of one color in `p`'s pool (CR 106.4), restricted mana
    /// included ("for each unspent green mana you have"); all of it
    /// without a color.
    pub fn unspent_mana_of(&self, p: PlayerId, color: Option<crate::mana::Color>) -> u32 {
        let Some(c) = color else {
            return self.unspent_mana(p);
        };
        let mut n = self.player(p).mana_pool.colored[c as usize];
        if !self.restricted_pool.is_empty() {
            n += u32::try_from(
                self.restricted_pool
                    .iter()
                    .filter(|u| u.player == p && u.mana == crate::mana::Mana::Colored(c))
                    .count(),
            )
            .unwrap_or(u32::MAX);
        }
        n
    }

    /// The mana in `p`'s pool (CR 106.4), restricted mana included:
    /// "you have six or more unspent mana".
    pub fn unspent_mana(&self, p: PlayerId) -> u32 {
        let pool = &self.player(p).mana_pool;
        let mut n = pool.colored.iter().sum::<u32>() + pool.colorless;
        if !self.restricted_pool.is_empty() {
            n += u32::try_from(
                self.restricted_pool
                    .iter()
                    .filter(|u| u.player == p)
                    .count(),
            )
            .unwrap_or(u32::MAX);
        }
        n
    }

    /// Printed characteristics of a card, before any effect.
    pub fn printed(&self, def: CardRef) -> Characteristics {
        self.pool
            .get(def)
            .printed
            .expect("definitions in a pool have printed characteristics")
    }

    /// An object's copiable values (CR 707.2): the printed characteristics
    /// of what it is (or is a copy of), plus what the copy effect's
    /// exceptions add (CR 707.9b). The starting point of the layers.
    #[inline]
    pub fn base_characteristics(&self, o: &GameObject) -> Characteristics {
        // The common case must stay a plain copy of the printed values: the
        // merge below, with its growable vectors, is kept out of line so it
        // does not weigh on every rules query (measured at 13% of an
        // effect-free game when it was inline).
        match o.except {
            None if o.sized == 0
                && o.marks & (OBJ_FACE_DOWN_EXILE | OBJ_MERGED) == 0
                && self.zone_type_sources == 0 =>
            {
                self.printed(o.def)
            }
            _ => self.base_characteristics_cold(o),
        }
    }

    /// `base_characteristics` off its common path: a copy, an X/X token,
    /// or a card exiled face down, which has no characteristics (CR
    /// 406.3a) for every count and filter that looks at it.
    #[cold]
    #[inline(never)]
    fn base_characteristics_cold(&self, o: &GameObject) -> Characteristics {
        if o.exiled_face_down() {
            let mut c = self.printed(self.pool.face_down(false));
            c.types = crate::card::TypeSet::default();
            c.subtypes = SubtypeSet::default();
            c.power = 0;
            c.toughness = 0;
            return c;
        }
        let mut c = self.printed_with_except(o.def, o.except, o.sized);
        if o.marks & OBJ_MERGED != 0 {
            self.add_merged_abilities(o, &mut c);
        }
        if self.zone_type_sources > 0 {
            self.add_zone_types(o, &mut c);
        }
        c
    }

    /// CR 702.140e, 730.2a: a merged permanent (or a copy of one) has the
    /// abilities of each of its components besides its top one's, as
    /// copiable values, while its definition is still the top one's.
    #[cold]
    #[inline(never)]
    fn add_merged_abilities(&self, o: &GameObject, c: &mut Characteristics) {
        let Some(m) = self
            .merged
            .iter()
            .find(|m| self.objects.get(m.perm).is_some_and(|x| std::ptr::eq(x, o)))
        else {
            return;
        };
        if m.top != o.def {
            return;
        }
        // Two cards of the same name each give theirs: an ability listed
        // twice triggers twice (two Insatiable Hemophages).
        for d in &m.defs {
            let p = self.printed(*d);
            c.keywords = c.keywords.union(p.keywords);
            for a in &p.abilities {
                if !c.abilities.is_full() {
                    c.abilities.push(*a);
                }
            }
        }
    }

    /// "the number of times this creature has mutated" (CR 702.140d).
    pub fn times_mutated(&self, id: ObjId) -> u32 {
        self.merged
            .iter()
            .find(|m| m.perm == id)
            .map_or(0, |m| u32::from(m.mutations))
    }

    /// "Creatures you control are the chosen type in addition to their
    /// other types. The same is true for creature spells you control and
    /// creature cards you own that aren't on the battlefield." (Leyline of
    /// Transformation, `Modification::OffBattlefieldToo`): the types such
    /// statics give `o` off the battlefield, a spell by its controller, a
    /// card elsewhere by its owner (CR 108.3, 110.2). Not a copiable value
    /// (CR 707.2): a copy is made from the definition, not from this. A
    /// token off the battlefield is not a card, an ability not a spell.
    #[cold]
    #[inline(never)]
    fn add_zone_types(&self, o: &GameObject, c: &mut Characteristics) {
        let who = match (o.zone, o.kind) {
            (Zone::Battlefield, _) | (_, ObjKind::Ability | ObjKind::Emblem) => return,
            (Zone::Stack, _) => o.controller,
            (_, ObjKind::Card) => o.owner,
            _ => return,
        };
        self.add_zone_types_for(who, c);
    }

    /// Whether battlefield permanent `id` was put there by the instruction
    /// now being carried out ("Return all creature cards from your
    /// graveyard to the battlefield"), with the permanents that are
    /// entering with it: its effects don't exist yet for them (CR
    /// 614.12, 603.2c).
    pub fn entered_together(&self, id: ObjId) -> bool {
        self.objects
            .get(id)
            .is_some_and(|o| o.timestamp >= self.batch_from)
            && self.this_way.as_ref().is_some_and(|log| {
                log.moved
                    .iter()
                    .any(|m| m.new == id && m.to == Zone::Battlefield)
            })
    }

    /// `add_zone_types` for a spell or card of `who`'s with
    /// characteristics `c`: a spell about to be cast, judged before it is
    /// on the stack ("Zombie spells you cast cost {1} less", CR 601.2f).
    pub fn add_zone_types_for(&self, who: PlayerId, c: &mut Characteristics) {
        if self.zone_type_sources == 0 {
            return;
        }
        let base = *c;
        for id in &self.battlefield {
            let src = &self.objects[*id];
            if src.controller != who {
                continue;
            }
            let def = self.pool.get(src.def);
            if !def.flags().has_zone_types() {
                continue;
            }
            for a in &def.abilities {
                let crate::card::AbilityDef::Static(sa) = a else {
                    continue;
                };
                if !sa
                    .parts
                    .iter()
                    .any(|m| matches!(m, Modification::OffBattlefieldToo))
                    || !sa.affected.matches_characteristics(&base)
                {
                    continue;
                }
                for m in &sa.parts {
                    let add = match m {
                        Modification::AddSubtype(t) => *t,
                        Modification::AddChosenType => match src.chosen {
                            Chosen::Subtype(t) => t,
                            _ => continue,
                        },
                        Modification::AllCreatureTypes => {
                            c.subtypes.retain(|x| !x.is_creature_type());
                            crate::card::Subtype::ALL_CREATURE_TYPES
                        }
                        _ => continue,
                    };
                    if !c.subtypes.contains(&add) {
                        c.subtypes.push(add);
                    }
                }
            }
        }
    }

    /// The characteristics of the card itself, face down in exile or not:
    /// what a player allowed to look at a face-down exiled card casts it
    /// as ("if it's an instant spell with mana value 2 or less", CR
    /// 406.3b, judged on the spell it would be).
    pub fn card_characteristics(&self, o: &GameObject) -> Characteristics {
        let mut c = match o.except {
            None if o.sized == 0 => self.printed(o.def),
            x => self.printed_with_except(o.def, x, o.sized),
        };
        if self.zone_type_sources > 0 {
            self.add_zone_types(o, &mut c);
        }
        c
    }

    #[cold]
    #[inline(never)]
    fn printed_with_except(
        &self,
        def: CardRef,
        except: Option<CardRef>,
        sized: u8,
    ) -> Characteristics {
        let mut c = self.printed(def);
        // CR 111.3, 707.2: an X/X token's X, then the exceptions over it
        // (CR 707.9b: "except it's 1/1").
        // "an X/1 red Elemental creature token" (Purphoros's
        // Intervention): a 0/1 definition keeps its toughness.
        if sized > 0 {
            if c.power != 0 || c.toughness == 0 {
                c.toughness = i16::from(sized);
            }
            c.power = i16::from(sized);
        }
        let Some(except) = except else {
            return c;
        };
        let xd = self.pool.get(except);
        // "except it's a 1/1 green Frog": its colors and creature types are
        // these instead (CR 707.9b).
        if let Some(ce) = xd.copy_except.as_ref().filter(|ce| ce.exactly) {
            c.subtypes.retain(|s| !s.is_creature_type());
            // "he's a legendary Human Mercenary Villain creature": no
            // colors named, its colors stay.
            if ce.colors != crate::mana::ColorSet::default() {
                c.colors = crate::mana::ColorSet::default();
            }
        }
        // "except it's a white Zombie in addition to its other types"
        // (embalm): white instead of its colors.
        if xd.copy_except.as_ref().is_some_and(|ce| ce.colors_exactly) {
            c.colors = crate::mana::ColorSet::default();
        }
        for s in &xd.except_subtype_ids {
            if !c.subtypes.contains(s) {
                c.subtypes.push(*s);
            }
        }
        if let Some(ce) = &xd.copy_except {
            c.keywords = c.keywords.union(ce.keywords);
            c.types = c.types.union(ce.types);
            for col in ce.colors.iter() {
                c.colors = c.colors.with(col);
            }
            if let Some((p, t)) = ce.pt {
                c.power = i16::try_from(p).unwrap_or(0);
                c.toughness = i16::try_from(t).unwrap_or(0);
            }
            if ce.not_legendary {
                c.supertypes = c.supertypes.without(crate::card::Supertype::Legendary);
            }
            if ce.legendary {
                c.supertypes = c.supertypes.with(crate::card::Supertype::Legendary);
            }
        }
        for a in &xd.except_ability_ids {
            c.abilities.push(*a);
        }
        c
    }

    /// Whether an Equipment may be attached to `host`: not if it "can't be
    /// equipped" (CR 301.5c).
    /// A filter's "with mana value 4 or 5" (`StatusQuals::mana_value_range`,
    /// "with mana cost {0} or {1}") and "with power 4, 5, or 6"
    /// (`stat_span`), for `status_ok`.
    fn value_ranges_ok(&self, f: &crate::card::ObjFilter, id: ObjId, o: &GameObject) -> bool {
        if let Some(span) = f.status.stat_span
            && !self.stat_span_ok(span, id, o)
        {
            return false;
        }
        if let Some((lo, hi)) = f.status.mana_value_range {
            let mv = self.mana_value(o);
            if mv != u32::from(lo) && mv != u32::from(hi) {
                return false;
            }
            if !crate::card::generic_cost_fits(f, &self.pool.get(o.def).mana_cost) {
                return false;
            }
        }
        true
    }

    /// "with power 4, 5, or 6", "with mana value 4, 5, or 6"
    /// (`StatusQuals::stat_span`): the stat from `lo` to `hi`, both
    /// included.
    fn stat_span_ok(
        &self,
        (stat, lo, hi): (crate::card::Stat, u8, u8),
        id: ObjId,
        o: &GameObject,
    ) -> bool {
        let v = match stat {
            crate::card::Stat::ManaValue => {
                let cost = &self.pool.get(o.def).mana_cost;
                let mut mv = self.mana_value(o);
                // CR 202.3b: on the stack, X is the value chosen.
                if o.zone == Zone::Stack && cost.has_x() {
                    let xs = cost
                        .symbols()
                        .iter()
                        .filter(|s| **s == crate::mana::ManaSymbol::X)
                        .count();
                    mv += u32::try_from(xs).unwrap_or(1) * self.x_of(id);
                }
                i64::from(mv)
            }
            crate::card::Stat::Power => self
                .characteristics(id)
                .map_or(i64::MIN, |c| i64::from(c.power)),
            crate::card::Stat::Toughness => self
                .characteristics(id)
                .map_or(i64::MIN, |c| i64::from(c.toughness)),
        };
        (i64::from(lo)..=i64::from(hi)).contains(&v)
    }

    /// Whether Equipment `equipment` may be attached to `host` by its own
    /// "can be attached only to ..." (`AbilityDef::AttachOnly`, Gate
    /// Smasher; CR 301.5c). Without one, always.
    pub fn attach_only_ok(&self, equipment: ObjId, host: ObjId) -> bool {
        let Some(o) = self.objects.get(equipment) else {
            return true;
        };
        if !self
            .pool
            .get(o.def)
            .abilities
            .iter()
            .any(|a| matches!(a, crate::card::AbilityDef::AttachOnly(_)))
        {
            return true;
        }
        let Some(ec) = self.characteristics(equipment) else {
            return true;
        };
        ec.abilities.iter().all(|a| {
            let crate::card::AbilityDef::AttachOnly(f) = self.pool.ability(*a) else {
                return true;
            };
            let Some(h) = self.objects.get(host) else {
                return false;
            };
            self.characteristics(host).is_some_and(|c| {
                f.matches(host, h.controller, &c, Some(equipment), Some(o.controller))
            }) && self.status_ok(f, host)
        })
    }

    pub fn can_be_equipped(&self, host: ObjId) -> bool {
        !self
            .characteristics(host)
            .is_some_and(|c| c.has(Keyword::CantBeEquipped))
    }

    /// Whether an Aura with enchant `spec`, or an Equipment (CR 301.5c,
    /// `TargetSpec::Creature`), may be attached to `target` (CR 303.4c,
    /// 704.5n). Unlike targeting, hexproof and the "you control" of equip
    /// do not matter here.
    /// The game-state parts of a filter (`ObjFilter::needs_state`): tapped,
    /// attacking, blocking, and mana value.
    pub fn status_ok(&self, f: &crate::card::ObjFilter, id: ObjId) -> bool {
        if !f.needs_state() {
            return true;
        }
        // With an alternative, one side must match whole: its
        // characteristics and its state.
        if let Some(alt) = &f.or {
            let Some(o) = self.objects.get(id) else {
                return false;
            };
            let Some(c) = self.characteristics(id) else {
                return false;
            };
            // Neither side has state to judge ("a Swamp or a Mountain"):
            // the sides' characteristics, without a copy of the filter.
            // A side relative to the source ("Syr Carah or an instant or
            // sorcery spell you control": `this`) has no source here; the
            // caller has matched the characteristics with it.
            if !f.needs_state_own() && !alt.needs_state() {
                return f.relation != crate::card::Relation::Any
                    || alt.relation != crate::card::Relation::Any
                    || f.matches(id, o.controller, &c, None, None);
            }
            let mut base = f.clone();
            base.or = None;
            let side = |g: &crate::card::ObjFilter| {
                g.matches(id, o.controller, &c, None, None) && self.status_ok(g, id)
            };
            return side(&base) || side(alt);
        }
        let Some(o) = self.objects.get(id) else {
            return false;
        };
        if let Some(t) = f.tapped
            && o.tapped != t
        {
            return false;
        }
        if f.damaged && o.damage == 0 && !o.deathtouch_damage {
            return false;
        }
        if f.attacking
            && !self
                .combat
                .as_ref()
                .is_some_and(|cb| cb.attackers.iter().any(|a| a.id == id))
        {
            return false;
        }
        if f.blocking
            && self
                .combat
                .as_ref()
                .is_none_or(|cb| cb.blocked_by(id).is_none())
        {
            return false;
        }
        // "with power greater than its base power" (Kutzil, Malamet
        // Exemplar).
        if f.status.power_over_base
            && self
                .characteristics(id)
                .is_none_or(|c| crate::layers::base_power(self, id).is_none_or(|b| c.power <= b))
        {
            return false;
        }
        // An unfilled "with mana value X" doesn't restrict (`source_filter`).
        if let Some((cmp, n)) = f.mana_value
            && !f.status.mana_value_x
            && !f.status.spent_colors
        {
            let cost = &self.pool.get(o.def).mana_cost;
            let mut mv = self.mana_value(o);
            // CR 202.3b: on the stack, X is the value chosen for it.
            if o.zone == Zone::Stack && cost.has_x() {
                let xs = cost
                    .symbols()
                    .iter()
                    .filter(|s| **s == crate::mana::ManaSymbol::X)
                    .count();
                mv += u32::try_from(xs).unwrap_or(1) * self.x_of(id);
            }
            if !cmp.holds(mv, u32::from(n)) {
                return false;
            }
        }
        if !self.value_ranges_ok(f, id, o) {
            return false;
        }
        if let Some(stat) = f.status.greatest
            && !self.is_greatest(f, stat, id, o)
        {
            return false;
        }

        // "that doesn't have the same name as a token you control".
        if let Some(g) = &f.name_unlike
            && !self.name_unlike_ok(g, id, o)
        {
            return false;
        }
        // "with the same name as a legendary permanent you control".
        if let Some(g) = &f.name_like
            && !self.name_like_ok(g, id, o)
        {
            return false;
        }
        !f.status.any() || self.status_quals_ok(f.status, id, o)
    }

    /// "that doesn't have the same name as another permanent you control"
    /// (`ObjFilter::name_unlike`): no other permanent `id`'s controller
    /// controls matching `g` has its name (its definition, CR 201.2).
    fn name_unlike_ok(&self, g: &crate::card::ObjFilter, id: ObjId, o: &GameObject) -> bool {
        let Some(c) = self.characteristics(id) else {
            return true;
        };
        if self.pool.is_face_down(c.def) {
            return true;
        }
        let mut g = g.clone();
        g.relation = crate::card::Relation::Any;
        // "a Room card that doesn't have the same name as a Room you
        // control" (Central Elevator): a Room has its unlocked doors'
        // names, a Room card elsewhere both halves' (CR 201.2c: one name
        // in common is the same name).
        let rooms = self.room_count > 0;
        let names = if rooms {
            self.room_names(id)
        } else {
            smallvec::SmallVec::new()
        };
        !self.battlefield.iter().any(|&x| {
            x != id
                && self.objects[x].controller == o.controller
                && self.characteristics(x).is_some_and(|cx| {
                    let same = if rooms
                        && (self.pool.get(cx.def).doors.is_some()
                            || self.pool.get(c.def).doors.is_some())
                    {
                        self.room_names(x).iter().any(|n| names.contains(n))
                    } else {
                        cx.def == c.def
                    };
                    same && g.matches(x, o.controller, &cx, None, Some(o.controller))
                        && self.status_ok(&g, x)
                })
        })
    }

    /// "with the same name as a legendary permanent you control"
    /// (`ObjFilter::name_like`): another permanent `id`'s controller
    /// controls matching `g` has its name (CR 201.2); a face-down object
    /// has none.
    fn name_like_ok(&self, g: &crate::card::ObjFilter, id: ObjId, o: &GameObject) -> bool {
        let Some(c) = self.characteristics(id) else {
            return false;
        };
        if self.pool.is_face_down(c.def) {
            return false;
        }
        let mut g = g.clone();
        g.relation = crate::card::Relation::Any;
        // "with the same name as a card in your graveyard" (Frostpyre
        // Arcanist): the cards in its controller's (owner's) graveyard.
        if std::mem::take(&mut g.status.in_graveyard) {
            let name = &self.pool.get(c.def).name;
            return self.player(o.controller).graveyard.iter().any(|&x| {
                x != id
                    && self.characteristics(x).is_some_and(|cx| {
                        self.pool.get(cx.def).name == *name
                            && g.matches(x, o.controller, &cx, None, Some(o.controller))
                    })
            });
        }
        // "if it has the same name as a permanent" (Mitotic Manipulation):
        // anyone's permanent when the filter names no controller.
        let anyone = g.who.is_none();
        self.battlefield.iter().any(|&x| {
            x != id
                && (anyone || self.objects[x].controller == o.controller)
                && self.characteristics(x).is_some_and(|cx| {
                    cx.def == c.def
                        && g.matches(x, o.controller, &cx, None, Some(o.controller))
                        && self.status_ok(&g, x)
                })
        })
    }

    /// "with the greatest power among creatures they control": `id`, on
    /// the battlefield, has a `stat` no smaller than any other permanent
    /// its controller controls matching `f` without the comparison.
    fn is_greatest(
        &self,
        f: &crate::card::ObjFilter,
        stat: crate::card::Stat,
        id: ObjId,
        o: &GameObject,
    ) -> bool {
        // "the creature card in your graveyard with the greatest power"
        // (Desecrator Hag): among the matching cards of that graveyard,
        // as printed.
        if o.zone == Zone::Graveyard {
            let mut g = f.clone();
            g.status.greatest = None;
            g.who = None;
            let value = |x: ObjId| -> i64 {
                let c = self.base_characteristics(&self.objects[x]);
                match stat {
                    crate::card::Stat::Power => i64::from(c.power),
                    crate::card::Stat::Toughness => i64::from(c.toughness),
                    crate::card::Stat::ManaValue => i64::from(self.mana_value(&self.objects[x])),
                }
            };
            let mine = value(id);
            let least = f.status.least;
            return self.player(o.owner).graveyard.iter().all(|&x| {
                x == id
                    || !g.matches(
                        x,
                        o.owner,
                        &self.base_characteristics(&self.objects[x]),
                        None,
                        None,
                    )
                    || !self.status_ok(&g, x)
                    || if least {
                        value(x) >= mine
                    } else {
                        value(x) <= mine
                    }
            });
        }
        if o.zone != Zone::Battlefield {
            return false;
        }
        let mut g = f.clone();
        g.status.greatest = None;
        g.who = None;
        g.relation = crate::card::Relation::Any;
        let value = |x: ObjId| -> Option<i64> {
            let c = self.characteristics(x)?;
            Some(match stat {
                crate::card::Stat::Power => i64::from(c.power),
                crate::card::Stat::Toughness => i64::from(c.toughness),
                crate::card::Stat::ManaValue => i64::from(self.mana_value(self.objects.get(x)?)),
            })
        };
        let Some(mine) = value(id) else {
            return false;
        };
        let all = f.status.greatest_all;
        // "with the least power": none lesser.
        let least = f.status.least;
        self.battlefield.iter().all(|&x| {
            x == id
                || (!all && self.objects[x].controller != o.controller)
                || !self
                    .characteristics(x)
                    .is_some_and(|c| g.matches(x, o.controller, &c, None, None))
                || !self.status_ok(&g, x)
                || value(x).is_none_or(|v| if least { v >= mine } else { v <= mine })
        })
    }

    /// The qualifiers of `StatusQuals` about the card `o` itself: "with
    /// {X} in its mana cost" (CR 107.3), "that has an Adventure" (CR
    /// 715.2a; not an Adventure spell on the stack, whose definition is
    /// the Adventure's own).
    pub fn card_quals_ok(q: &crate::card::StatusQuals, def: &crate::card::CardDef) -> bool {
        (!q.x_in_cost || def.mana_cost.has_x())
            && (!q.no_x_cost || !def.mana_cost.has_x())
            && (!q.phyrexian_cost
                || def.mana_cost.symbols().iter().any(|s| {
                    matches!(
                        s,
                        crate::mana::ManaSymbol::Phyrexian(_)
                            | crate::mana::ManaSymbol::HybridPhyrexian(..)
                    )
                }))
            && q.cost_symbol.is_none_or(|c| {
                def.mana_cost
                    .devotion(crate::mana::ColorSet::of([c]))
                    > 0
            })
            && (!q.adventure || def.layout == crate::card::Layout::Adventure)
            && (!q.has_warp || def.warp.is_some())
            && (!q.has_kicker
                || def.kicker.is_some()
                || def.kicker_cost.is_some()
                || def.multikicker.is_some())
            && (!q.has_modular || def.modular > 0)
            && (!q.has_awaken || def.awaken.is_some())
            // CR 702.29: cycling or typecycling, as printed.
            && (!q.has_cycling
                || def.abilities.iter().any(
                    |a| matches!(a, crate::card::AbilityDef::Activated(x) if x.cycling),
                ))
            // CR 702.87a: "Level up [cost]" is "[Cost]: Put a level counter
            // on this. Activate only as a sorcery."
            && (!q.has_level_up
                || def.abilities.iter().any(|a| {
                    matches!(a, crate::card::AbilityDef::Activated(x)
                        if x.sorcery_speed
                            && matches!(
                                x.effects.as_slice(),
                                [crate::card::Effect::AddCounters {
                                    kind: crate::card::CounterKind::Level,
                                    to: crate::card::Recipient::Source,
                                    ..
                                }]
                            ))
                }))
            // "with flashback or disturb": either.
            && match (q.has_flashback, q.has_disturb) {
                (false, false) => true,
                (true, false) => {
                    def.flashback.is_some() && !def.retrace && def.graveyard_cast.is_none()
                }
                (false, true) => def.disturb.is_some(),
                (true, true) => {
                    def.disturb.is_some()
                        || (def.flashback.is_some() && !def.retrace && def.graveyard_cast.is_none())
                }
            }
    }

    /// The qualifiers of `StatusQuals` judged against a player, `you`
    /// (`StatusQuals::player_quals`): "that's attacking you or a
    /// planeswalker you control" (CR 506.3), "that dealt damage to you this
    /// turn".
    pub fn player_quals_ok(&self, q: &crate::card::StatusQuals, id: ObjId, you: PlayerId) -> bool {
        (!q.attacking_you
            || self
                .combat
                .as_ref()
                .and_then(|cb| cb.attacker(id))
                .is_some_and(|a| match a.attacking {
                    Target::Player(p) => p == you,
                    Target::Object(pw) => self.objects.get(pw).is_some_and(|o| {
                        o.controller == you
                            && self
                                .characteristics(pw)
                                .is_some_and(|c| c.types.contains(CardType::Planeswalker))
                    }),
                }))
            && (!q.attacking_opponent
                || self
                    .combat
                    .as_ref()
                    .and_then(|cb| cb.attacker(id))
                    .is_some_and(|a| matches!(a.attacking, Target::Player(p) if p != you)))
            && (!q.attacking_you_player
                || self
                    .combat
                    .as_ref()
                    .and_then(|cb| cb.attacker(id))
                    .is_some_and(|a| a.attacking == Target::Player(you)))
            && (!q.damaged_you || self.damaged_players_this_turn.contains(&(id, you)))
            && (!q.entered_since_your_last_turn
                || self.objects.get(id).is_some_and(|o| {
                    o.zone == Zone::Battlefield
                        && self
                            .last_turn_ended_at
                            .iter()
                            .find(|(p, _)| *p == you)
                            .is_none_or(|(_, t)| o.timestamp >= *t)
                }))
            && (!q.entered_under_you_this_turn
                || (self.entered_this_turn.contains(&(you, id))
                    && self
                        .objects
                        .get(id)
                        .is_some_and(|o| o.zone == Zone::Battlefield)))
    }

    /// Whether `id` has an activated ability, mana abilities included (CR
    /// 602.1, 605.1a; `StatusQuals::has_activated`): a permanent's as it
    /// has them now, a card's elsewhere as printed, a land the mana
    /// ability of each basic land type it has (CR 305.6).
    #[cold]
    #[inline(never)]
    fn has_activated_ability(&self, id: ObjId, o: &GameObject) -> bool {
        self.has_ability_of(id, o, true, true)
    }

    /// `has_activated_ability` for mana abilities only (`mana`), for
    /// activated abilities that aren't mana abilities only (`nonmana`), or
    /// both.
    #[cold]
    #[inline(never)]
    fn has_ability_of(&self, id: ObjId, o: &GameObject, mana: bool, nonmana: bool) -> bool {
        use crate::card::AbilityDef;
        let c = if o.zone == Zone::Battlefield {
            self.characteristics(id)
        } else {
            Some(self.base_characteristics(o))
        };
        c.is_some_and(|c| {
            (mana && c.is_land() && c.subtypes.iter().any(|s| s.basic_color().is_some()))
                || c.abilities.iter().any(|a| match self.pool.ability(*a) {
                    AbilityDef::Activated(ab) => {
                        if ab.is_mana_ability() {
                            mana
                        } else {
                            nonmana
                        }
                    }
                    AbilityDef::TapForMana(_)
                    | AbilityDef::SacForMana(_)
                    | AbilityDef::RestrictedMana { .. } => mana,
                    _ => false,
                })
        })
    }

    /// The qualifiers of `StatusQuals` for `id` (`status_ok`).
    #[allow(clippy::too_many_lines)] // one check per qualifier
    fn status_quals_ok(&self, q: crate::card::StatusQuals, id: ObjId, o: &GameObject) -> bool {
        if (q.x_in_cost
            || q.cost_symbol.is_some()
            || q.adventure
            || q.has_warp
            || q.has_flashback
            || q.has_kicker
            || q.has_modular
            || q.has_disturb
            || q.has_awaken
            || q.has_cycling
            || q.phyrexian_cost
            || q.no_x_cost
            || q.has_level_up)
            && !Self::card_quals_ok(&q, self.pool.get(o.def))
        {
            return false;
        }
        if q.has_activated && !self.has_activated_ability(id, o) {
            return false;
        }
        if (q.has_mana_ability && !self.has_ability_of(id, o, true, false))
            || (q.has_nonmana_activated && !self.has_ability_of(id, o, false, true))
            || (q.could_produce_c
                && (o.zone != Zone::Battlefield || !self.could_produce_colorless(id)))
        {
            return false;
        }
        if let Some(b) = q.blocked {
            // CR 509.1h: blocked or unblocked only once blockers are
            // declared, and only while attacking.
            let declared = matches!(
                self.step,
                crate::turn::Step::DeclareBlockers
                    | crate::turn::Step::FirstStrikeDamage
                    | crate::turn::Step::CombatDamage
                    | crate::turn::Step::EndOfCombat
            );
            let ok = declared
                && self
                    .combat
                    .as_ref()
                    .and_then(|cb| cb.attacker(id))
                    .is_some_and(|a| a.blocked == b);
            if !ok {
                return false;
            }
        }
        if let Some(e) = q.enchanted {
            // CR 303.4: an Aura attached to it.
            let enchanted = o.zone == Zone::Battlefield
                && self.battlefield.iter().any(|a| {
                    self.objects[*a].attached_to == Some(id)
                        && self
                            .characteristics(*a)
                            .is_some_and(|c| c.has_subtype(crate::card::Subtype::AURA))
                });
            if enchanted != e {
                return false;
            }
        }
        // "with a Communicator attached to it": a permanent of that subtype.
        if let Some(sub) = q.attached_sub
            && !(o.zone == Zone::Battlefield
                && self.battlefield.iter().any(|a| {
                    self.objects[*a].attached_to == Some(id)
                        && self.characteristics(*a).is_some_and(|c| c.has_subtype(sub))
                }))
        {
            return false;
        }
        // CR 301.5: an Equipment attached to it.
        if q.equipped
            && !(o.zone == Zone::Battlefield
                && self.battlefield.iter().any(|a| {
                    self.objects[*a].attached_to == Some(id)
                        && self
                            .characteristics(*a)
                            .is_some_and(|c| c.has_subtype(crate::card::Subtype::EQUIPMENT))
                }))
        {
            return false;
        }
        if q.entered_this_turn
            && (o.zone != Zone::Battlefield || o.timestamp < self.turn_started_at)
        {
            return false;
        }
        if q.dealt_damage && !self.dealt_damage_this_turn.contains(&id) {
            return false;
        }
        // CR 506.5: the only attacking creature.
        if q.attacking_alone
            && !self
                .combat
                .as_ref()
                .is_some_and(|c| c.attackers.len() == 1 && c.attackers[0].id == id)
        {
            return false;
        }
        // "that you've put one or more +1/+1 counters on this turn": by
        // its controller.
        if q.counters_put
            && !self
                .counters_put_this_turn
                .iter()
                .any(|&(x, by, plus)| x == id && by == o.controller && plus)
        {
            return false;
        }
        // "card in a graveyard that was put there this turn", "... from the
        // battlefield this turn".
        if q.put_there_this_turn
            && (o.zone != Zone::Graveyard
                || o.timestamp < self.turn_started_at
                || (q.from_battlefield && !o.cast.from_battlefield()))
        {
            return false;
        }
        if q.blocked_this_turn && !self.blockers_this_turn.contains(&id) {
            return false;
        }
        if q.activated_this_turn && !self.loyalty_activated.contains(&id) {
            return false;
        }
        // "target nonattacking creature".
        if q.nonattacking
            && self
                .combat
                .as_ref()
                .is_some_and(|cb| cb.attackers.iter().any(|a| a.id == id))
        {
            return false;
        }
        if q.attacked_this_turn && !self.attackers_this_turn.contains(&id) {
            return false;
        }
        if q.attacked_or_blocked_this_turn
            && !self.attackers_this_turn.contains(&id)
            && !self.blockers_this_turn.contains(&id)
        {
            return false;
        }
        // "that wasn't cast" (a copy, CR 707.10), "that wasn't cast from
        // its owner's hand".
        if (q.not_cast || q.not_cast_from_hand)
            && !(o.zone == Zone::Stack
                && match o.cast.cast_from() {
                    None => true,
                    Some(z) => q.not_cast_from_hand && z != Zone::Hand,
                })
        {
            return false;
        }
        // "the second spell cast this turn": its place among every
        // player's spells cast this turn (CR 601.2i).
        if let Some(n) = q.nth_cast_this_turn
            && !(o.zone == Zone::Stack
                && self
                    .cast_this_turn
                    .get(usize::from(n).wrapping_sub(1))
                    .map(|r| r.spell)
                    == Some(id))
        {
            return false;
        }
        // CR 722.3c: the copy cast from a prepared permanent remembers it
        // in `attached_to` (unused on the stack otherwise).
        if q.prepared_spell && !(o.zone == Zone::Stack && o.cast.copy() && o.attached_to.is_some())
        {
            return false;
        }
        // "a modal spell" (CR 700.2).
        if q.modal && !(o.zone == Zone::Stack && o.ability.is_none() && self.modes_of(id).is_some())
        {
            return false;
        }
        if q.modified
            && !self.modified(
                id,
                |a| {
                    self.characteristics(a)
                        .is_some_and(|c| c.has_subtype(crate::card::Subtype::EQUIPMENT))
                },
                |a| {
                    self.characteristics(a)
                        .is_some_and(|c| c.has_subtype(crate::card::Subtype::AURA))
                },
            )
        {
            return false;
        }
        // "Aura attached to a creature" (CR 303.4): what it is attached
        // to, as it is now.
        if let Some(on) = q.on {
            let ok = o.attached_to.is_some_and(|h| {
                self.characteristics(h).is_some_and(|c| match on {
                    crate::card::OnHost::Creature => c.is_creature(),
                    crate::card::OnHost::Land => c.is_land(),
                    crate::card::OnHost::CreatureYouControl => {
                        c.is_creature()
                            && self
                                .objects
                                .get(h)
                                .is_some_and(|ho| ho.controller == o.controller)
                    }
                })
            });
            if !ok {
                return false;
            }
        }
        // CR 903.3: the game has no commanders; an unfilled "except for
        // tokens you control" matches nothing.
        if q.commander.is_some() || q.except_your_tokens {
            return false;
        }
        // CR 708.2: a face-down permanent; CR 708.2a: it has no name.
        if (q.face_down || q.nameless) && !self.pool.is_face_down(o.def) {
            return false;
        }
        if q.face_up && self.pool.is_face_down(o.def) {
            return false;
        }
        // "enchanted by an Aura you control": with no player judging,
        // nothing (`attack_banned` and the layers judge it).
        if q.aura_yours {
            return false;
        }
        // CR 702.33d: a kicked spell, its kicker (or multikicker) paid; a
        // promised gift keeps the same flag.
        if q.kicked {
            let def = self.pool.get(o.def);
            if !(o.cast.kicked()
                && (def.kicker.is_some() || def.kicker_cost.is_some() || def.multikicker.is_some()))
            {
                return false;
            }
        }
        // CR 701.27g: "transformed permanent", a double-faced permanent
        // with its back face up.
        if q.transformed && !self.is_transformed(o) {
            return false;
        }
        // CR 701.60: "suspected creature".
        if q.suspected
            .is_some_and(|s| s != (o.zone == Zone::Battlefield && o.suspected()))
        {
            return false;
        }
        // "with a morph ability" (CR 702.37): a face-down permanent has no
        // abilities (CR 708.2).
        if q.morph && !self.pool.get(o.def).has_morph() {
            return false;
        }
        // "with toxic" (CR 702.164): a toxic ability among its current ones.
        if q.toxic
            && !self.characteristics(id).is_some_and(|c| {
                c.abilities
                    .iter()
                    .any(|a| matches!(self.pool.ability(*a), crate::card::AbilityDef::Toxic(_)))
            })
        {
            return false;
        }
        // "with a +1/+1 counter on it" (CR 122.1).
        if q.counter.is_some_and(|c| !o.counters_match(c)) {
            return false;
        }
        q.token.is_none_or(|t| (o.kind == ObjKind::Token) == t)
    }

    /// Whether the spell `obj` targets what `t` asks for, judged by
    /// `you`.
    pub(crate) fn spell_targets(
        &self,
        obj: &GameObject,
        t: &crate::card::SpellTargets,
        you: PlayerId,
        source: Option<ObjId>,
    ) -> bool {
        // "with a single target", "that targets only a single creature
        // you control": one target, however many times it was chosen.
        if t.single {
            let Some(first) = obj.targets.first() else {
                return false;
            };
            if obj.targets.iter().any(|x| x != first) {
                return false;
            }
            if !t.player && !t.you && !t.opponent && t.filter.is_none() {
                return true;
            }
        }
        obj.targets.iter().any(|x| match *x {
            Target::Player(p) => t.player || (t.you && p == you) || (t.opponent && p != you),
            Target::Object(o) => t.filter.as_ref().is_some_and(|f| {
                self.objects
                    .get(o)
                    .is_some_and(|ob| ob.zone == Zone::Battlefield)
                    && self.characteristics(o).is_some_and(|c| {
                        f.matches(o, self.objects[o].controller, &c, source, Some(you))
                    })
                    && self.status_ok(f, o)
            }),
        })
    }

    /// CR 702.16c: a permanent with protection can't be enchanted or
    /// equipped by something with the quality.
    pub fn protected_attachment(&self, attachment: ObjId, target: ObjId) -> bool {
        match (
            self.characteristics(target),
            self.characteristics(attachment),
        ) {
            (Some(t), Some(a)) => t.protected_from(
                &a,
                self.objects[attachment].controller != self.objects[target].controller,
                &self.pool,
                false,
            ),
            _ => false,
        }
    }

    /// The player an "Enchant player" Aura is attached to ("enchanted
    /// player", CR 303.4), as it last was on the battlefield if it has left
    /// (CR 608.2h).
    pub fn attached_player_of(&self, aura: ObjId) -> Option<PlayerId> {
        match self.objects.get(aura) {
            Some(o) if o.zone == Zone::Battlefield => o.attached_player(),
            _ => self.lki.get(&aura).and_then(|l| l.object.attached_player()),
        }
    }

    pub fn is_legal_attachment(&self, spec: TargetSpec, target: ObjId) -> bool {
        let Some(obj) = self.objects.get(target) else {
            return false;
        };
        if obj.zone != Zone::Battlefield {
            return false;
        }
        let Some(c) = self.characteristics(target) else {
            return false;
        };
        match spec {
            TargetSpec::Any
            | TargetSpec::AnyOther
            | TargetSpec::AnyOtherHost
            | TargetSpec::AnyDamaged
            | TargetSpec::Creature
            | TargetSpec::CreatureYouControl
            | TargetSpec::OtherCreature
            | TargetSpec::NonlegendaryCreatureYouControl
            | TargetSpec::AttackingOrBlockingCreature
            | TargetSpec::AttackingCreature
            | TargetSpec::BlockingCreature => c.is_creature(),
            TargetSpec::TappedCreature => c.is_creature() && obj.tapped,
            TargetSpec::CreatureWithSubtype(s) => c.is_creature() && c.has_subtype(s),
            TargetSpec::ArtifactCreatureOrLand => {
                c.is_creature() || c.is_land() || c.types.contains(CardType::Artifact)
            }
            TargetSpec::ArtifactOrEnchantment => {
                c.types.contains(CardType::Artifact) || c.types.contains(CardType::Enchantment)
            }
            TargetSpec::Artifact => c.types.contains(CardType::Artifact),
            TargetSpec::Enchantment => c.types.contains(CardType::Enchantment),
            TargetSpec::Permanent | TargetSpec::OtherPermanent => true,
            TargetSpec::Land => c.is_land(),
            TargetSpec::CreatureOrPlaneswalker => c.is_creature() || c.is_planeswalker(),
            TargetSpec::ArtifactOrCreature => {
                c.is_creature() || c.types.contains(CardType::Artifact)
            }
            TargetSpec::Filtered(f) => {
                self.pool
                    .filter(f)
                    .matches(target, obj.controller, &c, None, None)
            }
            TargetSpec::Player
            | TargetSpec::PlayerLostLife
            | TargetSpec::PlayerDamagedBySource
            | TargetSpec::PlayerCombatDamagedBySource
            | TargetSpec::Opponent
            | TargetSpec::Spell
            | TargetSpec::CreatureSpell
            | TargetSpec::NoncreatureSpell
            | TargetSpec::OnStack { .. }
            | TargetSpec::PlayerOrPlaneswalker
            | TargetSpec::PlayerOrBattle
            | TargetSpec::PermanentOrPlayer
            | TargetSpec::OpponentOrPlaneswalker
            | TargetSpec::SpellFiltered(_)
            | TargetSpec::SpellOr(_)
            | TargetSpec::GraveyardCard { .. }
            | TargetSpec::ExileCard { .. }
            | TargetSpec::PermanentOrSuspended(_)
            | TargetSpec::PermanentOrGraveyard(_)
            | TargetSpec::GraveyardOrExile { .. }
            | TargetSpec::UpTo(_)
            | TargetSpec::Random(_)
            | TargetSpec::Many(_)
            | TargetSpec::CreatureCardInYourGraveyard => false,
        }
    }

    /// Whether `o` is a suspended card (CR 702.62b): in exile, with
    /// suspend, and with a time counter on it.
    pub fn is_suspended(&self, o: &GameObject) -> bool {
        o.zone == Zone::Exile
            && o.kind == crate::state::ObjKind::Card
            && o.marks & OBJ_FACE_DOWN_EXILE == 0
            && o.counters(crate::card::CounterKind::Time) > 0
            && (o.alt == crate::state::AltCast::Suspended || self.pool.get(o.def).suspend.is_some())
    }

    /// Teamwork: the untapped creatures the caster of `spell` would tap,
    /// with total power `n` or more, or `None` if they can't. The engine
    /// picks: the one with the least power that is enough alone, else the
    /// most powerful first; creatures that make mana last.
    pub fn teamwork_tappers(&self, p: PlayerId, n: u8) -> Option<Vec<ObjId>> {
        let n = i16::from(n);
        let mut all: Vec<(bool, i16, ObjId)> = self
            .creatures_of(p)
            .filter(|id| !self.objects[*id].tapped)
            .filter_map(|id| {
                let c = self.characteristics(id)?;
                let mana = self
                    .pool
                    .get(self.objects[id].def)
                    .abilities
                    .iter()
                    .any(|a| matches!(a, crate::card::AbilityDef::TapForMana(_)));
                Some((mana, c.power, id))
            })
            .collect();
        for mana in [false, true] {
            if let Some((_, _, id)) = all
                .iter()
                .filter(|(m, pw, _)| (!*m || mana) && *pw >= n)
                .min_by_key(|(m, pw, _)| (*m, *pw))
            {
                return Some(vec![*id]);
            }
        }
        all.sort_by_key(|(mana, power, _)| (*mana, -*power));
        let mut total = 0i16;
        let mut out = Vec::new();
        for (_, power, id) in all {
            if total >= n {
                break;
            }
            if power > 0 {
                total += power;
                out.push(id);
            }
        }
        (total >= n).then_some(out)
    }

    /// CR 702.153a: the creatures with power `n` or greater `p` could
    /// sacrifice for casualty.
    pub fn casualty_candidates(&self, p: PlayerId, n: u8) -> Vec<ObjId> {
        self.battlefield
            .iter()
            .copied()
            .filter(|id| {
                self.objects[*id].controller == p
                    && self.characteristics(*id).is_some_and(|c| {
                        c.types.contains(crate::card::CardType::Creature) && c.power >= i16::from(n)
                    })
            })
            .collect()
    }

    /// CR 702.166a: the artifacts, enchantments, and tokens `p` could
    /// sacrifice to bargain.
    pub fn bargain_candidates(&self, p: PlayerId) -> Vec<ObjId> {
        self.battlefield
            .iter()
            .copied()
            .filter(|id| {
                let o = &self.objects[*id];
                o.controller == p
                    && (o.kind == ObjKind::Token
                        || self.characteristics(*id).is_some_and(|c| {
                            c.types.contains(crate::card::CardType::Artifact)
                                || c.types.contains(crate::card::CardType::Enchantment)
                        }))
            })
            .collect()
    }

    /// The mana spent to cast `id` (or the spell it was), none if it
    /// wasn't cast or its text doesn't ask (CR 601.2h).
    /// The mana values of the cards in `p`'s graveyard, `except` aside: what
    /// collecting evidence may exile (CR 701.59a), by card.
    pub fn evidence_cards(&self, p: PlayerId, except: ObjId) -> Vec<(ObjId, u32)> {
        self.player(p)
            .graveyard
            .iter()
            .copied()
            .filter(|id| *id != except)
            .map(|id| (id, self.mana_value(&self.objects[id])))
            .collect()
    }

    /// The cards in `p`'s graveyard a forage could exile (CR 701.61a),
    /// other than `except`, oldest first.
    pub fn forage_cards(&self, p: PlayerId, except: ObjId) -> Vec<ObjId> {
        self.player(p)
            .graveyard
            .iter()
            .copied()
            .filter(|id| *id != except)
            .collect()
    }

    /// The Foods `p` controls a forage could sacrifice (CR 701.61a).
    pub fn forage_foods(&self, p: PlayerId) -> Vec<ObjId> {
        let Some(food) = self.pool.subtype_lookup("Food") else {
            return Vec::new();
        };
        self.permanents_of(p)
            .filter(|id| {
                self.characteristics(*id)
                    .is_some_and(|c| c.has_subtype(food))
            })
            .collect()
    }

    /// Whether `p` can forage (CR 701.61a): three other cards in their
    /// graveyard, or a Food.
    pub fn forage_payable(&self, p: PlayerId, except: ObjId) -> bool {
        self.forage_cards(p, except).len() >= 3 || !self.forage_foods(p).is_empty()
    }

    /// An object's mana value (CR 202.3), X counted as 0 (the callers that
    /// count X on the stack add it): every read of an object's mana value
    /// goes through here. It is its definition's unless a copy effect or a
    /// face applies (`GameObject::is_copy`), so the common case costs what
    /// reading the definition does.
    #[inline]
    pub fn mana_value(&self, o: &GameObject) -> u32 {
        if o.def == o.card && o.except.is_none() {
            return self.pool.get(o.def).mana_cost.mana_value();
        }
        self.copied_mana_value(o)
    }

    /// `mana_value` for an object whose definition isn't its card's or
    /// that has a copy exception: a copy "with no mana cost" (embalm,
    /// CR 707.9b) has 0; the back face of a transforming double-faced
    /// card has its front face's (CR 712.8c, e); a melded permanent has
    /// the sum of its two front faces' (CR 712.8g). A copy of either has
    /// the copied face's own (0).
    #[cold]
    fn copied_mana_value(&self, o: &GameObject) -> u32 {
        if self.no_mana_cost_copy(o) {
            return 0;
        }
        let d = self.pool.get(o.def);
        if o.def != o.card {
            if d.layout == crate::card::Layout::Transform && d.faces.first() == Some(&o.card) {
                return self.pool.get(o.card).mana_cost.mana_value();
            }
            if self.pool.get(o.card).flags().has_meld()
                && let Some(partner) = self.meld_pair_of(o)
            {
                return self.pool.get(o.card).mana_cost.mana_value()
                    + self.pool.get(partner).mana_cost.mana_value();
            }
        }
        d.mana_cost.mana_value()
    }

    /// An object's mana cost (CR 202.1), for what counts its symbols
    /// (devotion, CR 700.5): its definition's, or none for a copy "with no
    /// mana cost".
    pub fn mana_cost_of(&self, o: &GameObject) -> &crate::mana::ManaCost {
        static NONE: std::sync::LazyLock<crate::mana::ManaCost> =
            std::sync::LazyLock::new(crate::mana::ManaCost::default);
        if o.except.is_some() && self.no_mana_cost_copy(o) {
            return &NONE;
        }
        &self.pool.get(o.def).mana_cost
    }

    /// Whether `o` is a copy "with no mana cost" (CR 707.9b: embalm,
    /// eternalize, Cursecloth Wrappings): its copy exception says so.
    pub fn no_mana_cost_copy(&self, o: &GameObject) -> bool {
        o.except.is_some_and(|x| {
            self.pool
                .get(x)
                .copy_except
                .as_ref()
                .is_some_and(|e| e.no_mana_cost)
        })
    }

    /// For a melded permanent (CR 712.4a: its card has an `Effect::Meld`
    /// into the definition it has), the other card of the pair, by name.
    /// A copy of a melded permanent isn't one (its card has no such
    /// ability).
    fn meld_pair_of(&self, o: &GameObject) -> Option<crate::card::CardRef> {
        let into = &*self.pool.get(o.def).name;
        self.pool.get(o.card).abilities.iter().find_map(|a| {
            a.all_effects().into_iter().find_map(|e| match e {
                crate::card::Effect::Meld { partner, into: i } if &**i == into => {
                    self.pool.lookup(partner)
                }
                _ => None,
            })
        })
    }

    /// The total mana value of the permanents `spell` targets ("collect
    /// evidence X, where X is ...", Urgent Necropsy), with `extra` too.
    pub fn targets_mana_value(&self, spell: ObjId, extra: Option<ObjId>) -> u32 {
        let Some(o) = self.objects.get(spell) else {
            return 0;
        };
        o.targets
            .iter()
            .filter_map(|t| match t {
                Target::Object(id) if !t.is_none() => Some(*id),
                _ => None,
            })
            .chain(extra)
            .filter(|id| {
                self.objects
                    .get(*id)
                    .is_some_and(|x| x.zone == Zone::Battlefield)
            })
            .filter(|id| self.characteristics(*id).is_some())
            .map(|id| self.mana_value(&self.objects[id]))
            .sum()
    }

    /// Whether `p` can collect evidence `n` (CR 701.59b): the cards in
    /// their graveyard have total mana value `n` or greater.
    pub fn evidence_payable(&self, p: PlayerId, n: u32, except: ObjId) -> bool {
        // The targets' total, judged as they are chosen.
        n == 0
            || n == crate::card::EVIDENCE_TARGETS
            || self
                .evidence_cards(p, except)
                .iter()
                .map(|(_, mv)| *mv)
                .sum::<u32>()
                >= n
    }

    /// Whether the non-mana parts of an optional additional cost could be
    /// paid by `p` (blight: a creature; collect evidence: enough mana
    /// value in the graveyard).
    pub fn other_costs_payable(&self, p: PlayerId, c: &crate::card::Cost, except: ObjId) -> bool {
        !(c.blight > 0 && self.creatures_of(p).next().is_none())
            && (c.process == 0 || self.process_candidates(p).len() >= c.process as usize)
            && self.evidence_payable(p, c.evidence, except)
            && c.exile_pips.is_none_or(|(color, n)| {
                self.pip_cards(p, color, except)
                    .iter()
                    .map(|(_, k)| *k)
                    .sum::<u32>()
                    >= u32::from(n)
            })
            && (!c.forage || self.forage_payable(p, except))
            // "Mill a card" (CR 118.3): that many cards to mill.
            && (c.mill == 0 || self.player(p).library.len() >= c.mill as usize)
            && (c.exile_top == 0 || self.player(p).library.len() >= c.exile_top as usize)
            && c.sac_also
                .as_deref()
                .is_none_or(|fs| self.sac_also_picks(p, fs, c, except).is_some())
            && c.craft
                .as_deref()
                .is_none_or(|f| self.craft_picks(p, f, except).is_some())
            && match (&c.remove_among, c.remove_counters) {
                (Some(among), Some((kind, n))) => {
                    self.counters_among(p, among, kind, n, except).is_some()
                }
                _ => true,
            }
    }

    /// The cards of `color` in `p`'s graveyard (other than `except`) a
    /// "with fifteen or more black mana symbols among their mana costs"
    /// cost (`Cost::exile_pips`) may exile, each with the number of its
    /// mana cost's symbols of that color (CR 107.4: a hybrid or Phyrexian
    /// symbol counts once), the most first.
    pub fn pip_cards(
        &self,
        p: PlayerId,
        color: crate::mana::Color,
        except: ObjId,
    ) -> Vec<(ObjId, u32)> {
        let mut out: Vec<(ObjId, u32)> = self
            .player(p)
            .graveyard
            .iter()
            .copied()
            .filter(|id| *id != except)
            .filter_map(|id| {
                let o = &self.objects[id];
                let c = self.base_characteristics(o);
                c.colors.contains(color).then(|| {
                    let pips = self
                        .pool
                        .get(o.def)
                        .mana_cost
                        .devotion(crate::mana::ColorSet::default().with(color));
                    (id, pips)
                })
            })
            .collect();
        out.sort_by_key(|(_, k)| std::cmp::Reverse(*k));
        out
    }

    /// The permanents `p` controls matching `f` (judged for the source
    /// `except`: "other artifacts") a
    /// "Remove two +1/+1 counters from among artifacts you control" cost
    /// takes counters of `k` from, and how many each: `n` in all, from the
    /// one with the most first; `None` if they have fewer than `n`.
    /// How many counters of `kind` the permanents `p` controls matching
    /// `among` have together ("Remove X +1/+1 counters from among
    /// creatures you control": X at most this).
    pub fn counters_among_total(
        &self,
        p: PlayerId,
        among: &crate::card::ObjFilter,
        kind: CounterKind,
        except: ObjId,
    ) -> u32 {
        self.permanents_of(p)
            .filter(|id| {
                self.characteristics(*id)
                    .is_some_and(|ch| among.matches(*id, p, &ch, Some(except), Some(p)))
            })
            .map(|id| self.objects[id].counters(kind))
            .sum()
    }

    pub fn counters_among(
        &self,
        p: PlayerId,
        among: &crate::card::ObjFilter,
        kind: CounterKind,
        n: u32,
        except: ObjId,
    ) -> Option<Vec<(ObjId, u32)>> {
        let mut have: Vec<(ObjId, u32)> = self
            .permanents_of(p)
            .filter_map(|id| {
                let have = self.objects[id].counters(kind);
                (have > 0
                    && self
                        .characteristics(id)
                        .is_some_and(|ch| among.matches(id, p, &ch, Some(except), Some(p))))
                .then_some((id, have))
            })
            .collect();
        have.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
        let mut left = n;
        let mut out = Vec::new();
        for (id, c) in have {
            if left == 0 {
                break;
            }
            let take = c.min(left);
            out.push((id, take));
            left -= take;
        }
        (left == 0).then_some(out)
    }

    /// The creature `p` controls a "Remove a +1/+1 counter from a creature
    /// you control" cost takes `n` counters of `k` from: the one with the
    /// most of them.
    pub fn counter_cost_creature(&self, p: PlayerId, k: CounterKind, n: u32) -> Option<ObjId> {
        self.creatures_of(p)
            .filter(|id| self.objects[*id].counters(k) >= n)
            .max_by_key(|id| self.objects[*id].counters(k))
    }

    /// Cards in exile a processor's cost may put into a graveyard: those
    /// `p`'s opponents own, the longest exiled first.
    pub fn process_candidates(&self, p: PlayerId) -> Vec<ObjId> {
        self.players
            .iter()
            .flat_map(|ps| ps.exile.iter().copied())
            .filter(|id| self.objects[*id].owner != p)
            .collect()
    }

    /// The permanents `p` controls a `Cost::sac_also` filter may take (with
    /// `source` the ability's source): matching, able to be sacrificed,
    /// and not the source when the cost sacrifices it anyway.
    pub fn sac_also_candidates(
        &self,
        p: PlayerId,
        f: &crate::card::ObjFilter,
        c: &crate::card::Cost,
        source: ObjId,
    ) -> Vec<ObjId> {
        let self_too = !matches!(c.sacrifice, Some(crate::card::SacCost::This));
        self.permanents_of(p)
            .filter(|id| {
                (self_too || *id != source)
                    && self
                        .characteristics(*id)
                        .is_some_and(|ch| f.matches(*id, p, &ch, Some(source), Some(p)))
                    && self.status_ok(f, *id)
                    && self.can_be_sacrificed(*id)
            })
            .collect()
    }

    /// A different permanent for each `Cost::sac_also` filter ("Sacrifice a
    /// Swamp and a Forest"), or `None` if `p` can't pay it (CR 118.3).
    pub fn sac_also_picks(
        &self,
        p: PlayerId,
        fs: &[crate::card::ObjFilter],
        c: &crate::card::Cost,
        source: ObjId,
    ) -> Option<Vec<ObjId>> {
        let cands: Vec<Vec<ObjId>> = fs
            .iter()
            .map(|f| self.sac_also_candidates(p, f, c, source))
            .collect();
        let mut picks = Vec::with_capacity(cands.len());
        Self::craft_assign(&cands, 0, &mut picks).then_some(picks)
    }

    /// What craft may exile (CR 702.167a): cards in `p`'s graveyard, then
    /// permanents `p` controls, matching `f`, other than `except`.
    pub fn craft_candidates(
        &self,
        p: PlayerId,
        f: &crate::card::ObjFilter,
        except: ObjId,
    ) -> Vec<ObjId> {
        let mut out: Vec<ObjId> = self
            .player(p)
            .graveyard
            .iter()
            .copied()
            .filter(|id| *id != except)
            .filter(|id| {
                let o = &self.objects[*id];
                let c = self.base_characteristics(o);
                f.matches(*id, o.owner, &c, Some(except), Some(p)) && self.status_ok(f, *id)
            })
            .collect();
        out.extend(self.battlefield.iter().copied().filter(|id| {
            *id != except
                && self.objects[*id].controller == p
                && self
                    .characteristics(*id)
                    .is_some_and(|c| f.matches(*id, p, &c, Some(except), Some(p)))
                && self.status_ok(f, *id)
        }));
        out
    }

    /// Whether the materials from the `i`th on can each be a different
    /// candidate of theirs (`cands`), none of `picks`; extends `picks` with
    /// the first such choice.
    pub fn craft_assign(cands: &[Vec<ObjId>], i: usize, picks: &mut Vec<ObjId>) -> bool {
        let Some(cs) = cands.get(i) else {
            return true;
        };
        for c in cs {
            if picks.contains(c) {
                continue;
            }
            picks.push(*c);
            if Self::craft_assign(cands, i + 1, picks) {
                return true;
            }
            picks.pop();
        }
        false
    }

    /// The materials a craft cost exiles (CR 702.167a), or `None` if `p`
    /// can't pay it: a different object for each filter (the first
    /// candidate that leaves the later filters satisfiable, graveyard cards
    /// first), then for "one or more" every other card in `p`'s graveyard
    /// matching the last filter.
    pub fn craft_picks(
        &self,
        p: PlayerId,
        craft: &crate::card::Craft,
        except: ObjId,
    ) -> Option<Vec<ObjId>> {
        let cands: Vec<Vec<ObjId>> = craft
            .materials
            .iter()
            .map(|f| self.craft_candidates(p, f, except))
            .collect();
        let mut picks = Vec::with_capacity(cands.len());
        if !Self::craft_assign(&cands, 0, &mut picks) {
            return None;
        }
        if craft.or_more
            && let Some(last) = cands.last()
        {
            let grave = &self.player(p).graveyard;
            for c in last {
                if grave.contains(c) && !picks.contains(c) {
                    picks.push(*c);
                }
            }
        }
        Some(picks)
    }

    pub fn spent_on(&self, id: ObjId) -> SpentMana {
        if self.spent_mana.is_empty() {
            return SpentMana::default();
        }
        self.spent_mana
            .iter()
            .find(|(o, _)| *o == id)
            .map(|(_, s)| *s)
            .unwrap_or_default()
    }

    /// Whether less mana was spent to cast spell `id` than its mana value
    /// (CR 601.2h, 202.3; `StatusQuals::underpaid`): X counts in both, and
    /// a spell cast without paying its mana cost had none spent. A spell
    /// no longer on the stack is judged as it last existed.
    pub fn underpaid(&self, id: ObjId) -> bool {
        let Some(o) = self
            .objects
            .get(id)
            .or_else(|| self.lki.get(&id).map(|l| &l.object))
        else {
            return false;
        };
        let cost = &self.pool.get(o.def).mana_cost;
        let mut mv = self.mana_value(o);
        if cost.has_x() {
            let xs = cost
                .symbols()
                .iter()
                .filter(|s| **s == crate::mana::ManaSymbol::X)
                .count();
            mv += u32::try_from(xs).unwrap_or(1) * self.x_of(id);
        }
        self.spent_on(id).count(crate::card::SpentKind::Total) < mv
    }

    /// `condition_now` for an ability that `trigger_obj` triggered: "that
    /// spell" in a condition is that object (CR 603.4).
    #[allow(clippy::too_many_lines)] // one branch per kind of "that"
    pub fn condition_for(
        &self,
        cond: &crate::card::StaticCondition,
        you: PlayerId,
        source: ObjId,
        trigger_obj: Option<ObjId>,
    ) -> bool {
        // "if {S} of any of that spell's colors was spent to cast it"
        // (Boreal Outrider).
        if let crate::card::StaticCondition::ManaSpent {
            kind: crate::card::SpentKind::SnowOfItsColors,
            that: true,
            ..
        } = cond
        {
            return trigger_obj.is_some_and(|t| {
                let bits = self.spent_on(t).snow_colors;
                self.characteristics_or_lki(t)
                    .is_some_and(|c| c.colors.iter().any(|col| bits & (1 << (col as u8)) != 0))
            });
        }
        if let crate::card::StaticCondition::ManaSpent {
            kind,
            at_least,
            that: true,
        } = cond
        {
            return trigger_obj
                .is_some_and(|t| self.spent_on(t).count(*kind) >= u32::from(*at_least));
        }
        if let crate::card::StaticCondition::ThatNoneSpent { colored, .. } = cond {
            return trigger_obj.is_some_and(|t| {
                let s = self.spent_on(t);
                if *colored {
                    s.colored.iter().all(|n| *n == 0)
                } else {
                    s.count(crate::card::SpentKind::Total) == 0
                }
            });
        }
        // "If it entered under your control" (Phelia, Exuberant Shepherd):
        // the returned card, as the object it became.
        if *cond == crate::card::StaticCondition::ItEnteredUnderYourControl {
            return trigger_obj
                .and_then(|t| self.current_object(t))
                .and_then(|t| self.objects.get(t))
                .is_some_and(|o| o.zone == Zone::Battlefield && o.controller == you);
        }
        // "if you're the defending player": the triggering attacker's
        // (CR 506.2).
        if *cond == crate::card::StaticCondition::YouDefending {
            return trigger_obj.is_some_and(|t| {
                self.combat
                    .as_ref()
                    .and_then(|c| c.attacker(t))
                    .is_some_and(|a| match a.attacking {
                        Target::Player(p) => p == you,
                        Target::Object(o) => {
                            self.protector(o)
                                .or_else(|| self.objects.get(o).map(|x| x.controller))
                                == Some(you)
                        }
                    })
            });
        }
        // "if its toughness was less than 1": the triggering object, as it
        // last existed once it has left (CR 603.10a).
        // "attacks the player with the most life or tied for most life".
        if *cond == crate::card::StaticCondition::DefenderMostLife {
            let defender = trigger_obj.and_then(|t| {
                self.combat
                    .as_ref()
                    .and_then(|c| c.attacker(t))
                    .and_then(|a| match a.attacking {
                        Target::Player(p) => Some(p),
                        Target::Object(_) => None,
                    })
            });
            return defender.is_some_and(|d| {
                let life = self.player(d).life;
                self.players_in_game().all(|q| self.player(q).life <= life)
            });
        }
        if let crate::card::StaticCondition::TriggerIs(f) = cond {
            // "if it shares a card type with the exiled card" (Cemetery
            // Protector, CR 607.2a): the cards exiled with the source.
            let filled;
            // "Then if that creature's power is greater than Yorvo's power"
            // (Yorvo, Lord of Garenbrig): the source's power now (as it
            // last existed if it has left).
            let f = if f.same.is_some_and(|s| {
                matches!(s.of, crate::card::SameOf::Exiled(_))
                    || (s.of == crate::card::SameOf::Source
                        && s.what == crate::card::SameWhat::GreaterPower)
            }) {
                filled = self.with_same_of(f, Some(source));
                &filled
            } else {
                f
            };
            // "if the amount of mana spent to cast it was less than its mana
            // value" (Tokka & Rahzar).
            if f.status.underpaid && !trigger_obj.is_some_and(|t| self.underpaid(t)) {
                return false;
            }
            return trigger_obj.is_some_and(|t| {
                let controller = self
                    .objects
                    .get(t)
                    .map(|o| o.controller)
                    .or_else(|| self.lki.get(&t).map(|l| l.object.controller));
                controller.is_some_and(|c| {
                    self.characteristics_or_lki(t)
                        .is_some_and(|ch| f.matches(t, c, &ch, Some(source), Some(you)))
                })
                // "if it has one or more oil counters on it", "if that
                // creature entered this turn" (Samut, Vizier of
                // Naktamun): its state, while it's there. Gone, only a
                // counter quality is judged (it has none).
                && if self.objects.contains_key(t) {
                    self.status_ok(f, t)
                } else {
                    f.status.counter.is_none() || self.status_ok(f, t)
                }
            });
        }
        // "if an Aura you controlled was attached to it" (Dawn Evangel).
        if *cond == crate::card::StaticCondition::TriggerHadYourAura {
            return trigger_obj.is_some_and(|t| {
                let aura = crate::card::Subtype::AURA;
                self.battlefield.iter().any(|id| {
                    let o = &self.objects[*id];
                    o.attached_to == Some(t)
                        && o.controller == you
                        && self
                            .characteristics(*id)
                            .is_some_and(|c| c.has_subtype(aura))
                }) || self.lki.values().any(|l| {
                    l.object.attached_to == Some(t)
                        && l.object.controller == you
                        && l.characteristics.has_subtype(aura)
                })
            });
        }
        // "if it's attached to a creature you control" (the triggering
        // Equipment).
        if let crate::card::StaticCondition::TriggerAttachedTo(f) = cond {
            let host = trigger_obj
                .and_then(|t| self.objects.get(t))
                .filter(|o| o.zone == Zone::Battlefield)
                .and_then(|o| o.attached_to)
                .filter(|h| {
                    self.objects
                        .get(*h)
                        .is_some_and(|x| x.zone == Zone::Battlefield)
                });
            return host.is_some_and(|h| {
                let controller = self.objects[h].controller;
                self.characteristics(h)
                    .is_some_and(|c| f.matches(h, controller, &c, Some(source), Some(you)))
            });
        }
        if *cond == crate::card::StaticCondition::ThatKicked {
            return trigger_obj
                .is_some_and(|t| self.objects.get(t).is_some_and(|o| o.cast.kicked()));
        }
        // "Whenever a creature you control enters, if you cast it" (The
        // Sibsig Ceremony): "it" is the triggering object, which is the
        // source itself in "When this creature enters, if you cast it".
        if let Some(t) = trigger_obj
            && matches!(
                cond,
                crate::card::StaticCondition::WasCast
                    | crate::card::StaticCondition::CastFrom(_)
                    | crate::card::StaticCondition::CameFrom { .. }
                    | crate::card::StaticCondition::NoManaSpent
            )
        {
            // "Whenever a creature enters, if you cast it from your hand"
            // (Wild Pair): cast by this player, who controls it as it
            // enters (CR 608.3a).
            let yours = !matches!(
                cond,
                crate::card::StaticCondition::WasCast | crate::card::StaticCondition::CastFrom(_)
            ) || t == source
                || self
                    .objects
                    .get(t)
                    .map(|o| o.controller)
                    .or_else(|| self.lki.get(&t).map(|l| l.object.controller))
                    == Some(you);
            return yours && self.condition_now(cond, you, t);
        }
        // "if you cast them and there are three or more Dragon and/or
        // Lesson cards in your graveyard": each part its own way.
        if let crate::card::StaticCondition::And(a, b) = cond
            && trigger_obj.is_some()
        {
            return self.condition_for(a, you, source, trigger_obj)
                && self.condition_for(b, you, source, trigger_obj);
        }
        // "Whenever a Forest you control enters, if you control at least
        // five other Forests" (Roiling Canopy, not a Forest itself):
        // "other" is other than the triggering Forest. Only where the
        // source couldn't be one of them.
        if let crate::card::StaticCondition::YouControl { filter, .. } = cond
            && filter.relation == crate::card::Relation::Other
            && let Some(t) = trigger_obj
            && t != source
            && self
                .objects
                .get(t)
                .is_some_and(|o| o.zone == Zone::Battlefield)
        {
            let mut any = filter.clone();
            any.relation = crate::card::Relation::Any;
            let source_could = self.objects.get(source).is_some_and(|o| {
                self.characteristics(source)
                    .is_some_and(|c| any.matches(source, o.controller, &c, None, Some(you)))
            });
            if !source_could {
                return self.condition_now(cond, you, t);
            }
        }
        self.condition_now(cond, you, source)
    }

    /// `condition_for` where "that player" is known: the player an ability
    /// triggered for, or a resolving spell's targeted player
    /// (`StaticCondition::PlayerHand`). Other conditions are judged as
    /// `condition_for` judges them.
    pub fn condition_about(
        &self,
        cond: &crate::card::StaticCondition,
        you: PlayerId,
        source: ObjId,
        trigger_obj: Option<ObjId>,
        that: Option<PlayerId>,
    ) -> bool {
        use crate::card::StaticCondition as C;
        match cond {
            C::PlayerHand { who, n, at_most } => {
                self.hand_player_any(*who, you, source, that, |p| {
                    let h = self.player(p).hand.len();
                    if *at_most {
                        h <= *n as usize
                    } else {
                        h >= *n as usize
                    }
                })
            }
            C::NotTheirTurn => that.is_some_and(|p| self.active_player != p),
            C::SourceDamagedThatPlayer(n) => that.is_some_and(|p| {
                self.damage_to_players_this_turn
                    .iter()
                    .filter(|(s, q, _)| *s == source && *q == p)
                    .map(|(_, _, a)| *a)
                    .sum::<u32>()
                    >= *n
            }),
            // "unless they control two or more basic lands": the
            // condition as that player's.
            C::ThatPlayer(c) => that.is_some_and(|p| self.condition_for(c, p, source, trigger_obj)),
            C::ThatLife { n, cmp } => that.is_some_and(|p| cmp.holds(self.player(p).life, *n)),
            C::ThatIsOpponent => that.is_some_and(|p| p != you),
            C::ThatFewerLands => that.is_some_and(|p| {
                let lands = |q: PlayerId| {
                    self.battlefield
                        .iter()
                        .filter(|id| {
                            self.objects[**id].controller == q
                                && self.characteristics(**id).is_some_and(|c| c.is_land())
                        })
                        .count()
                };
                lands(p) < lands(you)
            }),
            C::ThatCompared { what, you_more } => that.is_some_and(|p| {
                let (mine, theirs) = (self.more_count(*what, you), self.more_count(*what, p));
                if *you_more {
                    mine > theirs
                } else {
                    theirs > mine
                }
            }),
            C::PlayerMoreHand(who) => self.hand_player_any(*who, you, source, that, |p| {
                self.player(p).hand.len() > self.player(you).hand.len()
            }),
            C::And(a, b) if that.is_some() => {
                self.condition_about(a, you, source, trigger_obj, that)
                    && self.condition_about(b, you, source, trigger_obj, that)
            }
            C::Or(a, b) if that.is_some() => {
                self.condition_about(a, you, source, trigger_obj, that)
                    || self.condition_about(b, you, source, trigger_obj, that)
            }
            C::Not(a) if that.is_some() => !self.condition_about(a, you, source, trigger_obj, that),
            _ => self.condition_for(cond, you, source, trigger_obj),
        }
    }

    /// The defending player of the attacking creature `source` (CR
    /// 506.2): the player it attacks, a planeswalker's controller, a
    /// battle's protector. None while it isn't attacking.
    pub fn defending_player_of(&self, source: ObjId, you: PlayerId) -> Option<PlayerId> {
        self.combat
            .as_ref()
            .and_then(|c| c.attacker(source))
            .and_then(|a| match a.attacking {
                Target::Player(p) => Some(p),
                Target::Object(o) => self
                    .protector(o)
                    .or_else(|| self.objects.get(o).map(|x| x.controller))
                    .filter(|p| *p != you),
            })
    }

    /// Whether a player a `HandPlayer` names passes the test: "that
    /// player" as given; the defending player of the attacking source (CR
    /// 506.2; a planeswalker's controller, a battle's protector); any
    /// opponent; any player.
    fn hand_player_any(
        &self,
        who: crate::card::HandPlayer,
        you: PlayerId,
        source: ObjId,
        that: Option<PlayerId>,
        test: impl Fn(PlayerId) -> bool,
    ) -> bool {
        use crate::card::HandPlayer as H;
        match who {
            H::That => that.is_some_and(test),
            H::Defending => self.defending_player_of(source, you).is_some_and(test),
            H::Opponent => self.players_in_game().any(|p| p != you && test(p)),
            H::Anyone => self.players_in_game().any(test),
        }
    }

    /// The number of basic land types among lands `p` controls (domain, CR
    /// 305.6).
    pub fn basic_land_types(&self, p: PlayerId) -> usize {
        let mut seen = crate::mana::ColorSet::default();
        for id in self.permanents_of(p) {
            if let Some(c) = self.characteristics(id)
                && c.is_land()
            {
                for s in &c.subtypes {
                    if let Some(col) = s.basic_color() {
                        seen = seen.with(col);
                    }
                }
            }
        }
        seen.iter().count()
    }

    /// Whether a condition holds now for `you`, about `source` (which may
    /// be entering, not yet on the battlefield): conditional "enters
    /// tapped", attack restrictions, and intervening "if" clauses.
    #[allow(clippy::too_many_lines)] // one arm per condition
    pub fn condition_now(
        &self,
        cond: &crate::card::StaticCondition,
        you: PlayerId,
        source: ObjId,
    ) -> bool {
        use crate::card::StaticCondition as C;
        // Matching permanents, counted up to `limit`: every use only asks
        // whether there are at least, or at most, so many, and the filter is
        // the costliest part of a priority check (hillsim fork patch).
        let count = |filter: &crate::card::ObjFilter, whose: PlayerId, limit: usize| {
            let filter = &*self.source_filter(filter, Some(source), None);
            self.battlefield
                .iter()
                .filter(|id| {
                    let o = &self.objects[**id];
                    self.characteristics(**id).is_some_and(|c| {
                        filter.matches(**id, o.controller, &c, Some(source), Some(whose))
                    }) && self.status_ok(filter, **id)
                        // "if you control three or more permanents you
                        // don't own" (Agent of Treachery).
                        && (!filter.status.not_own || o.owner != whose)
                        // "if two or more of those creatures are attacking
                        // you and/or planeswalkers you control" (Tomik).
                        && (!filter.status.player_quals()
                            || self.player_quals_ok(&filter.status, **id, whose))
                })
                .take(limit)
                .count()
        };
        match cond {
            C::CardsInGraveyard(n) => self.cards_in_graveyard(you) >= *n as usize,
            C::CardsInExile(n) => self.cards_in_exile() >= *n as usize,
            C::UnlockedDoors(n) => self.unlocked_doors(you) >= *n,
            C::UnlockedDoorNames(n) => self.unlocked_door_names(you) >= *n as usize,
            C::CardTypesInGraveyard(n) => {
                let mut types = crate::card::TypeSet::default();
                for g in &self.player(you).graveyard {
                    types = types.union(self.pool.get(self.objects[*g].def).types);
                }
                types.len() >= *n
            }
            // "there are five or more Islands on the battlefield": the
            // filter names no controller.
            C::YouControl { filter, at_least } | C::OnBattlefield { filter, at_least } => {
                count(filter, you, *at_least as usize) >= *at_least as usize
            }
            C::YouControlNone(filter) => count(filter, you, 1) == 0,
            C::PlayerControlsNone(filter) => {
                let filter = &*self.source_filter(filter, Some(source), None);
                self.players_in_game().any(|p| {
                    !self.permanents_of(p).any(|id| {
                        self.characteristics(id)
                            .is_some_and(|c| filter.matches(id, p, &c, Some(source), Some(p)))
                            && self.status_ok(filter, id)
                    })
                })
            }
            C::YouControlAtMost { filter, n } => count(filter, you, (*n as usize).saturating_add(1)) <= *n as usize,
            C::YouControlEach(filters) => filters.iter().all(|f| count(f, you, 1) > 0),
            C::DefenderControls {
                filter,
                at_least: 0,
            } => self
                .players_in_game()
                .filter(|p| *p != you)
                .any(|p| count(filter, p, 1) == 0),
            C::Or(a, b) => self.condition_now(a, you, source) || self.condition_now(b, you, source),
            C::Not(a) => !self.condition_now(a, you, source),
            C::SorceryTiming => {
                you == self.active_player
                    && self.step.is_main()
                    && self.stack.iter().all(|s| *s == source)
            }
            // "Exile Emergency Powers. Addendum — If you cast this spell
            // during your main phase, ...": the spell as it last existed,
            // once the resolution has moved it.
            C::AsCast(_) => self
                .objects
                .get(source)
                .or_else(|| self.lki.get(&source).map(|l| &l.object))
                .is_some_and(|o| o.cast.as_cast()),
            C::DefenderControls { filter, at_least } => self
                .players_in_game()
                .filter(|p| *p != you)
                .any(|p| count(filter, p, *at_least as usize) >= *at_least as usize),
            // Judged on the whole declaration (`GameState::set_rules_allow`).
            C::OthersInCombat { .. } => true,
            C::DefenderPoisoned => self
                .players_in_game()
                .any(|p| p != you && self.player(p).poison > 0),
            C::MoreCreaturesThanOpponent { .. } => {
                let creatures = |p: PlayerId| self.creatures_of(p).count();
                let mine = creatures(you);
                self.players_in_game()
                    .filter(|p| *p != you)
                    .any(|p| mine > creatures(p))
            }
            C::YourTurn => self.active_player == you,
            C::SourceAttackedBattle => self.battle_attackers_this_turn.contains(&source),
            C::NotYourTurn => self.active_player != you,
            // Judged by `condition_about`, which knows "they".
            C::Attacking {
                filter,
                you: at_you,
            } => self.combat.as_ref().is_some_and(|c| {
                c.attackers.iter().any(|a| {
                    (!*at_you || a.attacking == Target::Player(you))
                        && self.objects.get(a.id).is_some_and(|o| {
                            o.zone == Zone::Battlefield
                                && self.characteristics(a.id).is_some_and(|ch| {
                                    filter.matches(a.id, o.controller, &ch, Some(source), Some(you))
                                })
                        })
                })
            }),
            C::YourMainPhase => self.active_player == you && self.step.is_main(),
            C::YourCombatPhase => {
                self.active_player == you && self.step.phase() == crate::turn::Phase::Combat
            }
            C::FirstCombatPhase => {
                self.step.phase() == crate::turn::Phase::Combat && self.combats_this_turn <= 1
            }
            C::FirstEndStep => self.step == Step::End && self.end_steps_this_turn <= 1,
            C::FirstUpkeep => self.step == Step::Upkeep && self.upkeeps_this_turn <= 1,
            C::NotBeingDeclaredAttacker => !self.declaring_attackers,
            C::HostCombatDamagedCreature => self
                .objects
                .get(source)
                .and_then(|o| o.attached_to)
                .is_some_and(|h| self.combat_damaged_creature_this_turn.contains(&h)),
            C::SourceAttacking => self
                .combat
                .as_ref()
                .is_some_and(|c| c.attackers.iter().any(|a| a.id == source)),
            C::SourceMonstrous => self.objects.get(source).is_some_and(GameObject::monstrous),
            C::SourceRenowned => self.objects.get(source).is_some_and(GameObject::renowned),
            C::SourceSuspected(want) => {
                self.objects.get(source).is_some_and(GameObject::suspected) == *want
            }
            C::SourceEnchanted | C::SourceEquipped => {
                let want = if *cond == C::SourceEnchanted {
                    crate::card::Subtype::AURA
                } else {
                    crate::card::Subtype::EQUIPMENT
                };
                self.battlefield.iter().any(|id| {
                    self.objects[*id].attached_to == Some(source)
                        && self
                            .characteristics(*id)
                            .is_some_and(|c| c.has_subtype(want))
                })
            }
            C::OpponentLifeAtMost(n) => self
                .players_in_game()
                .any(|p| p != you && self.player(p).life <= *n),
            C::YourLife { n, at_least } => {
                let l = self.player(you).life;
                if *at_least { l >= *n } else { l <= *n }
            }
            C::YourLifeExactly(n) => self.player(you).life == *n,
            // CR 103.4: the starting life total.
            C::LifeVsStarting { at_least, below } => {
                let d = self.player(you).life - self.starting_life;
                if *below { d < 0 } else { d >= *at_least }
            }
            C::LifeAtMostHalfStarting => 2 * self.player(you).life <= self.starting_life,
            C::AnyPlayerLifeAtMost(n) => self.players_in_game().any(|p| self.player(p).life <= *n),
            C::MoreLifeThanOpponent => {
                let l = self.player(you).life;
                self.players_in_game()
                    .any(|p| p != you && self.player(p).life < l)
            }
            C::BasicLandTypes(n) => self.basic_land_types(you) >= *n as usize,
            C::SourceCounters { kind, n, at_least } => {
                let have = self.objects.get(source).map_or(0, |o| o.counters(*kind));
                if *at_least { have >= *n } else { have <= *n }
            }
            C::SourceCounterParity { even } => {
                let have = self
                    .objects
                    .get(source)
                    .map_or(0, |o| o.counters(crate::card::CounterKind::Any));
                have.is_multiple_of(2) == *even
            }
            C::OpponentPoisonAtLeast(n) => self
                .players_in_game()
                .any(|p| p != you && self.player(p).poison >= *n),
            C::AttackedLastTurn => self.attacked_last_turn.contains(&(you, source)),
            C::Kicked => self.objects.get(source).is_some_and(|o| o.cast.kicked()),
            C::NotKicked => self.objects.get(source).is_some_and(|o| !o.cast.kicked()),
            C::KickedWith(which) => self
                .objects
                .get(source)
                .map(|o| o.cast)
                .or_else(|| self.lki.get(&source).map(|l| l.object.cast))
                .is_some_and(|c| {
                    let k = c.kicks();
                    match which {
                        0 => k & 1 != 0,
                        1 => k & 2 != 0,
                        _ => k & 3 == 3,
                    }
                }),
            C::ManaSpent {
                kind,
                at_least,
                that: false,
            } => self.spent_on(source).count(*kind) >= u32::from(*at_least),
            C::ActivationSpent { kind, n, exactly } => {
                let k = self
                    .this_way
                    .as_ref()
                    .and_then(|l| l.activation_spent)
                    .unwrap_or_default()
                    .count(*kind);
                if *exactly {
                    k == u32::from(*n)
                } else {
                    k >= u32::from(*n)
                }
            }
            // Judged by `condition_for`, which knows the triggering spell;
            // the vote is the resolution's (`IfCondition` reads it).
            // `NotTheirTurn` is judged by `condition_about` (it knows
            // "they"), `TriggerIs` by `condition_for` (the triggering
            // object).
            C::ManaSpent { that: true, .. }
            | C::ThatNoneSpent { .. }
            | C::ThatKicked
            | C::MoreVotes { .. }
            | C::NotTheirTurn
            | C::ThatLife { .. }
            | C::ThatCompared { .. }
            | C::ThatFewerLands
            | C::ThatIsOpponent
            | C::TargetControllerNoOtherCreatures
            | C::TriggerHadYourAura
            | C::ThatLostLife
            | C::WonClash
            | C::YouControlGreaterMv { .. }
            | C::TriggerAttachedTo(_)
            | C::DefenderMostLife
            | C::ItEnteredUnderYourControl
            | C::SourceDamagedThatPlayer(_)
            | C::TriggerIs(_) => false,
            C::NoManaSpent => self.spent_on(source).count(crate::card::SpentKind::Total) == 0,
            C::XIs { n, at_least } => {
                let x = self.x_of(source);
                if *at_least { x >= *n } else { x <= *n }
            }
            C::Impending => self.objects.get(source).is_some_and(|o| {
                o.alt == AltCast::Impending && o.counters(crate::card::CounterKind::Time) > 0
            }),
            C::WebSlung(_) => match self.objects.get(source) {
                Some(o) => o.alt == AltCast::WebSlinging,
                None => self
                    .lki
                    .get(&source)
                    .is_some_and(|l| l.object.alt == AltCast::WebSlinging),
            },
            // CR 702.76a: the spell (cast for the card's alternative cost)
            // or the permanent it became.
            C::ProwlPaid => match self.objects.get(source) {
                Some(o) => {
                    matches!(o.alt, AltCast::Prowl)
                        || o.alt == AltCast::AltCost && self.pool.get(o.def).prowl
                }
                None => self
                    .lki
                    .get(&source)
                    .is_some_and(|l| l.object.alt == AltCast::Prowl),
            },
            C::ProwlDamage(types) => self
                .prowl_damage
                .iter()
                .any(|(p, t)| *p == you && types.contains(t)),
            C::SneakPaidThisTurn(_) => {
                self.objects
                    .get(source)
                    .is_some_and(|o| o.alt == AltCast::Sneak)
                    && self.entered_this_turn.iter().any(|(_, id)| *id == source)
            }
            C::MayhemPaid => match self.objects.get(source) {
                Some(o) => o.alt == AltCast::Mayhem,
                None => self
                    .lki
                    .get(&source)
                    .is_some_and(|l| l.object.alt == AltCast::Mayhem),
            },
            // The spell, or the permanent it became (CR 118.9).
            C::AltPaid { kind, .. } => {
                use crate::card::PaidCost;
                let want = match kind {
                    PaidCost::Madness => AltCast::Madness,
                    PaidCost::Foretold => AltCast::Foretell,
                    PaidCost::Escaped => AltCast::Escape,
                    _ => AltCast::AltCost,
                };
                match self.objects.get(source) {
                    Some(o) => o.alt == want,
                    None => self.lki.get(&source).is_some_and(|l| l.object.alt == want),
                }
            }
            C::SneakPaid(_) => match self.objects.get(source) {
                Some(o) => o.alt == AltCast::Sneak,
                None => self
                    .lki
                    .get(&source)
                    .is_some_and(|l| l.object.alt == AltCast::Sneak),
            },
            C::Bargained => match self.objects.get(source) {
                Some(o) if o.zone == Zone::Hand => !self.bargain_candidates(you).is_empty(),
                Some(o) => o.cast.bargained(),
                None => self
                    .lki
                    .get(&source)
                    .is_some_and(|l| l.object.cast.bargained()),
            },
            C::Saddled => self.saddled.contains(&source),
            C::Beheld => self.objects.get(source).is_some_and(|o| o.cast.beheld()),
            C::Teamwork => match self.objects.get(source) {
                Some(o) => o.cast.teamwork(),
                None => self
                    .lki
                    .get(&source)
                    .is_some_and(|l| l.object.cast.teamwork()),
            },
            C::OptionalCostPaid => match self.objects.get(source) {
                Some(o) if o.zone == Zone::Hand => self
                    .pool
                    .get(o.def)
                    .optional_cost
                    .as_deref()
                    .is_some_and(|c| self.other_costs_payable(you, c, source)),
                Some(o) => o.cast.optional_paid(),
                None => self
                    .lki
                    .get(&source)
                    .is_some_and(|l| l.object.cast.optional_paid()),
            },
            C::OffspringPaid => self
                .objects
                .get(source)
                .map(|o| o.cast.offspring())
                .or_else(|| self.lki.get(&source).map(|l| l.object.cast.offspring()))
                .unwrap_or(false),
            C::Escaped => self
                .objects
                .get(source)
                .is_some_and(|o| o.alt == AltCast::Escape),
            // "If this ability has been activated four or more times this
            // turn": the source's counted activations, this one included.
            C::ActivatedThisTurn(n) => {
                self.activated_once
                    .iter()
                    .filter(|(id, _)| *id == source)
                    .count()
                    >= *n as usize
            }
            C::EachHandEmpty => self
                .players_in_game()
                .all(|p| self.player(p).hand.is_empty()),
            C::LibraryAtMost(n) => self
                .players_in_game()
                .any(|p| self.player(p).library.len() <= *n as usize),
            C::HandExactly(n) => self.player(you).hand.len() == *n as usize,
            C::CardsInHand { n, at_most } => {
                let h = self.player(you).hand.len();
                if *at_most {
                    h <= *n as usize
                } else {
                    h >= *n as usize
                }
            }
            // "If an opponent controls an Island" (Mogg Salvage): that
            // opponent's own permanents, whatever the filter names.
            C::OpponentControls { filter, at_least } => {
                self.players_in_game().filter(|p| *p != you).any(|p| {
                    let filter = &*self.source_filter(filter, Some(source), None);
                    let n = self
                        .permanents_of(p)
                        .filter(|id| {
                            self.characteristics(*id)
                                .is_some_and(|c| filter.matches(*id, p, &c, Some(source), Some(p)))
                                && self.status_ok(filter, *id)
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
            C::SourceIs(filter) => match self.objects.get(source) {
                Some(o) => {
                    self.characteristics_or_lki(source).is_some_and(|c| {
                        filter.matches(source, o.controller, &c, Some(source), Some(you))
                    }) && self.status_ok(filter, source)
                }
                // A leaves-the-battlefield trigger's "if it isn't a token"
                // (Sphinx of False Conclusions): the permanent as it last
                // existed (CR 603.10a, 608.2h).
                None => self.lki.get(&source).is_some_and(|l| {
                    let o = &l.object;
                    self.characteristics_or_lki(source).is_some_and(|c| {
                        filter.matches(source, o.controller, &c, Some(source), Some(you))
                    }) && filter.tapped.is_none_or(|t| o.tapped == t)
                        && !filter.attacking
                        && !filter.blocking
                        && (!filter.status.any() || self.status_quals_ok(filter.status, source, o))
                        && filter
                            .status
                            .token
                            .is_none_or(|t| (o.kind == ObjKind::Token) == t)
                }),
            },
            C::AttachedInCombatWith(filter) => {
                let host = self.objects.get(source).and_then(|o| o.attached_to);
                host.zip(self.combat.as_ref()).is_some_and(|(host, c)| {
                    c.attackers
                        .iter()
                        .flat_map(|a| {
                            let theirs: &[ObjId] = if a.id == host { &a.blockers } else { &[] };
                            let attacker = a.blockers.contains(&host).then_some(a.id);
                            theirs.iter().copied().chain(attacker)
                        })
                        .any(|other| {
                            self.objects.get(other).is_some_and(|o| {
                                self.characteristics(other).is_some_and(|ch| {
                                    filter.matches(
                                        other,
                                        o.controller,
                                        &ch,
                                        Some(source),
                                        Some(you),
                                    )
                                })
                            })
                        })
                })
            }
            C::AttachedIs(filter) => self
                .objects
                .get(source)
                .and_then(|o| o.attached_to)
                .is_some_and(|host| {
                    self.characteristics(host).is_some_and(|c| {
                        filter.matches(
                            host,
                            self.objects[host].controller,
                            &c,
                            Some(source),
                            Some(you),
                        )
                    }) && self.status_ok(filter, host)
                }),
            C::SourceOnBattlefield => self
                .objects
                .get(source)
                .is_some_and(|o| o.zone == Zone::Battlefield),
            C::SourceModified => self.modified(
                source,
                |id| {
                    self.characteristics(id)
                        .is_some_and(|c| c.has_subtype(crate::card::Subtype::EQUIPMENT))
                },
                |id| {
                    self.characteristics(id)
                        .is_some_and(|c| c.has_subtype(crate::card::Subtype::AURA))
                },
            ),
            C::TotalPower(n) => {
                let total: i32 = self
                    .battlefield
                    .iter()
                    .filter(|id| self.objects[**id].controller == you)
                    .filter_map(|id| self.characteristics(*id))
                    .filter(Characteristics::is_creature)
                    .map(|c| c.power().max(0))
                    .sum();
                total >= i32::try_from(*n).unwrap_or(i32::MAX)
            }
            C::DifferentPowers(n) => {
                let mut powers: Vec<i32> = self
                    .battlefield
                    .iter()
                    .filter(|id| self.objects[**id].controller == you)
                    .filter_map(|id| self.characteristics(*id))
                    .filter(Characteristics::is_creature)
                    .map(|c| c.power())
                    .collect();
                powers.sort_unstable();
                powers.dedup();
                powers.len() >= *n as usize
            }
            C::And(a, b) => {
                self.condition_now(a, you, source) && self.condition_now(b, you, source)
            }
            C::TotalToughness(n) => {
                let total: i32 = self
                    .creatures_of(you)
                    .filter_map(|id| self.characteristics(id))
                    .map(|c| c.toughness().max(0))
                    .sum();
                total >= i32::try_from(*n).unwrap_or(i32::MAX)
            }
            C::OpponentHasMoreBy { what, by } => {
                let mine = self.more_count(*what, you);
                self.players_in_game()
                    .any(|p| p != you && self.more_count(*what, p) >= mine + i64::from(*by))
            }
            C::MoreThanEach(what) => {
                let mine = self.more_count(*what, you);
                self.players_in_game()
                    .all(|p| p == you || self.more_count(*what, p) < mine)
            }
            C::OpponentHasMore(what) => {
                let n = |p: PlayerId| -> i64 {
                    match what {
                        crate::card::MoreWhat::Creatures => i64::try_from(
                            self.battlefield
                                .iter()
                                .filter(|id| {
                                    self.objects[**id].controller == p
                                        && self
                                            .characteristics(**id)
                                            .is_some_and(|c| c.is_creature())
                                })
                                .count(),
                        )
                        .unwrap_or(i64::MAX),
                        crate::card::MoreWhat::Life => i64::from(self.player(p).life),
                        crate::card::MoreWhat::CardsInHand => {
                            i64::try_from(self.player(p).hand.len()).unwrap_or(i64::MAX)
                        }
                    }
                };
                let mine = n(you);
                self.players_in_game().any(|p| p != you && n(p) > mine)
            }
            C::EachGreatestPowerYours => {
                let creatures: SmallVec<[(PlayerId, i32); 8]> = self
                    .battlefield
                    .iter()
                    .filter_map(|id| {
                        let c = self.characteristics(*id)?;
                        c.is_creature()
                            .then(|| (self.objects[*id].controller, c.power()))
                    })
                    .collect();
                let most = creatures.iter().map(|(_, p)| *p).max();
                most.is_none_or(|m| creatures.iter().all(|(c, p)| *p != m || *c == you))
            }
            C::OpponentMoreLands => {
                let lands = |p: PlayerId| {
                    self.battlefield
                        .iter()
                        .filter(|id| {
                            self.objects[**id].controller == p
                                && self.characteristics(**id).is_some_and(|c| c.is_land())
                        })
                        .count()
                };
                let mine = lands(you);
                self.players_in_game().any(|p| p != you && lands(p) > mine)
            }
            _ => self.condition_history(cond, you, source),
        }
    }

    /// The conditions that need no characteristics of permanents (zones,
    /// counts, what happened this turn, the step), shared by
    /// `condition_now` and the layer system; `false` for the rest.
    #[allow(clippy::too_many_lines)] // one arm per condition
    pub fn condition_history(
        &self,
        cond: &crate::card::StaticCondition,
        you: PlayerId,
        source: ObjId,
    ) -> bool {
        use crate::card::StaticCondition as C;
        match cond {
            C::SourceHistory(h) => self.source_history(*h, you, source),
            C::SourceExiled => self
                .objects
                .get(source)
                .is_some_and(|o| o.zone == Zone::Exile),
            C::SourceInGraveyard => self
                .objects
                .get(source)
                .is_some_and(|o| o.zone == Zone::Graveyard),
            C::ThisOnBattlefield => self
                .objects
                .get(source)
                .is_some_and(|o| o.zone == Zone::Battlefield),
            C::SourceSuspended => self
                .objects
                .get(source)
                .is_some_and(|o| self.is_suspended(o)),
            // CR 500.1: one of your first turns, and it's your turn.
            C::EarlyTurn(n) => self.active_player == you && self.player(you).turns_begun <= *n,
            C::OpponentNoncombatLastTurn => self
                .players_in_game()
                .any(|p| p != you && self.noncombat_last_turn & (1 << p.index().min(7)) != 0),
            C::SharedCreatureType(n) => self.shared_creature_type(you) >= *n as usize,
            C::LostLifeLastTurn(who) => self.players_in_game().any(|p| {
                (if *who == crate::card::TurnWho::You {
                    p == you
                } else {
                    p != you
                }) && self.lost_life_last_turn & (1 << p.index().min(7)) != 0
            }),
            C::CreatureEnteredLastTurn => {
                self.creature_entered_last_turn & (1 << you.index().min(7)) != 0
            }
            C::GraveyardCards { filter, at_least } => {
                let n = self
                    .player(you)
                    .graveyard
                    .iter()
                    .filter(|id| {
                        let c = self.base_characteristics(&self.objects[**id]);
                        filter.matches(**id, you, &c, None, Some(you))
                    })
                    .count();
                n >= *at_least as usize
            }
            C::NoCardInHand(filter) => !self.player(you).hand.iter().any(|id| {
                let c = self.base_characteristics(&self.objects[*id]);
                filter.matches(*id, you, &c, None, Some(you))
            }),
            C::OpponentGraveyard(n) | C::DefenderGraveyard(n) => self
                .players_in_game()
                .any(|p| p != you && self.player(p).graveyard.len() >= *n as usize),
            C::ManaValuesInGraveyard(n) => {
                let mut seen = 0u64;
                for g in &self.player(you).graveyard {
                    let mv = self.mana_value(&self.objects[*g]);
                    seen |= 1 << mv.min(63);
                }
                seen.count_ones() >= *n
            }
            C::SourceAttackingAlone => self
                .combat
                .as_ref()
                .is_some_and(|c| c.attackers.len() == 1 && c.attackers[0].id == source),
            C::AttackedTotalPower(n) => {
                self.active_player == you
                    && self
                        .combat
                        .as_ref()
                        .is_some_and(|c| c.attacked_power >= i32::from(*n))
            }
            C::SourceAttackedOrBlocked => self.combat.as_ref().is_some_and(|c| {
                c.attacker(source).is_some()
                    || c.attackers.iter().any(|a| a.blockers.contains(&source))
                    || c.left.contains(&source)
            }),
            C::SourceBlocked => self
                .combat
                .as_ref()
                .and_then(|c| c.attacker(source))
                .is_some_and(|a| a.blocked),
            C::SourceBeingBlocked => self
                .combat
                .as_ref()
                .and_then(|c| c.attacker(source))
                .is_some_and(|a| !a.blockers.is_empty()),
            // "you've cast another spell named Approach of the Second Sun
            // this game": the source itself among them, cast by `you`.
            C::CastSelfNamedThisGame => {
                let Some(def) = self
                    .objects
                    .get(source)
                    .or_else(|| self.lki.get(&source).map(|l| &l.object))
                    .map(|o| o.def)
                else {
                    return false;
                };
                let name = &self.pool.get(def).name;
                self.cast_this_game
                    .iter()
                    .filter(|(p, d)| *p == you && self.pool.get(*d).name == *name)
                    .count()
                    >= 2
            }
            C::CastFrom(zone) => self
                .objects
                .get(source)
                .or_else(|| self.lki.get(&source).map(|l| &l.object))
                .is_some_and(|o| o.cast.cast_from() == Some(*zone)),
            C::Happened { count, cmp, n } => self.turn_count_holds(count, *cmp, *n, you, source),
            C::CountAtLeast(c, n) => self.eval_count_of(c, source, you) >= *n,
            C::CountAtLeastLibrary(c) => {
                self.eval_count_of(c, source, you) as usize >= self.player(you).library.len()
            }
            // "the top card of your library is a Goblin card": by its
            // printed characteristics.
            C::UnspentMana(n) => self.unspent_mana(you) >= *n,
            C::TopCard(f) => self.player(you).library.last().is_some_and(|t| {
                let o = &self.objects[*t];
                f.matches(
                    *t,
                    o.owner,
                    &self.base_characteristics(o),
                    Some(source),
                    Some(you),
                )
            }),
            C::Night => self.desig.day_night == DayNight::Night,
            C::NthResolution(n) => self.resolution_number == *n,
            C::MoreCardsInHand => {
                let mine = self.player(you).hand.len();
                self.players_in_game()
                    .all(|p| p == you || self.player(p).hand.len() < mine)
            }
            // "That player" unknown here: only the defending player.
            C::PlayerHand { .. } | C::PlayerMoreHand(_) => {
                self.condition_about(cond, you, source, None, None)
            }
            C::LibraryEmpty => self.player(you).library.is_empty(),
            C::OpponentPoison(n) => self
                .players_in_game()
                .any(|p| p != you && self.player(p).poison >= *n),
            C::OwnCardInExile => !self.player(you).exile.is_empty(),
            C::OpponentOwnsCardInExile => self
                .players_in_game()
                .any(|p| p != you && !self.player(p).exile.is_empty()),
            C::PlayedLandThisTurn => self.player(you).lands_played_this_turn > 0,
            C::RingBearer { source: false } => self.ring_bearer(you).is_some(),
            C::RingBearer { source: true } => self.ring_bearer(you) == Some(source),
            C::YourLibraryAtLeast(n) => self.player(you).library.len() >= *n as usize,
            C::AnyGraveyardAtLeast(n) => self
                .players_in_game()
                .any(|p| self.player(p).graveyard.len() >= *n as usize),
            C::EachPlayerLifeAtMost(n) => self.players_in_game().all(|p| self.player(p).life <= *n),
            C::OwnInExile(filter) => self.player(you).exile.iter().any(|id| {
                let o = &self.objects[*id];
                let c = self.base_characteristics(o);
                filter.matches(*id, you, &c, None, Some(you))
                    && Self::card_quals_ok(&filter.status, self.pool.get(o.def))
            }),
            C::ExiledWith(n) => self.count_exiled_with(source, None, you) >= *n as usize,
            C::TypesExiledWith(n) => self.types_exiled_with(source) >= *n,
            C::ExiledWithShareType => self.exiled_with_share_type(source),
            C::Monarch => self.desig.monarch == Some(you),
            C::CompletedDungeon => self.desig.completed(you) > 0,
            C::CityBlessing => self.desig.blessed(you),
            C::NoExtraTurnBegun => !self.player(you).began_extra_turn,
            C::ExtraTurn => self.extra_turn_now,
            C::EnduringStory => self.desig.storied(you),
            C::NoEnduringStory => !self.desig.storied(you),
            C::MaxSpeed => self.desig.speed(you) >= 4,
            C::Chose(i) => self
                .objects
                .get(source)
                .or_else(|| self.lki.get(&source).map(|l| &l.object))
                .is_some_and(|o| o.chosen == Chosen::Option(*i)),
            C::During(crate::card::TurnTime::AttackedThisStep) => {
                self.step == crate::turn::Step::DeclareAttackers
                    && self.combat.as_ref().is_some_and(|c| {
                        c.attackers
                            .iter()
                            .any(|a| a.attacking == Target::Player(you))
                    })
            }
            C::During(t) => t.now(self.step, self.active_player, you),
            C::NotYourMainPhase => !(self.active_player == you && self.step.is_main()),
            C::FirstSpellThisGame => self.player(you).first_spell == Some(source),
            C::WasCast => self
                .objects
                .get(source)
                .or_else(|| self.lki.get(&source).map(|l| &l.object))
                .is_some_and(|o| o.cast.cast_from().is_some()),
            C::CameFrom { zone, wording } => self
                .objects
                .get(source)
                .or_else(|| self.lki.get(&source).map(|l| &l.object))
                .is_some_and(|o| {
                    (o.cast.cast_from() == Some(*zone) || o.cast.entered_from() == Some(*zone))
                        && (*wording != 3 || o.owner == you)
                }),
            C::NotCastFrom(zone) => self
                .objects
                .get(source)
                .or_else(|| self.lki.get(&source).map(|l| &l.object))
                .and_then(|o| o.cast.cast_from())
                .is_some_and(|z| z != *zone),
            // The layer system and `condition_now` judge both parts their
            // own way.
            C::And(a, b) => {
                self.condition_history(a, you, source) && self.condition_history(b, you, source)
            }
            _ => false,
        }
    }

    /// A player's count of creatures, life, or cards in hand, as an
    /// "an opponent has more ... than you" condition compares them.
    fn more_count(&self, what: crate::card::MoreWhat, p: PlayerId) -> i64 {
        match what {
            crate::card::MoreWhat::Creatures => i64::try_from(
                self.battlefield
                    .iter()
                    .filter(|id| {
                        self.objects[**id].controller == p
                            && self.characteristics(**id).is_some_and(|c| c.is_creature())
                    })
                    .count(),
            )
            .unwrap_or(i64::MAX),
            crate::card::MoreWhat::Life => i64::from(self.player(p).life),
            crate::card::MoreWhat::CardsInHand => {
                i64::try_from(self.player(p).hand.len()).unwrap_or(i64::MAX)
            }
        }
    }

    /// The most creatures `p` controls that share one creature type (CR
    /// 205.3m): those with every creature type (changeling, CR 702.73a)
    /// count for each type.
    #[cold]
    #[inline(never)]
    pub fn shared_creature_type(&self, p: PlayerId) -> usize {
        let mut every = 0;
        let mut counts: Vec<(crate::card::Subtype, usize)> = Vec::new();
        for id in self.permanents_of(p) {
            let Some(c) = self.characteristics(id) else {
                continue;
            };
            if !c.is_creature() {
                continue;
            }
            if c.has(Keyword::Changeling)
                || c.subtypes
                    .contains(&crate::card::Subtype::ALL_CREATURE_TYPES)
            {
                every += 1;
                continue;
            }
            for s in c.subtypes.iter().filter(|s| s.is_creature_type()) {
                match counts.iter_mut().find(|(t, _)| t == s) {
                    Some((_, k)) => *k += 1,
                    None => counts.push((*s, 1)),
                }
            }
        }
        every + counts.iter().map(|(_, k)| *k).max().unwrap_or(0)
    }

    /// What `source` did or had done to it (`SourceHistory`), for `you`.
    pub fn source_history(
        &self,
        h: crate::card::SourceHistory,
        you: PlayerId,
        source: ObjId,
    ) -> bool {
        use crate::card::SourceHistory as H;
        match h {
            H::CountersPut { plus } => self
                .counters_put_this_turn
                .iter()
                .any(|&(o, by, p)| o == source && by == you && (p || !plus)),
            H::DealtDamage { combat } => self
                .dealt_damage_ever
                .iter()
                .any(|&(o, c)| o == source && (c || !combat)),
            H::EnteredThisTurn => self.objects.get(source).is_some_and(|o| {
                o.zone == Zone::Battlefield && o.timestamp >= self.turn_started_at
            }),
            // Declared as an attacker in the current combat (CR 506.1):
            // still attacking, or removed from combat since (`left` holds
            // blockers too, so it counts only a creature that attacked this
            // turn). An attack in an earlier combat phase doesn't count.
            H::AttackedThisCombat => self.combat.as_ref().is_some_and(|c| {
                c.attacker(source).is_some()
                    || (c.left.contains(&source) && self.attackers_this_turn.contains(&source))
            }),
            H::DamagedOpponentThisTurn => self
                .damaged_players_this_turn
                .iter()
                .any(|&(o, p)| o == source && p != you),
            H::AttackedThisTurn => self.attackers_this_turn.contains(&source),
            H::AttackedOrBlockedThisTurn => {
                self.attackers_this_turn.contains(&source)
                    || self.blockers_this_turn.contains(&source)
            }
        }
    }

    /// CR 700.9: a permanent is modified if it has a counter, is equipped,
    /// or is enchanted by an Aura its controller controls; `equipment` and
    /// `aura` say what an attached object is.
    pub fn modified(
        &self,
        id: ObjId,
        equipment: impl Fn(ObjId) -> bool,
        aura: impl Fn(ObjId) -> bool,
    ) -> bool {
        let Some(o) = self.objects.get(id) else {
            return false;
        };
        if o.counters.iter().any(|(_, n)| *n > 0) {
            return true;
        }
        self.battlefield.iter().any(|a| {
            let att = &self.objects[*a];
            att.attached_to == Some(id)
                && (equipment(*a) || (att.controller == o.controller && aura(*a)))
        })
    }

    /// The state qualifiers of a filter that a permanent's last known
    /// information answers (CR 603.10a: leaves-the-battlefield abilities
    /// look back): tapped, token, counters, and modified (CR 700.9; its
    /// Auras and Equipment are still attached as the event is seen, the
    /// state-based actions not yet performed). Other qualifiers don't
    /// restrict here.
    pub fn lki_status_ok(&self, f: &crate::card::ObjFilter, old: ObjId, last: &LastKnown) -> bool {
        let obj = &last.object;
        // With an alternative, one side must match whole ("attacking
        // Kithkin or Elf", Kithkin Mourncaller): its characteristics and
        // its state, as `status_ok`.
        if let Some(alt) = &f.or {
            if !f.needs_state_own() && !alt.needs_state() {
                return true;
            }
            let mut base = f.clone();
            base.or = None;
            let c = &last.characteristics;
            let side = |g: &crate::card::ObjFilter| {
                g.matches(old, obj.controller, c, None, None) && self.lki_status_ok(g, old, last)
            };
            return side(&base) || side(alt);
        }
        if f.tapped.is_some_and(|t| obj.tapped != t) {
            return false;
        }
        // "Whenever an attacking creature you control dies" (CR 506.4):
        // attacking or blocking as it left the battlefield.
        if (f.attacking && !last.attacking) || (f.blocking && !last.blocking) {
            return false;
        }
        let quals = f.status;
        if quals
            .token
            .is_some_and(|t| (obj.kind == ObjKind::Token) != t)
        {
            return false;
        }
        if quals.counter.is_some_and(|c| !obj.counters_match(c)) {
            return false;
        }
        // "Whenever a creature an opponent controls with the greatest
        // power among creatures that player controls dies" (Kraven the
        // Hunter): its last known power against the creatures its
        // controller still controls (those leaving with it aren't
        // compared).
        if let Some(stat) = quals.greatest {
            let mut g = f.clone();
            g.status.greatest = None;
            g.who = None;
            g.relation = crate::card::Relation::Any;
            let value = |c: &Characteristics, o: &GameObject| -> i64 {
                match stat {
                    crate::card::Stat::Power => i64::from(c.power),
                    crate::card::Stat::Toughness => i64::from(c.toughness),
                    crate::card::Stat::ManaValue => i64::from(self.mana_value(o)),
                }
            };
            let mine = value(&last.characteristics, obj);
            let beaten = self.battlefield.iter().any(|&x| {
                let o = &self.objects[x];
                (quals.greatest_all || o.controller == obj.controller)
                    && self.characteristics(x).is_some_and(|c| {
                        g.matches(x, obj.controller, &c, None, None)
                            && self.status_ok(&g, x)
                            && if quals.least {
                                value(&c, o) < mine
                            } else {
                                value(&c, o) > mine
                            }
                    })
            });
            if beaten {
                return false;
            }
        }
        if quals.modified && !obj.counters.iter().any(|(_, n)| *n > 0) {
            let has = |a: ObjId, s: crate::card::Subtype| {
                self.characteristics(a).is_some_and(|c| c.has_subtype(s))
            };
            let attached = self.battlefield.iter().any(|a| {
                let att = &self.objects[*a];
                att.attached_to == Some(old)
                    && (has(*a, crate::card::Subtype::EQUIPMENT)
                        || (att.controller == obj.controller
                            && has(*a, crate::card::Subtype::AURA)))
            });
            if !attached {
                return false;
            }
        }
        true
    }

    /// `with_same_of` for a relation to the cards exiled with `source`
    /// (CR 607.2a: "with the same name as the exiled card", "that shares a
    /// card type with a card exiled with this creature"): any of them,
    /// each as it is in exile; a card exiled face down has no
    /// characteristics to share (CR 406.3a). None, nothing matches.
    fn with_same_exiled(
        &self,
        f: &crate::card::ObjFilter,
        what: crate::card::SameWhat,
        source: Option<ObjId>,
    ) -> crate::card::ObjFilter {
        use crate::card::SameWhat;
        let mut base = f.clone();
        base.same = None;
        let exiled: SmallVec<[ObjId; 2]> = source
            .map(|s| {
                self.exiled_with(s)
                    .filter(|id| !self.objects[*id].exiled_face_down())
                    .collect()
            })
            .unwrap_or_default();
        let nothing = |mut g: crate::card::ObjFilter| {
            g.named = Some((crate::card::CardRef(u32::MAX), true));
            g
        };
        match what {
            SameWhat::Name => {
                let mut defs: SmallVec<[crate::card::CardRef; 2]> =
                    exiled.iter().map(|id| self.objects[*id].def).collect();
                defs.sort_unstable_by_key(|d| d.0);
                defs.dedup();
                // One alternative per name, the filter's own last.
                let mut out: Option<crate::card::ObjFilter> = None;
                for d in defs.into_iter().rev() {
                    let mut g = base.clone();
                    g.named = Some((d, true));
                    if let Some(next) = out.take() {
                        g.or = Some(Box::new(next));
                    }
                    out = Some(g);
                }
                out.unwrap_or_else(|| nothing(base))
            }
            SameWhat::SharesType => {
                let mut types = crate::card::TypeSet::default();
                for id in &exiled {
                    types = types.union(self.base_characteristics(&self.objects[*id]).types);
                }
                if types.is_empty() {
                    nothing(base)
                } else {
                    base.any_types = types;
                    base
                }
            }
            SameWhat::Color => {
                let mut colors = crate::mana::ColorSet::default();
                for id in &exiled {
                    colors = colors.union(self.base_characteristics(&self.objects[*id]).colors);
                }
                base.colors = Some(colors);
                base
            }
            _ => nothing(base),
        }
    }

    /// Characteristics of an object that may have left the game, falling
    /// back to last-known information.
    /// `f` with its `same` relation ("named ~", "that shares a color with
    /// it") filled in from `of` as it is now, or as it last existed (CR
    /// 608.2h). A face-down object has no name (CR 708.2).
    pub fn with_same_of(
        &self,
        f: &crate::card::ObjFilter,
        of: Option<ObjId>,
    ) -> crate::card::ObjFilter {
        if let Some(
            same @ crate::card::Same {
                of: crate::card::SameOf::Exiled(_),
                ..
            },
        ) = f.same
        {
            return self.with_same_exiled(f, same.what, of);
        }
        let c = of.and_then(|id| self.characteristics_or_lki(id));
        // "with the same total power and toughness": the sum, exactly; no
        // object, nothing matches.
        if f.same
            .is_some_and(|s| s.what == crate::card::SameWhat::TotalPowerToughness)
        {
            let mut g = f.clone();
            g.same = None;
            match c {
                Some(c) => {
                    g.status.pt_total = Some((
                        crate::card::Cmp::Exactly,
                        c.power.saturating_add(c.toughness),
                    ));
                }
                None => g.named = Some((crate::card::CardRef(u32::MAX), true)),
            }
            return g;
        }
        let def = c
            .as_ref()
            .map(|c| c.def)
            .filter(|d| *d != self.pool.face_down(false) && *d != self.pool.face_down(true));
        let power = c.as_ref().map(|c| c.power);
        let types = c.as_ref().map(|c| c.types).unwrap_or_default();
        f.with_same(def, c.map(|c| c.colors).unwrap_or_default(), power, types)
    }

    /// A filter with "named ~" filled in from the source ("target
    /// permanent not named ~"); other filters as they are.
    /// "with mana value X" is filled in from `x`, or else the X chosen for
    /// the source spell (CR 107.3), if known.
    pub(crate) fn source_filter<'f>(
        &self,
        f: &'f crate::card::ObjFilter,
        source: Option<ObjId>,
        x: Option<u32>,
    ) -> std::borrow::Cow<'f, crate::card::ObjFilter> {
        let announced_x = x;
        let x = if f.status.mana_value_x {
            x.or_else(|| source.and_then(|s| self.x_chosen(s)))
        } else {
            None
        };
        let mut out = match f.same {
            // A relation to another target ("two target permanents that
            // share a card type") is judged with the targets
            // (`that_player_ok`).
            // A relation to the triggering object is judged with the
            // stack object (`trigger_rel_ok`).
            Some(
                crate::card::Same {
                    of: crate::card::SameOf::Triggering,
                    ..
                }
                | crate::card::Same {
                    of: crate::card::SameOf::Target(_),
                    what:
                        crate::card::SameWhat::SharesType
                        | crate::card::SameWhat::SharesPermanentType
                        | crate::card::SameWhat::SharesCreatureType
                        | crate::card::SameWhat::DifferentController
                        | crate::card::SameWhat::SameController,
                },
            ) => {
                let mut g = f.clone();
                g.same = None;
                std::borrow::Cow::Owned(g)
            }
            Some(_) => std::borrow::Cow::Owned(self.with_same_of(f, source)),
            None => std::borrow::Cow::Borrowed(f),
        };
        if f.status.mana_value_x
            && let Some(x) = x
        {
            let g = out.to_mut();
            g.status.mana_value_x = false;
            g.mana_value = g
                .mana_value
                .map(|(cmp, n)| (cmp, u8::try_from(x).unwrap_or(u8::MAX).saturating_add(n)));
        }
        if f.status.spent_colors
            && let Some(s) = source
        {
            Self::fill_spent_colors(out.to_mut(), self.spent_on(s).colors());
        }
        // "target card of the chosen type" (Dawn-Blessed Pennant): the
        // source's choice as it entered, as it last existed once it has
        // been sacrificed to pay the cost (CR 608.2h).
        if f.chosen
            && let Some(s) = source
        {
            let chosen = self
                .objects
                .get(s)
                .map(|o| o.chosen)
                .or_else(|| self.lki.get(&s).map(|l| l.object.chosen))
                .unwrap_or_default();
            let g = out.to_mut().with_chosen(chosen);
            *out.to_mut() = g;
        }
        // "target creature with power less than or equal to the number of
        // creatures you control": counted for the source's controller.
        if let Some(b) = f.status.bound
            && let Some(s) = source
        {
            let controller = self
                .objects
                .get(s)
                .map(|o| o.controller)
                .or_else(|| self.lki.get(&s).map(|l| l.object.controller));
            // `with power X or less`: X of the source spell (CR 107.3).
            let x = (b.n == crate::card::Num::X)
                .then(|| announced_x.or_else(|| self.x_chosen(s)))
                .flatten();
            if let Some(x) = x {
                Self::fill_bound(out.to_mut(), x);
            } else if b.n != crate::card::Num::X
                && !self.count_reads_trigger(b.n, s)
                && let Some(controller) = controller
            {
                let v = self.eval_num_of(b.n, s, controller);
                Self::fill_bound(out.to_mut(), v);
            }
        }
        out
    }

    /// Whether count `n` of `source`'s card reads the object that
    /// triggered its ability ("that spell's mana value"): judged against
    /// it in `trigger_rel_ok`, not as a target is first listed.
    pub(crate) fn count_reads_trigger(&self, n: crate::card::Num, source: ObjId) -> bool {
        use crate::card::CountExpr;
        let crate::card::Num::Count(i) = n else {
            return false;
        };
        let Some(def) = self
            .objects
            .get(source)
            .or_else(|| self.lki.get(&source).map(|l| &l.object))
            .map(|o| o.def)
        else {
            return false;
        };
        matches!(
            self.pool.get(def).counts.get(usize::from(i)),
            Some(
                CountExpr::TriggerStat(_)
                    | CountExpr::ThatSpellX
                    | CountExpr::ThatSpellSpent
                    | CountExpr::ThatSpellKicks
                    | CountExpr::ThatSpellSpentColors
                    | CountExpr::ThatSpellSymbols(_)
                    | CountExpr::ThatSpellColors
                    | CountExpr::TriggerCounters(_)
                    | CountExpr::TriggerAmount
            )
        )
    }

    /// Whether count `n` of `source`'s card is its triggering event's
    /// amount (`CountExpr::TriggerAmount`).
    pub(crate) fn count_reads_amount(&self, n: crate::card::Num, source: ObjId) -> bool {
        let crate::card::Num::Count(i) = n else {
            return false;
        };
        self.objects
            .get(source)
            .or_else(|| self.lki.get(&source).map(|l| &l.object))
            .is_some_and(|o| {
                matches!(
                    self.pool.get(o.def).counts.get(usize::from(i)),
                    Some(crate::card::CountExpr::TriggerAmount)
                )
            })
    }

    /// A characteristic compared with a count (`StatusQuals::bound`),
    /// filled in with the count's value `v`: the power, toughness, or mana
    /// value threshold. "Less than 0" matches no mana value.
    pub fn fill_bound(g: &mut crate::card::ObjFilter, v: u32) {
        use crate::card::{Cmp, Stat};
        let Some(b) = g.status.bound.take() else {
            return;
        };
        let v = i64::from(v) - i64::from(b.strict);
        match b.stat {
            Stat::Power | Stat::Toughness => {
                let n = i16::try_from(v).unwrap_or(i16::MAX);
                if b.stat == Stat::Power {
                    g.power = Some((b.cmp, n));
                } else {
                    g.toughness = Some((b.cmp, n));
                }
            }
            Stat::ManaValue if v < 0 => g.mana_value = Some((Cmp::Exactly, u8::MAX)),
            Stat::ManaValue => g.mana_value = Some((b.cmp, u8::try_from(v).unwrap_or(u8::MAX))),
        }
    }

    /// Converge in a filter (`StatusQuals::spent_colors`): its mana value
    /// and power thresholds become the number of colors spent.
    pub fn fill_spent_colors(g: &mut crate::card::ObjFilter, colors: u32) {
        g.status.spent_colors = false;
        g.mana_value = g
            .mana_value
            .map(|(cmp, _)| (cmp, u8::try_from(colors).unwrap_or(u8::MAX)));
        g.power = g
            .power
            .map(|(cmp, _)| (cmp, i16::try_from(colors).unwrap_or(i16::MAX)));
    }

    /// Whether `id` is in combat with `source` as `with` asks (CR
    /// 509.1g); a source no longer on the battlefield as it last was, so
    /// the relation doesn't restrict (CR 113.7a).
    pub fn combat_with_ok(
        &self,
        with: Option<crate::card::CombatWith>,
        source: Option<ObjId>,
        id: ObjId,
    ) -> bool {
        use crate::card::CombatWith;
        let Some(with) = with else {
            return true;
        };
        let Some(source) = source else {
            return true;
        };
        if matches!(with, CombatWith::Crewed | CombatWith::Saddled) {
            return self.crewed.contains(&(source, id));
        }
        if with == CombatWith::CrewedBy {
            return self.crewed.contains(&(id, source));
        }
        if self
            .objects
            .get(source)
            .is_none_or(|o| o.zone != Zone::Battlefield)
        {
            return true;
        }
        let Some(cb) = self.combat.as_ref() else {
            return false;
        };
        let blocking = || {
            cb.attacker(source)
                .is_some_and(|a| a.blockers.contains(&id))
        };
        let blocked_by = || {
            cb.attacker(id)
                .is_some_and(|a| a.blockers.contains(&source))
        };
        match with {
            CombatWith::Blocking => blocking(),
            CombatWith::BlockedBy => blocked_by(),
            CombatWith::BlockingOrBlockedBy => blocking() || blocked_by(),
            CombatWith::Crewed | CombatWith::Saddled | CombatWith::CrewedBy => false,
        }
    }

    /// X of a spell on the stack if it was chosen (CR 107.3, 601.2b).
    pub fn x_chosen(&self, spell: ObjId) -> Option<u32> {
        self.x_values
            .iter()
            .find(|(id, _)| *id == spell)
            .map(|(_, x)| *x)
    }

    pub fn characteristics_or_lki(&self, id: ObjId) -> Option<Characteristics> {
        self.characteristics(id)
            .or_else(|| self.lki.get(&id).map(|l| l.characteristics))
    }

    pub fn is_creature_on_battlefield(&self, id: ObjId) -> bool {
        self.objects
            .get(id)
            .is_some_and(|o| o.zone == Zone::Battlefield)
            && self.characteristics(id).is_some_and(|c| c.is_creature())
    }

    pub fn permanents_of(&self, p: PlayerId) -> impl Iterator<Item = ObjId> + '_ {
        self.battlefield
            .iter()
            .copied()
            .filter(move |id| self.objects[*id].controller == p)
    }

    /// The creature `id` is paired with (CR 702.95b).
    pub fn partner(&self, id: ObjId) -> Option<ObjId> {
        self.pairs.iter().find_map(|&(a, b)| {
            if a == id {
                Some(b)
            } else if b == id {
                Some(a)
            } else {
                None
            }
        })
    }

    pub fn creatures_of(&self, p: PlayerId) -> impl Iterator<Item = ObjId> + '_ {
        self.permanents_of(p)
            .filter(move |id| self.is_creature_on_battlefield(*id))
    }

    /// Whether `target` is a legal target for `spec` chosen by `caster` (CR
    /// 115.5, 702.11 hexproof), for a spell or an ability of `source`.
    pub fn is_legal_target(
        &self,
        caster: PlayerId,
        spec: crate::card::TargetSpec,
        target: Target,
    ) -> bool {
        self.is_legal_target_for(caster, spec, target, None)
    }

    /// `is_legal_target` for an ability of `source` ("another target
    /// creature" excludes it).
    pub fn is_legal_target_for(
        &self,
        caster: PlayerId,
        spec: crate::card::TargetSpec,
        target: Target,
        source: Option<ObjId>,
    ) -> bool {
        self.is_legal_target_x(caster, spec, target, source, None)
    }

    /// A target's relation to the object that triggered its ability
    /// (`SameOf::Triggering`): "with lesser mana value" (than it, as it is
    /// or last existed), "other than that creature". Without a triggering
    /// object, or for another spec, it holds.
    pub fn trigger_rel_ok(
        &self,
        spec: crate::card::TargetSpec,
        t: Target,
        trigger_obj: Option<ObjId>,
        source: Option<ObjId>,
        trigger_amount: u32,
    ) -> bool {
        use crate::card::TargetSpec;
        let (TargetSpec::Filtered(f) | TargetSpec::GraveyardCard { filter: f, .. }) =
            self.pool.base_spec(spec)
        else {
            return true;
        };
        // "with mana value less than or equal to that spell's mana value"
        // (Hammerhead Tyrant): a bound read from the triggering object,
        // left out of `source_filter`.
        // "with mana value X or less, where X is the amount of damage
        // this creature dealt to that player" (Venerable Warsinger): the
        // triggering event's amount, with or without a triggering object.
        if let Some(b) = self.pool.filter(f).status.bound
            && let (Some(s), Target::Object(id)) = (source, t)
            && self.count_reads_trigger(b.n, s)
            && (trigger_obj.is_some() || self.count_reads_amount(b.n, s))
            && let Some(controller) = self
                .objects
                .get(s)
                .map(|o| o.controller)
                .or_else(|| self.lki.get(&s).map(|l| l.object.controller))
        {
            let v = i64::from(self.eval_num_trigger_amount(
                b.n,
                s,
                controller,
                trigger_obj,
                trigger_amount,
            )) - i64::from(b.strict);
            let have = match b.stat {
                crate::card::Stat::ManaValue => {
                    self.objects.get(id).map(|o| i64::from(self.mana_value(o)))
                }
                crate::card::Stat::Power => self.characteristics(id).map(|c| i64::from(c.power)),
                crate::card::Stat::Toughness => {
                    self.characteristics(id).map(|c| i64::from(c.toughness))
                }
            };
            if !have.is_some_and(|h| b.cmp.holds(h, v)) {
                return false;
            }
        }
        let Some(crate::card::Same {
            of: crate::card::SameOf::Triggering,
            what,
        }) = self.pool.filter(f).same
        else {
            return true;
        };
        let (Some(trig), Target::Object(id)) = (trigger_obj, t) else {
            return true;
        };
        match what {
            crate::card::SameWhat::NotIt => {
                id != trig && self.lki.get(&trig).and_then(|l| l.moved_to) != Some(id)
            }
            crate::card::SameWhat::LesserManaValue => {
                let mv = |x: ObjId| {
                    self.objects
                        .get(x)
                        .or_else(|| self.lki.get(&x).map(|l| &l.object))
                        .map(|o| self.mana_value(o))
                };
                match (mv(id), mv(trig)) {
                    (Some(a), Some(b)) => a < b,
                    _ => false,
                }
            }
            // "target card with the same name as that spell" (CR 201.2),
            // the triggering object as it is or last existed.
            crate::card::SameWhat::Name => {
                let named = |x: ObjId| {
                    self.characteristics_or_lki(x).map(|c| c.def).filter(|d| {
                        *d != self.pool.face_down(false) && *d != self.pool.face_down(true)
                    })
                };
                named(id).is_some_and(|d| Some(d) == named(trig))
            }
            _ => true,
        }
    }

    /// Whether target `t` for `spec` answers its filter's "that player"
    /// (`ObjFilter::that_player`): controlled by (a card in a graveyard,
    /// owned by) the triggering player or an earlier target's controller,
    /// as it last existed if it has left. With that player unknown, or no
    /// such relation, it doesn't restrict.
    #[allow(clippy::too_many_lines)] // one check per relation
    pub fn that_player_ok(
        &self,
        spec: crate::card::TargetSpec,
        t: Target,
        trigger_player: Option<PlayerId>,
        targets: &[Target],
    ) -> bool {
        use crate::card::{TargetSpec, ThatPlayer};
        let (TargetSpec::Filtered(f) | TargetSpec::GraveyardCard { filter: f, .. }) =
            self.pool.base_spec(spec)
        else {
            return true;
        };
        let filter = self.pool.filter(f);
        // "Exile up to one target Equipment attached to that creature"
        // (Fiery Annihilation): attached to the earlier target, as the
        // targets are chosen and as the spell resolves (CR 608.2b).
        if let Some(crate::card::AttachedTo::Target(n)) = filter.attached_to
            && let Some(Target::Object(host)) = targets.get(usize::from(n))
            && !matches!(t, Target::Object(id)
                if self.objects.get(id).is_some_and(|o| o.attached_to == Some(*host)))
        {
            return false;
        }
        // "two target creature cards that share a creature type": against
        // the earlier target, as it is or last existed.
        if let Some(crate::card::Same {
            of: crate::card::SameOf::Target(n),
            what: crate::card::SameWhat::SharesCreatureType,
        }) = filter.same
            && let Some(Target::Object(other)) = targets.get(usize::from(n))
            && let Target::Object(id) = t
            && *other != id
        {
            let (Some(a), Some(b)) = (
                self.characteristics_or_lki(id),
                self.characteristics_or_lki(*other),
            ) else {
                return false;
            };
            if !a.shares_creature_type(&b) {
                return false;
            }
        }
        // "two target creatures controlled by different players" (or "by
        // the same player"): against each other target, as it is or last
        // existed (both targets are illegal once one player controls both,
        // or once they have different controllers).
        if let Some(crate::card::Same {
            what:
                what @ (crate::card::SameWhat::DifferentController
                | crate::card::SameWhat::SameController),
            ..
        }) = filter.same
            && let Target::Object(id) = t
        {
            let same = what == crate::card::SameWhat::SameController;
            let controller = |id: &ObjId| {
                self.objects
                    .get(*id)
                    .filter(|o| o.zone == Zone::Battlefield)
                    .map(|o| o.controller)
                    .or_else(|| self.lki.get(id).map(|l| l.object.controller))
            };
            let mine = controller(&id);
            // "two target creatures controlled by the same player": each
            // other target's controller is this one's.
            if targets.iter().any(|o| match o {
                Target::Object(other) if *other != id => {
                    mine.is_some() && (controller(other) == mine) != same
                }
                _ => false,
            }) {
                return false;
            }
        }
        // "two target permanents that share a card type": against the
        // earlier target, as it is or last existed.
        if let Some(
            same @ crate::card::Same {
                of: crate::card::SameOf::Target(n),
                what: crate::card::SameWhat::SharesType | crate::card::SameWhat::SharesPermanentType,
            },
        ) = filter.same
            && let Some(Target::Object(other)) = targets.get(usize::from(n))
            && let Target::Object(id) = t
            && *other != id
        {
            let g = self.with_same_of(
                &crate::card::ObjFilter {
                    same: Some(same),
                    ..crate::card::ObjFilter::default()
                },
                Some(*other),
            );
            if !self
                .characteristics_or_lki(id)
                .is_some_and(|c| g.matches_characteristics(&c))
            {
                return false;
            }
        }
        let Some(rel) = filter.that_player else {
            return true;
        };
        let player = match rel {
            ThatPlayer::Triggering => trigger_player,
            ThatPlayer::ControllerOf(n) => match targets.get(usize::from(n)) {
                Some(Target::Object(id)) => self
                    .objects
                    .get(*id)
                    .map(|o| o.controller)
                    .or_else(|| self.lki.get(id).map(|l| l.object.controller)),
                _ => None,
            },
            ThatPlayer::Target(n) => match targets.get(usize::from(n)) {
                Some(Target::Player(p)) => Some(*p),
                _ => None,
            },
            // "up to one target creature that player or that planeswalker's
            // controller controls" (Soul of Shandalar): the target player,
            // or the target planeswalker's controller.
            ThatPlayer::TargetOrController { n, .. } => match targets.get(usize::from(n)) {
                Some(Target::Player(p)) => Some(*p),
                Some(Target::Object(id)) => self
                    .objects
                    .get(*id)
                    .map(|o| o.controller)
                    .or_else(|| self.lki.get(id).map(|l| l.object.controller)),
                _ => None,
            },
            ThatPlayer::Acting | ThatPlayer::Targets | ThatPlayer::Chosen => None,
        };
        let Some(player) = player else {
            return true;
        };
        match t {
            Target::Object(id) => self.objects.get(id).is_some_and(|o| {
                if o.zone == Zone::Battlefield {
                    o.controller == player
                } else {
                    o.owner == player
                }
            }),
            Target::Player(_) => false,
        }
    }

    /// `is_legal_target_for` with X taken as `x` ("with mana value X"
    /// while X is being chosen) rather than the spell's chosen X.
    pub fn is_legal_target_x(
        &self,
        caster: PlayerId,
        spec: crate::card::TargetSpec,
        target: Target,
        source: Option<ObjId>,
        x: Option<u32>,
    ) -> bool {
        self.spec_matches(caster, spec, target, source, x, true)
    }

    /// Whether `target` answers `spec`'s description; `targeting`: also
    /// that it can be targeted (hexproof, shroud, protection, CR 115.5).
    /// Without, the objects "each" means for an overloaded spell (CR
    /// 702.96a).
    #[allow(clippy::too_many_lines)]
    pub fn spec_matches(
        &self,
        caster: PlayerId,
        spec: crate::card::TargetSpec,
        target: Target,
        source: Option<ObjId>,
        x: Option<u32>,
        targeting: bool,
    ) -> bool {
        use crate::card::TargetSpec;
        if let TargetSpec::UpTo(_) | TargetSpec::Random(_) | TargetSpec::Many(_) = spec {
            return self.spec_matches(
                caster,
                self.pool.base_spec(spec),
                target,
                source,
                x,
                targeting,
            );
        }
        match target {
            Target::Player(p) => {
                p.index() < self.num_players()
                    && self.player(p).lost.is_none()
                    && match spec {
                        TargetSpec::Any
                        | TargetSpec::AnyOther
                        | TargetSpec::AnyOtherHost
                        | TargetSpec::Player
                        | TargetSpec::PlayerOrPlaneswalker
                        | TargetSpec::PlayerOrBattle
                        | TargetSpec::PermanentOrPlayer => true,
                        TargetSpec::AnyDamaged => {
                            self.tallied(crate::card::TurnEvent::Damaged, p) > 0
                        }
                        TargetSpec::PlayerLostLife => {
                            self.tallied(crate::card::TurnEvent::LifeLost, p) > 0
                        }
                        TargetSpec::PlayerDamagedBySource => {
                            source.is_some_and(|s| self.damaged_players_this_turn.contains(&(s, p)))
                        }
                        TargetSpec::PlayerCombatDamagedBySource => source.is_some_and(|s| {
                            self.combat_damaged_players_this_turn.contains(&(s, p))
                        }),
                        TargetSpec::Opponent | TargetSpec::OpponentOrPlaneswalker => p != caster,
                        _ => false,
                    }
                    && (!targeting || self.player_targetable(p, caster, source))
            }
            Target::Object(id) => {
                let Some(obj) = self.objects.get(id) else {
                    return false;
                };
                // "Cards in graveyards can't be the targets of spells or
                // abilities."
                if targeting
                    && obj.zone == Zone::Graveyard
                    && self.rule_in_force(crate::card::RuleKind::GraveyardUntargetable)
                {
                    return false;
                }
                // (A variant test, not the derived `==`: that is a call
                // for every object judged.)
                if matches!(spec, TargetSpec::CreatureCardInYourGraveyard) {
                    return obj.zone == Zone::Graveyard
                        && obj.owner == caster
                        && self.pool.get(obj.def).is_creature();
                }
                if let TargetSpec::GraveyardCard { filter, who, .. } = spec {
                    let whose = match who {
                        crate::card::Who::Any => true,
                        crate::card::Who::You => obj.owner == caster,
                        crate::card::Who::Opponents => obj.owner != caster,
                    };
                    let c = self.base_characteristics(obj);
                    // "another target card": the source's card after it
                    // moved to the graveyard is the source still.
                    let filter = self.pool.filter(filter);
                    // "with mana value less than or equal to this
                    // creature's power": its power as it is, or as it last
                    // existed on the battlefield (a dies trigger), not the
                    // card's in the graveyard.
                    let filled;
                    let filter = if filter
                        .same
                        .is_some_and(|s| s.what == crate::card::SameWhat::ManaValueAtMostPower)
                    {
                        filled = self.with_same_of(filter, source);
                        &filled
                    } else {
                        filter
                    };
                    // "of the chosen type": the source permanent's choice,
                    // before the source moves on to the graveyard.
                    let filled_chosen;
                    let filter = if filter.chosen
                        && let Some(s) = source
                    {
                        let chosen = self
                            .objects
                            .get(s)
                            .map(|o| o.chosen)
                            .or_else(|| self.lki.get(&s).map(|l| l.object.chosen))
                            .unwrap_or_default();
                        filled_chosen = filter.with_chosen(chosen);
                        &filled_chosen
                    } else {
                        filter
                    };
                    let source = source.map(|s| self.current_object(s).unwrap_or(s));
                    let f = self.source_filter(filter, source, x);
                    return obj.zone == Zone::Graveyard
                        && whose
                        && f.matches(id, obj.owner, &c, source, None)
                        && self.status_ok(&f, id);
                }
                // "target permanent or suspended card": the permanent as
                // a filtered target, the card if it's suspended.
                // "target creature on the battlefield or creature card in a
                // graveyard": the card as a graveyard target, else the
                // permanent.
                if let TargetSpec::PermanentOrGraveyard(f) = spec {
                    let as_spec = if obj.zone == Zone::Graveyard {
                        TargetSpec::GraveyardCard {
                            filter: f,
                            who: crate::card::Who::Any,
                            graveyards: false,
                        }
                    } else {
                        TargetSpec::Filtered(f)
                    };
                    return self.spec_matches(caster, as_spec, target, source, x, targeting);
                }
                // "target instant or sorcery card from your graveyard or
                // exiled card with flashback you own": as a graveyard or an
                // exile target, by where it is.
                if let TargetSpec::GraveyardOrExile { grave, exile } = spec {
                    let as_spec = match obj.zone {
                        Zone::Graveyard => TargetSpec::GraveyardCard {
                            filter: grave,
                            who: crate::card::Who::You,
                            graveyards: false,
                        },
                        Zone::Exile => TargetSpec::ExileCard {
                            filter: exile,
                            who: crate::card::Who::You,
                            linked: false,
                        },
                        _ => return false,
                    };
                    return self.spec_matches(caster, as_spec, target, source, x, targeting);
                }
                if let TargetSpec::PermanentOrSuspended(f) = spec {
                    if obj.zone == Zone::Exile {
                        return self.is_suspended(obj);
                    }
                    return self.spec_matches(
                        caster,
                        TargetSpec::Filtered(f),
                        target,
                        source,
                        x,
                        targeting,
                    );
                }
                // "target exiled card with warp", "target creature card
                // exiled with The Darkness Crystal" (CR 607.2a): a face-up
                // card in exile (a face-down one has no characteristics a
                // filter could match, CR 406.3a).
                if let TargetSpec::ExileCard {
                    filter,
                    who,
                    linked,
                } = spec
                {
                    let whose = match who {
                        crate::card::Who::Any => true,
                        crate::card::Who::You => obj.owner == caster,
                        crate::card::Who::Opponents => obj.owner != caster,
                    };
                    if obj.zone != Zone::Exile
                        || !whose
                        || obj.marks & OBJ_FACE_DOWN_EXILE != 0
                        || obj.kind != crate::state::ObjKind::Card
                    {
                        return false;
                    }
                    if linked
                        && !source.is_some_and(|s| {
                            self.linked_exiles
                                .iter()
                                .any(|l| l.source == s && l.card == id)
                        })
                    {
                        return false;
                    }
                    let c = self.base_characteristics(obj);
                    let source = source.map(|s| self.current_object(s).unwrap_or(s));
                    let f = self.source_filter(self.pool.filter(filter), source, x);
                    return f.matches(id, obj.owner, &c, source, None) && self.status_ok(&f, id);
                }
                if let TargetSpec::OnStack {
                    spells,
                    activated,
                    triggered,
                    source: source_type,
                    yours,
                    single,
                    instant_sorcery,
                    noncreature,
                    quals,
                    ..
                } = spec
                {
                    if obj.zone != Zone::Stack
                        || (yours && obj.controller != caster)
                        || (quals & crate::card::STACK_OTHERS != 0 && obj.controller == caster)
                    {
                        return false;
                    }
                    // CR 115.9a: the times a target was chosen for it.
                    if single && obj.targets.iter().filter(|t| !t.is_none()).count() != 1 {
                        return false;
                    }
                    let Some(sa) = obj.ability else {
                        return spells
                            && (!instant_sorcery
                                || self.characteristics(id).is_some_and(|c| {
                                    c.types.contains(CardType::Instant)
                                        || c.types.contains(CardType::Sorcery)
                                }))
                            && (!noncreature
                                || self.characteristics(id).is_some_and(|c| !c.is_creature()))
                            // "or colorless spell", "or legendary spell".
                            && (quals & crate::card::STACK_COLORLESS == 0
                                || self.characteristics(id).is_some_and(|c| c.colors.count() == 0))
                            && (quals & crate::card::STACK_LEGENDARY == 0
                                || self.characteristics(id).is_some_and(|c| {
                                    c.supertypes.contains(crate::card::Supertype::Legendary)
                                }));
                    };
                    let kind_ok = match self.pool.ability(sa.ability) {
                        // "loyalty ability of a planeswalker".
                        crate::card::AbilityDef::Activated(a)
                            if quals & crate::card::STACK_LOYALTY != 0 =>
                        {
                            activated && a.is_loyalty()
                        }
                        crate::card::AbilityDef::Activated(_) => activated,
                        crate::card::AbilityDef::Triggered(_) => triggered,
                        _ => false,
                    };
                    // "from an artifact source": the source as it is, or as
                    // it last existed (CR 113.7a).
                    return kind_ok
                        && source_type.is_none_or(|t| {
                            self.characteristics_or_lki(sa.source)
                                .is_some_and(|c| c.types.contains(t))
                        });
                }
                // "target spell or creature": a spell, or a permanent
                // judged like `Filtered` below.
                // Its qualities other than the permanent's card types apply
                // to the spell too ("target spell or permanent with mana
                // value 1 or greater").
                if let TargetSpec::SpellOr(f) = spec
                    && obj.zone == Zone::Stack
                {
                    if obj.kind == ObjKind::Ability {
                        return false;
                    }
                    let mut f = self.pool.filter(f).clone();
                    f.types = crate::card::TypeSet::default();
                    let c = self.base_characteristics(obj);
                    return f.matches(id, obj.controller, &c, source, Some(caster));
                }
                if spec.is_spell() {
                    if obj.zone != Zone::Stack || obj.kind == ObjKind::Ability {
                        return false;
                    }
                    let creature = self.pool.get(obj.def).is_creature();
                    return match spec {
                        TargetSpec::CreatureSpell => creature,
                        TargetSpec::NoncreatureSpell => !creature,
                        TargetSpec::SpellFiltered(f) => {
                            let c = self.base_characteristics(obj);
                            // "counter target spell with mana value X": X
                            // of the source spell (CR 107.3).
                            let f = self.source_filter(self.pool.filter(f), source, x);
                            f.matches(id, obj.controller, &c, source, Some(caster))
                                && self.status_ok(&f, id)
                                && f.targeting
                                    .as_ref()
                                    .is_none_or(|t| self.spell_targets(obj, t, caster, source))
                        }
                        _ => true,
                    };
                }
                if obj.zone != Zone::Battlefield {
                    return false;
                }
                let Some(c) = self.characteristics(id) else {
                    return false;
                };
                let type_ok = match spec {
                    // CR 115.4: "any target" is a creature, player,
                    // planeswalker, or battle.
                    TargetSpec::Any => c.is_creature() || c.is_planeswalker() || c.is_battle(),
                    TargetSpec::AnyOther => {
                        (c.is_creature() || c.is_planeswalker() || c.is_battle())
                            && Some(id) != source
                    }
                    TargetSpec::AnyOtherHost => {
                        (c.is_creature() || c.is_planeswalker() || c.is_battle())
                            && Some(id) != source
                            && source
                                .and_then(|s| self.objects.get(s))
                                .and_then(|s| s.attached_to)
                                != Some(id)
                    }
                    TargetSpec::AnyDamaged => {
                        (c.is_creature() || c.is_planeswalker() || c.is_battle())
                            && self.damaged_by_this_turn.iter().any(|(_, d)| *d == id)
                    }
                    TargetSpec::CreatureOrPlaneswalker => c.is_creature() || c.is_planeswalker(),
                    TargetSpec::PlayerOrBattle => c.is_battle(),
                    TargetSpec::PermanentOrPlayer | TargetSpec::Permanent => true,
                    TargetSpec::PlayerOrPlaneswalker | TargetSpec::OpponentOrPlaneswalker => {
                        c.is_planeswalker()
                    }
                    TargetSpec::Land => c.is_land(),
                    TargetSpec::Creature => c.is_creature(),
                    TargetSpec::CreatureWithSubtype(s) => c.is_creature() && c.has_subtype(s),
                    TargetSpec::OtherCreature => c.is_creature() && Some(id) != source,
                    TargetSpec::TappedCreature => c.is_creature() && obj.tapped,
                    TargetSpec::CreatureYouControl => c.is_creature() && obj.controller == caster,
                    TargetSpec::NonlegendaryCreatureYouControl => {
                        c.is_creature()
                            && obj.controller == caster
                            && !c.supertypes.contains(crate::card::Supertype::Legendary)
                    }
                    TargetSpec::ArtifactCreatureOrLand => {
                        c.is_creature() || c.is_land() || c.types.contains(CardType::Artifact)
                    }
                    TargetSpec::ArtifactOrEnchantment => {
                        c.types.contains(CardType::Artifact)
                            || c.types.contains(CardType::Enchantment)
                    }
                    TargetSpec::Artifact => c.types.contains(CardType::Artifact),
                    TargetSpec::Enchantment => c.types.contains(CardType::Enchantment),
                    TargetSpec::OtherPermanent => Some(id) != source,
                    TargetSpec::ArtifactOrCreature => {
                        c.is_creature() || c.types.contains(CardType::Artifact)
                    }
                    TargetSpec::AttackingOrBlockingCreature => {
                        c.is_creature()
                            && self.combat.as_ref().is_some_and(|cb| {
                                cb.attackers
                                    .iter()
                                    .any(|a| a.id == id || a.blockers.contains(&id))
                            })
                    }
                    TargetSpec::AttackingCreature => {
                        c.is_creature()
                            && self
                                .combat
                                .as_ref()
                                .is_some_and(|cb| cb.attackers.iter().any(|a| a.id == id))
                    }
                    TargetSpec::BlockingCreature => {
                        c.is_creature()
                            && self
                                .combat
                                .as_ref()
                                .is_some_and(|cb| cb.blocked_by(id).is_some())
                    }
                    TargetSpec::Filtered(f) | TargetSpec::SpellOr(f) => {
                        let f = self.source_filter(self.pool.filter(f), source, x);
                        f.matches(id, obj.controller, &c, source, Some(caster))
                            && self.status_ok(&f, id)
                            // "target creature you own".
                            && (!f.status.you_own || obj.owner == caster)
                            && (!f.status.not_own || obj.owner != caster)
                            && (!f.status.player_quals() || self.player_quals_ok(&f.status, id, caster))
                            && self.combat_with_ok(f.combat_with, source, id)
                            // "other than enchanted creature".
                            && !(f.not_attached
                                && source
                                    .and_then(|s| self.objects.get(s))
                                    .and_then(|s| s.attached_to)
                                    == Some(id))
                    }
                    TargetSpec::SpellFiltered(_)
                    | TargetSpec::GraveyardCard { .. }
                    | TargetSpec::ExileCard { .. }
                    | TargetSpec::PermanentOrSuspended(_)
                    | TargetSpec::PermanentOrGraveyard(_)
                    | TargetSpec::GraveyardOrExile { .. }
                    | TargetSpec::Player
                    | TargetSpec::PlayerLostLife
                    | TargetSpec::PlayerDamagedBySource
                    | TargetSpec::PlayerCombatDamagedBySource
                    | TargetSpec::Opponent
                    | TargetSpec::Spell
                    | TargetSpec::CreatureSpell
                    | TargetSpec::NoncreatureSpell
                    | TargetSpec::OnStack { .. }
                    | TargetSpec::UpTo(_)
                    | TargetSpec::Random(_)
                    | TargetSpec::Many(_)
                    | TargetSpec::CreatureCardInYourGraveyard => false,
                };
                if !targeting {
                    return type_ok;
                }
                // "as though they didn't have hexproof" (Nowhere to Run).
                let exposed = || {
                    c.is_creature() && self.creatures_exposed(obj.controller)
                        || self.exposed_to(obj.controller, caster, c.is_creature(), false)
                };
                let hexproof_ok = (!c.has(Keyword::Hexproof)
                    || obj.controller == caster
                    || exposed())
                    && !c.has(Keyword::Shroud)
                    // CR 702.11d: "hexproof from [quality]": not by spells
                    // or abilities an opponent controls from such sources.
                    && (!c.has(Keyword::HexproofFromFilter)
                        || exposed()
                        || !source
                            .and_then(|s| self.characteristics_or_lki(s))
                            .is_some_and(|sc| {
                                // A spell is its own source (an ability's
                                // is its permanent or card).
                                let spell = source
                                    .and_then(|s| self.objects.get(s))
                                    .is_some_and(|o| o.zone == Zone::Stack && o.ability.is_none());
                                c.abilities.iter().any(|a| match self.pool.ability(*a) {
                                    crate::card::AbilityDef::HexproofFrom(f) => {
                                        obj.controller != caster
                                            // "hexproof from each of its
                                            // colors": a source sharing one
                                            // (the filter has nothing else).
                                            && if f.same
                                                == Some(crate::card::Same {
                                                    of: crate::card::SameOf::Source,
                                                    what: crate::card::SameWhat::Color,
                                                })
                                            {
                                                sc.colors.intersects(c.colors)
                                            } else {
                                                f.matches_characteristics(&sc)
                                            }
                                    }
                                    // CR 115.4: "can't be the target of
                                    // blue or black spells".
                                    crate::card::AbilityDef::Untargetable(u) => {
                                        (!u.opponents || obj.controller != caster)
                                            && (if spell { u.spells } else { u.abilities })
                                            && u.from.matches_characteristics(&sc)
                                    }
                                    _ => false,
                                })
                            }));
                // CR 702.16b: protection from a quality forbids targeting by
                // spells and abilities from sources with it.
                let protection_ok = !c.keywords.intersects(crate::card::KeywordSet::PROTECTION)
                    || !source
                        .and_then(|s| self.characteristics_or_lki(s))
                        .is_some_and(|sc| {
                            // A spell is its own source (CR 702.16b).
                            let spell = source
                                .and_then(|s| self.objects.get(s))
                                .is_some_and(|o| o.zone == Zone::Stack && o.ability.is_none());
                            c.protected_from(&sc, caster != obj.controller, &self.pool, spell)
                        });
                type_ok && hexproof_ok && protection_ok && self.target_ban_ok(id, caster, source)
            }
        }
    }

    /// Players still in the game.
    pub fn players_in_game(&self) -> impl Iterator<Item = PlayerId> + '_ {
        (0..self.num_players())
            .map(|i| PlayerId(u8::try_from(i).unwrap_or(0)))
            .filter(move |p| self.player(*p).lost.is_none())
    }
}

/// The kinds of event (`replace::Proposed`) a replacement effect of `r`
/// can apply to (`GameState::applies`), one bit each: damage, gaining
/// life, losing life, a draw, a move to a graveyard, entering the
/// battlefield, counters, destruction. "As this enters" applies from the
/// entering permanent only; any other (milling, drawing several, tokens,
/// mana) counts as meeting every kind.
fn replaces_kind(r: &crate::card::Replaces) -> u16 {
    use crate::card::Replaces as R;
    match r {
        R::Damage { .. } | R::DamageToAndBy { .. } => 1,
        R::GainLife { .. } | R::GainLifeByOwn => 1 << 1,
        R::LoseLife { .. } => 1 << 2,
        R::Draw { .. } => 1 << 3,
        R::ToGraveyard { .. }
        | R::FilteredToGraveyard { .. }
        | R::ThisToGraveyard
        | R::Dies { .. } => 1 << 4,
        R::OthersEnter { .. } | R::EntersUncast { .. } => 1 << 5,
        R::PlusCounters { .. } | R::AnyCounters { .. } => 1 << 5 | 1 << 6,
        R::Destroy { .. } => 1 << 7,
        R::Enters => 0,
        _ => u16::MAX,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cast_info_flags_share_no_bit() {
        let mut seen = 0u32;
        for f in super::CastInfo::ALL {
            assert_eq!(seen & f, 0, "flag {f:#x} overlaps another");
            seen |= f;
        }
    }

    /// Each `CastInfo` fact has its own bit: casting from hand once shared
    /// a bit with paying the second additional cost.
    #[test]
    fn cast_info_facts_are_independent() {
        let mut c = CastInfo::default();
        c.set_cast_from(Zone::Hand);
        assert!(!c.other_cost());
        c.set_other_cost(true);
        assert_eq!(c.cast_from(), Some(Zone::Hand));
        c.set_other_cost(false);
        assert_eq!(c.cast_from(), Some(Zone::Hand));
    }

    use super::*;

    /// `GameObject` is cloned on every zone change and `Characteristics` on
    /// every rules query; keep them small (design §8).
    #[test]
    fn hot_structs_stay_small() {
        let (o, c) = (
            std::mem::size_of::<GameObject>(),
            std::mem::size_of::<Characteristics>(),
        );
        eprintln!(
            "GameObject {o} bytes, Characteristics {c} bytes, Flow {} bytes, Event {} bytes",
            std::mem::size_of::<Flow>(),
            std::mem::size_of::<Event>()
        );
        assert!(o <= 136, "GameObject is {o} bytes");
        // 80 since the keyword set outgrew 64 bits (banding and "can't
        // crew Vehicles" took the last two; 2026-11-19).
        assert!(c <= 80, "Characteristics is {c} bytes");
    }
}
