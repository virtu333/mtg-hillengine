//! Printed card definitions (CR 200–212): the immutable characteristics a
//! card has in the card database, before any effect applies. Definitions
//! are built by the `antikythera-dsl` compiler from the card files under `cards/`;
//! the [`Builder`] here is what it (and tests) construct them with.

use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::mana::{Color, ColorSet, Mana, ManaCost};

/// Index of a definition in a [`CardPool`].
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct CardRef(pub u32);

/// Card types (CR 205.2a).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[repr(u8)]
pub enum CardType {
    Artifact,
    Battle,
    Creature,
    Enchantment,
    Instant,
    Kindred,
    Land,
    Planeswalker,
    Sorcery,
}

#[derive(Copy, Clone, Eq, PartialEq, Hash, Default, Serialize, Deserialize)]
pub struct TypeSet(u16);

impl TypeSet {
    pub const EMPTY: TypeSet = TypeSet(0);

    pub fn of(types: impl IntoIterator<Item = CardType>) -> Self {
        types.into_iter().fold(TypeSet(0), TypeSet::with)
    }

    #[must_use]
    pub const fn with(self, t: CardType) -> Self {
        TypeSet(self.0 | (1 << (t as u16)))
    }

    #[must_use]
    pub const fn without(self, t: CardType) -> Self {
        TypeSet(self.0 & !(1 << (t as u16)))
    }

    pub const fn contains(self, t: CardType) -> bool {
        self.0 & (1 << (t as u16)) != 0
    }

    pub const fn contains_all(self, other: TypeSet) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn intersects(self, other: TypeSet) -> bool {
        self.0 & other.0 != 0
    }

    #[must_use]
    pub const fn union(self, other: TypeSet) -> Self {
        TypeSet(self.0 | other.0)
    }

    /// Number of types in the set.
    pub const fn len(self) -> u32 {
        self.0.count_ones()
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The types in the set, in `CardType` order.
    pub fn iter(self) -> impl Iterator<Item = CardType> {
        [
            CardType::Artifact,
            CardType::Battle,
            CardType::Creature,
            CardType::Enchantment,
            CardType::Instant,
            CardType::Kindred,
            CardType::Land,
            CardType::Planeswalker,
            CardType::Sorcery,
        ]
        .into_iter()
        .filter(move |t| self.contains(*t))
    }

    pub const fn is_permanent_type(self) -> bool {
        self.contains(CardType::Artifact)
            || self.contains(CardType::Battle)
            || self.contains(CardType::Creature)
            || self.contains(CardType::Enchantment)
            || self.contains(CardType::Land)
            || self.contains(CardType::Planeswalker)
    }
}

impl fmt::Debug for TypeSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for t in [
            CardType::Artifact,
            CardType::Battle,
            CardType::Creature,
            CardType::Enchantment,
            CardType::Instant,
            CardType::Kindred,
            CardType::Land,
            CardType::Planeswalker,
            CardType::Sorcery,
        ] {
            if self.contains(t) {
                if !first {
                    write!(f, " ")?;
                }
                write!(f, "{t:?}")?;
                first = false;
            }
        }
        Ok(())
    }
}

/// Supertypes (CR 205.4a).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[repr(u8)]
pub enum Supertype {
    Basic,
    Legendary,
    Snow,
    World,
}

#[derive(Copy, Clone, Eq, PartialEq, Hash, Default, Serialize, Deserialize)]
pub struct SupertypeSet(u8);

impl SupertypeSet {
    pub fn of(types: impl IntoIterator<Item = Supertype>) -> Self {
        types.into_iter().fold(SupertypeSet(0), SupertypeSet::with)
    }

    #[must_use]
    pub const fn with(self, t: Supertype) -> Self {
        SupertypeSet(self.0 | (1 << (t as u8)))
    }

    pub const fn contains(self, t: Supertype) -> bool {
        self.0 & (1 << (t as u8)) != 0
    }

    #[must_use]
    pub const fn without(self, t: Supertype) -> Self {
        SupertypeSet(self.0 & !(1 << (t as u8)))
    }

    pub const fn contains_all(self, other: SupertypeSet) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn intersects(self, other: SupertypeSet) -> bool {
        self.0 & other.0 != 0
    }
}

impl fmt::Debug for SupertypeSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for t in [
            Supertype::Basic,
            Supertype::Legendary,
            Supertype::Snow,
            Supertype::World,
        ] {
            if self.contains(t) {
                if !first {
                    write!(f, " ")?;
                }
                write!(f, "{t:?}")?;
                first = false;
            }
        }
        Ok(())
    }
}

/// Keyword abilities implemented in M1 (CR 702). Each is desugared by the
/// engine into the rules that define it; the keyword itself is only what
/// other effects refer to ("has flying").
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[repr(u8)]
pub enum Keyword {
    Deathtouch,
    Defender,
    DoubleStrike,
    FirstStrike,
    Flash,
    Flying,
    Haste,
    Hexproof,
    Indestructible,
    Lifelink,
    Menace,
    /// CR 702.108: a triggered ability; see `CardPool::keyword_trigger`.
    Prowess,
    Reach,
    Trample,
    Vigilance,
    /// "This creature can't attack." Not a CR keyword; a restriction the
    /// engine keeps with the keywords so effects can grant it.
    CantAttack,
    /// "This creature can't block."
    CantBlock,
    /// "This creature attacks each combat if able."
    MustAttack,
    /// "This creature can't be blocked."
    Unblockable,
    /// Landwalk (CR 702.14): can't be blocked as long as the defending
    /// player controls a land with that basic land type.
    Plainswalk,
    Islandwalk,
    Swampwalk,
    Mountainwalk,
    Forestwalk,
    /// Protection from a color (CR 702.16): can't be damaged, enchanted or
    /// equipped, blocked, or targeted by anything of that color (DEBT).
    ProtectionFromWhite,
    ProtectionFromBlue,
    ProtectionFromBlack,
    ProtectionFromRed,
    ProtectionFromGreen,
    /// CR 702.114: this object is colorless (a characteristic-defining
    /// ability applied to the printed values in every zone).
    Devoid,
    /// CR 702.73: this object is every creature type, in every zone.
    Changeling,
    /// CR 702.18: can't be the target of spells or abilities.
    Shroud,
    /// CR 702.36: can't be blocked except by artifact and/or black creatures.
    Fear,
    /// CR 702.13: can't be blocked except by artifact creatures and/or
    /// creatures that share a color with it.
    Intimidate,
    /// CR 702.28: can block or be blocked by only creatures with shadow.
    Shadow,
    /// CR 702.31: can't be blocked except by creatures with horsemanship.
    Horsemanship,
    /// CR 702.118: can't be blocked by creatures with greater power.
    Skulk,
    /// CR 702.80: damage to creatures is dealt as -1/-1 counters.
    Wither,
    /// CR 702.90: damage to creatures as -1/-1 counters, to players as
    /// poison counters.
    Infect,
    /// CR 702.83: a triggered ability; see `CardPool::keyword_trigger`.
    Exalted,
    /// CR 702.79: a triggered ability (return with a -1/-1 counter).
    Persist,
    /// CR 702.93: a triggered ability (return with a +1/+1 counter).
    Undying,
    /// Protection from a quality other than a color ("protection from
    /// artifacts", CR 702.16): a marker that one of the object's
    /// abilities is an `AbilityDef::Protection`. Not printed.
    ProtectionFromFilter,
    /// Landwalk of a kind other than a basic land type ("snow
    /// forestwalk", "nonbasic landwalk", CR 702.14a): a marker that one of
    /// the object's abilities is an `AbilityDef::Landwalk`. Not printed.
    LandwalkFilter,
    /// "This creature can't attack alone." (CR 506.5)
    CantAttackAlone,
    /// "This creature can't block alone."
    CantBlockAlone,
    /// CR 702.25: a triggered ability; see `CardPool::keyword_trigger`.
    Flanking,
    /// "Doesn't untap during its controller's untap step" (CR 502.3): a
    /// restriction kept with the keywords.
    DoesntUntap,
    /// "Can't become untapped": no effect or rule untaps it (the untap
    /// step included), so a stun counter on it stays (CR 122.1d needs it
    /// to be about to become untapped).
    CantBecomeUntapped,
    /// "Can't have counters put on it" (Blossombind): no counter is put on
    /// it (CR 122.6 doesn't happen; a replacement that would add more has
    /// nothing to modify).
    CantHaveCounters,
    /// CR 702.51: creatures tapped while casting pay for {1} or one mana of
    /// their color.
    Convoke,
    /// CR 702.126: artifacts tapped while casting pay for {1}.
    Improvise,
    /// Marks a card with evoke (CR 702.74): its "sacrifice it as it enters
    /// if evoked" trigger. Printed as "Evoke {cost}", not as a keyword.
    Evoke,
    /// CR 702.85: as it's cast, exile cards from the top of the library
    /// until a cheaper nonland card, which may be cast free.
    Cascade,
    /// CR 702.88: cast from hand, it's exiled as it resolves and may be
    /// cast free at its owner's next upkeep.
    Rebound,
    /// CR 702.110: "When this creature enters, you may sacrifice a
    /// creature."
    Exploit,
    /// CR 702.66: each card exiled from the graveyard while casting pays
    /// for {1}.
    Delve,
    /// "This creature blocks each combat if able." A blocking requirement
    /// (CR 509.1c).
    MustBlock,
    /// "This creature must be blocked if able." A blocking requirement on
    /// the defending player's creatures (CR 509.1c).
    MustBeBlocked,
    /// "All creatures able to block this creature do so." One requirement
    /// per creature able to block it (CR 509.1c).
    Lure,
    /// "This creature can block an additional creature each combat."
    /// (CR 509.1a; instances don't add up here.)
    BlockAdditional,
    /// "This creature can block any number of creatures."
    BlockAny,
    /// "This creature can attack as though it didn't have defender." (CR
    /// 702.3b): defender doesn't stop it attacking.
    AttackDespiteDefender,
    /// "Its activated abilities can't be activated" (Arrest): a
    /// restriction kept with the keywords, covering mana abilities too
    /// (CR 605.1a, 602.5).
    CantActivate,
    /// "Its activated abilities can't be activated unless they're mana
    /// abilities" (Realmbreaker's Grasp).
    CantActivateNonMana,
    /// CR 702.22: attacks in a band with other creatures with banding and
    /// up to one without; a band is blocked as a group, and its
    /// controller divides the combat damage of creatures blocking or
    /// blocked by one with banding.
    Banding,
    /// "can't crew Vehicles" (CR 702.122d): it can't be tapped to pay a
    /// crew cost.
    CantCrew,
    /// "Untap this creature during each other player's untap step." (CR
    /// 502.3): it untaps in every untap step, not only its controller's.
    UntapsDuringOthers,
    /// "You may choose not to untap this creature during your untap step."
    /// (CR 502.3): its controller is asked, as their untap step untaps
    /// permanents, whether it stays tapped.
    MayNotUntap,
    /// "This creature can't be equipped." (CR 301.5c): an Equipment
    /// doesn't become attached to it, and one attached to it becomes
    /// unattached (CR 704.5n); it can still be targeted by equip.
    CantBeEquipped,
    /// "assigns combat damage equal to its toughness rather than its
    /// power" (CR 510.1a): its combat damage is its toughness.
    AssignsToughness,
    /// "If Loot's power is negative, he assigns combat damage as though
    /// his power were positive." (CR 510.1a): a negative power assigns
    /// its absolute value.
    AssignsNegativePower,
    /// "stations permanents using its toughness rather than its power"
    /// (Tapestry Warden, CR 702.184a): tapped for a station cost, it
    /// counts its toughness.
    StationsToughness,
    /// CR 702.147: "This creature can't block. When this creature
    /// attacks, sacrifice it at end of combat." Its triggered half is
    /// `CardPool::keyword_trigger`.
    Decayed,
    /// CR 702.26: it phases in or out before its controller untaps during
    /// each of their untap steps.
    Phasing,
    /// CR 702.99: as the spell resolves, its card may be exiled encoded on
    /// a creature its controller controls (`GameState::encoded`).
    Cipher,
    /// Hexproof from a quality (CR 702.11d): a marker that one of the
    /// object's abilities is an `AbilityDef::HexproofFrom`. Not printed.
    HexproofFromFilter,
    /// CR 702.192a: as the spell resolves it is exiled; the first time a
    /// spell its controller controls with its name resolves, a copy of it
    /// may be cast free at the beginning of each of their precombat main
    /// phases for the rest of the game (`Builtin::Paradigm`).
    Paradigm,
    /// CR 702.61a: "As long as this spell is on the stack, players can't
    /// cast other spells or activate abilities that aren't mana
    /// abilities."
    SplitSecond,
    /// CR 702.127a: on a split card's half, "You may cast this half of
    /// this split card from your graveyard," "This half of this split
    /// card can't be cast from any zone other than a graveyard," and "If
    /// this spell was cast from a graveyard, exile it instead of putting
    /// it anywhere else any time it would leave the stack." The split card
    /// itself has it too, so the graveyard lists it (`graveyard_active`).
    Aftermath,
    /// CR 702.102a: on both halves of a split card, "you may cast one or
    /// both halves of this card from your hand": the fused split spell is
    /// the card's third face (CR 702.102b-d). The split card has it too.
    Fuse,
    /// "Enchanted creature can't attack, block, or transform." (CR
    /// 701.27): no effect transforms it. A restriction kept with the
    /// keywords.
    CantTransform,
    /// "can't become suspected" (Airtight Alibi; CR 701.60): suspecting it
    /// does nothing. A restriction kept with the keywords.
    CantBeSuspected,
    /// "can't be attacked" (The Aetherspark, CR 508.1b): a planeswalker
    /// or battle no creature may attack. A restriction kept with the
    /// keywords.
    CantBeAttacked,
    /// "can't be beamed up" (Marooned): not returned to its owner's hand
    /// to pay a beam me up cost (`CardDef::beam_me_up`). A restriction
    /// kept with the keywords.
    CantBeBeamedUp,
    /// "You may have this creature assign its combat damage as though it
    /// weren't blocked." (Thorn Elemental, CR 510.1c-d): blocked, its
    /// controller may assign all its combat damage to the player,
    /// planeswalker or battle it's attacking instead of dividing it among
    /// its blockers.
    AssignsAsUnblocked,
    /// CR 702.50a: epic on an instant or sorcery: as it resolves, "For
    /// the rest of the game, you can't cast spells," and "At the
    /// beginning of each of your upkeeps for the rest of the game, copy
    /// this spell except for its epic ability" (`GameState::epics`,
    /// `Builtin::Epic`).
    Epic,
    /// CR 702.19c: trample over planeswalkers: attacking a planeswalker,
    /// damage beyond lethal to its blockers and the planeswalker's
    /// loyalty may be assigned to that planeswalker's controller.
    TrampleOverPlaneswalkers,
    /// CR 702.16: "protection from spells that are one or more colors"
    /// (Emrakul, the Aeons Torn): from colored spells only, not from
    /// permanents or abilities.
    ProtectionFromColoredSpells,
}

/// The pool's built-in triggered abilities that aren't keywords on a
/// permanent: they're queued by the engine directly.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum Builtin {
    /// CR 702.35a: "When this card is exiled this way, its owner may cast
    /// it by paying its madness cost. If that player doesn't, they put
    /// this card into their graveyard."
    Madness,
    /// CR 702.62a: "At the beginning of your upkeep, if this card is
    /// suspended, remove a time counter from it", and as the last is
    /// removed, its owner may cast it without paying its mana cost.
    SuspendUpkeep,
    /// CR 702.88a: "At the beginning of your next upkeep, you may cast
    /// this card from exile without paying its mana cost."
    Rebound,
    /// CR 702.85a: "When you cast this spell, exile cards from the top of
    /// your library until you exile a nonland card whose mana value is
    /// less than this spell's. You may cast it without paying its mana
    /// cost. Put the exiled cards on the bottom in a random order."
    Cascade,
    /// CR 702.109a: "At the beginning of the next end step, return this
    /// permanent to its owner's hand" (a dashed permanent's delayed
    /// trigger).
    DashReturn,
    /// CR 702.78a: conspire's reflexive trigger, "When you do, copy it
    /// and you may choose a new target for the copy."
    Conspire,
    /// CR 310.12b: a Siege's "When the last defense counter is removed
    /// from this permanent, exile it, then you may cast it transformed
    /// without paying its mana cost."
    SiegeDefeated,
    /// "the controller of the permanent it becomes sacrifices it at the
    /// beginning of the next cleanup step" (Spider Climb cast any time a
    /// sorcery couldn't have been).
    CleanupSacrifice,
    /// CR 702.99a: the encoded creature's "Whenever this creature deals
    /// combat damage to a player, you may copy the encoded card and you
    /// may cast the copy without paying its mana cost."
    Cipher,
    /// CR 702.185a: "Exile this creature at the beginning of the next end
    /// step, then you may cast it from exile on a later turn." (a warped
    /// permanent's delayed trigger).
    WarpExile,
    /// CR 702.60a: "When you cast this spell, you may reveal the top N
    /// cards of your library. You may cast spells with the same name as
    /// this spell from among those cards without paying their mana costs.
    /// Put the rest on the bottom of your library."
    Ripple,
    /// CR 701.66a: earthbend's "When that land dies or is put into exile,
    /// return it to the battlefield tapped under your control." (a
    /// delayed trigger about the land).
    EarthbendReturn,
    /// CR 702.192a: paradigm's "at the beginning of each of your precombat
    /// main phases for the rest of the game, create a copy of this object
    /// in exile. You may cast the copy without paying its mana cost." (a
    /// delayed trigger that stays).
    Paradigm,
    /// CR 702.152a: "If this spell's blitz cost was paid, sacrifice the
    /// permanent this spell becomes at the beginning of the next end
    /// step."
    BlitzSacrifice,
    /// CR 702.94a: "When you reveal this card this way, you may cast it
    /// by paying [cost] rather than its mana cost."
    Miracle,
    /// CR 702.62a: "When the last time counter is removed from this card,
    /// if it's exiled, you may play it without paying its mana cost if
    /// able."
    SuspendCast,
    /// CR 702.50a: epic's "At the beginning of each of your upkeeps for
    /// the rest of the game, copy this spell except for its epic ability.
    /// If the spell has any targets, you may choose new targets for the
    /// copy." (a delayed trigger that stays).
    Epic,
}

/// Where `Effect::CastFree` without a named card takes it from.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum CastFreeFrom {
    /// "from your hand".
    #[default]
    Hand,
    /// "from your graveyard" (Bilbo, Thief in the Night).
    Graveyard,
    /// "a spell from each opponent's graveyard" (Jetsam): one from each.
    OpponentGraveyards,
    /// "from among cards you own in exile with dream counters on them"
    /// (Goliath Daydreamer): every exiled card, held to the filter.
    Exile,
}

/// The rest of `Effect::CastFree`: "you may cast target instant card from
/// your graveyard" paying its costs, "and mana of any type can be spent
/// to cast that spell" (CR 608.2g, 601.3, 609.4b).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // one per clause of the text
pub struct CastFreeMore {
    /// Its mana cost and other costs paid as usual (no "without paying its
    /// mana cost"): offered only if they can be.
    pub paid: bool,
    /// "..., and mana of any type can be spent to cast that spell".
    pub spend: SpendAs,
    /// Without a named card, where it is chosen from.
    pub from: CastFreeFrom,
    /// "If an instant or sorcery spell cast this way would be put into
    /// your graveyard, exile it instead." (Bilbo): the exile rider for an
    /// instant or sorcery card only.
    pub exile_instants: bool,
    /// "from among cards you own exiled with this creature" (Boiling Rock
    /// Rioter): only cards the caster owns.
    pub owned: bool,
    /// "If that spell would be put into a graveyard, put it on the bottom
    /// of its owner's library instead." (Kylox's Voltstrider, CR 614.1a).
    #[serde(default)]
    pub bottom: bool,
    /// "with mana value equal to ..." (In Search of Greatness): `max_mv`
    /// is the exact mana value, not a cap.
    #[serde(default)]
    pub exact_mv: bool,
}

/// What `Effect::CastAmong` pays for the spell (CR 118.9).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum AmongCost {
    /// "without paying its mana cost".
    #[default]
    Free,
    /// Its mana cost and other costs, as usual ("You may cast that card.").
    Paid,
    /// "by discarding a card rather than paying its mana cost".
    Discard,
    /// "You may play that card without paying its mana cost." (Djinn of
    /// Wishes): `Free`, and a land is played (CR 305.1: on the
    /// controller's own turn, with a land play left; timing is otherwise
    /// ignored).
    PlayFree,
}

/// Which of the copies `Effect::CastCopy` made may be cast (CR 707.12),
/// each offered in turn.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum CopyAmong {
    /// Each of them ("You may cast the copy.", "You may cast any number
    /// of the copies.").
    #[default]
    Each,
    /// "You may cast up to three of the copies ...": at most this many.
    UpTo(u8),
    /// "You may cast any number of spells with total mana value 6 or less
    /// from among the copies ...": the mana values of the copies cast add
    /// up to at most this (CR 202.3; a copy cast free has X 0, CR 107.3).
    TotalMv(u8),
    /// "Cast the copies if able without paying their mana costs."
    /// (Spelltwine): each copy that can be cast is, without asking.
    Must,
}

/// How an exiled card is cast by a built-in trigger.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ExileCast {
    /// For its madness cost; if not cast, to the graveyard.
    Madness,
    /// Without paying its mana cost.
    Free,
    /// Transformed (its back face, CR 712.11), without paying its mana
    /// cost: a defeated Siege (CR 310.12b).
    Transformed,
    /// From the hand, for its miracle cost (CR 702.94a).
    Miracle,
    /// Without paying its mana cost, the last time counter removed (CR
    /// 702.62a): cast this way, a creature spell gains haste.
    Suspend,
}

/// A set of keywords: two words, aligned as one (a `u128` would align
/// `Characteristics` to 16 bytes).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Default, Serialize, Deserialize)]
pub struct KeywordSet([u64; 2]);

impl KeywordSet {
    pub const NONE: KeywordSet = KeywordSet([0; 2]);
    /// Detain (CR 701.35a): "until your next turn, that permanent can't
    /// attack or block and its activated abilities can't be activated"
    /// (`Effect::UntilYourNextTurn` granting these).
    pub const DETAINED: KeywordSet = KeywordSet::NONE
        .with(Keyword::CantAttack)
        .with(Keyword::CantBlock)
        .with(Keyword::CantActivate);

    pub fn of(keywords: impl IntoIterator<Item = Keyword>) -> Self {
        keywords
            .into_iter()
            .fold(KeywordSet::NONE, KeywordSet::with)
    }

    /// The word and bit of a keyword.
    const fn bit(k: Keyword) -> (usize, u64) {
        ((k as usize) >> 6, 1 << ((k as u64) & 63))
    }

    #[must_use]
    pub const fn with(self, k: Keyword) -> Self {
        let (w, b) = Self::bit(k);
        let mut out = self.0;
        out[w] |= b;
        KeywordSet(out)
    }

    #[must_use]
    pub const fn union(self, other: KeywordSet) -> Self {
        KeywordSet([self.0[0] | other.0[0], self.0[1] | other.0[1]])
    }

    #[must_use]
    pub const fn difference(self, other: KeywordSet) -> Self {
        KeywordSet([self.0[0] & !other.0[0], self.0[1] & !other.0[1]])
    }

    pub const fn contains(self, k: Keyword) -> bool {
        let (w, b) = Self::bit(k);
        self.0[w] & b != 0
    }

    pub const fn intersects(self, other: KeywordSet) -> bool {
        self.0[0] & other.0[0] != 0 || self.0[1] & other.0[1] != 0
    }

    /// The five landwalk keywords (CR 702.14).
    pub const LANDWALK: KeywordSet = KeywordSet::NONE
        .with(Keyword::Plainswalk)
        .with(Keyword::Islandwalk)
        .with(Keyword::Swampwalk)
        .with(Keyword::Mountainwalk)
        .with(Keyword::Forestwalk);

    /// Evasion keywords `can_block` checks beyond flying and landwalk.
    pub const EVASION: KeywordSet = KeywordSet::NONE
        .with(Keyword::Fear)
        .with(Keyword::Intimidate)
        .with(Keyword::Shadow)
        .with(Keyword::Horsemanship)
        .with(Keyword::Skulk);

    /// Keywords that stand for triggered abilities.
    pub const TRIGGERED: KeywordSet = KeywordSet::NONE
        .with(Keyword::Prowess)
        .with(Keyword::Exalted)
        .with(Keyword::Persist)
        .with(Keyword::Undying)
        .with(Keyword::Flanking)
        .with(Keyword::Evoke)
        .with(Keyword::Exploit)
        .with(Keyword::Decayed);

    /// The five protection-from-a-color keywords (CR 702.16).
    pub const PROTECTION: KeywordSet = KeywordSet::NONE
        .with(Keyword::ProtectionFromWhite)
        .with(Keyword::ProtectionFromBlue)
        .with(Keyword::ProtectionFromBlack)
        .with(Keyword::ProtectionFromRed)
        .with(Keyword::ProtectionFromGreen)
        .with(Keyword::ProtectionFromFilter)
        .with(Keyword::ProtectionFromColoredSpells);

    pub const fn contains_all(self, other: KeywordSet) -> bool {
        self.0[0] & other.0[0] == other.0[0] && self.0[1] & other.0[1] == other.0[1]
    }

    pub const fn is_empty(self) -> bool {
        self.0[0] == 0 && self.0[1] == 0
    }

    /// The keywords in the set, in `Keyword::ALL` order. Walks the set
    /// bits only: trigger detection asks this of every watching permanent
    /// on every event, and testing all of `ALL` was 8% of an effect-heavy
    /// game.
    pub fn iter(self) -> impl Iterator<Item = Keyword> {
        // Each keyword's position in `ALL` (which is not declaration
        // order); `u8::MAX` for none.
        const RANK: [u8; 128] = {
            assert!(Keyword::ALL.len() < u8::MAX as usize);
            let mut r = [u8::MAX; 128];
            let mut i: u8 = 0;
            while (i as usize) < Keyword::ALL.len() {
                r[Keyword::ALL[i as usize] as usize] = i;
                i += 1;
            }
            r
        };
        // The set re-indexed by position in `ALL`: lowest bit first is
        // then `ALL` order.
        let mut ranks = [0u64; 2];
        for (w, word) in self.0.iter().enumerate() {
            let mut word = *word;
            while word != 0 {
                let r = RANK[w * 64 + word.trailing_zeros() as usize];
                word &= word - 1;
                if r != u8::MAX {
                    ranks[usize::from(r >> 6)] |= 1 << (r & 63);
                }
            }
        }
        std::iter::from_fn(move || {
            let w = ranks.iter().position(|w| *w != 0)?;
            let r = w * 64 + ranks[w].trailing_zeros() as usize;
            ranks[w] &= ranks[w] - 1;
            Some(Keyword::ALL[r])
        })
    }
}

impl Keyword {
    pub const ALL: [Keyword; 89] = [
        Keyword::Deathtouch,
        Keyword::Defender,
        Keyword::DoubleStrike,
        Keyword::FirstStrike,
        Keyword::Flash,
        Keyword::Flying,
        Keyword::Haste,
        Keyword::Hexproof,
        Keyword::Indestructible,
        Keyword::Lifelink,
        Keyword::Menace,
        Keyword::Prowess,
        Keyword::Reach,
        Keyword::Trample,
        Keyword::Vigilance,
        Keyword::CantAttack,
        Keyword::CantBlock,
        Keyword::MustAttack,
        Keyword::Unblockable,
        Keyword::Plainswalk,
        Keyword::Islandwalk,
        Keyword::Swampwalk,
        Keyword::Mountainwalk,
        Keyword::Forestwalk,
        Keyword::ProtectionFromWhite,
        Keyword::ProtectionFromBlue,
        Keyword::ProtectionFromBlack,
        Keyword::ProtectionFromRed,
        Keyword::ProtectionFromGreen,
        Keyword::Devoid,
        Keyword::Changeling,
        Keyword::Shroud,
        Keyword::Fear,
        Keyword::Intimidate,
        Keyword::Shadow,
        Keyword::Horsemanship,
        Keyword::Skulk,
        Keyword::Wither,
        Keyword::Infect,
        Keyword::Exalted,
        Keyword::Persist,
        Keyword::Undying,
        Keyword::ProtectionFromFilter,
        Keyword::CantAttackAlone,
        Keyword::CantBlockAlone,
        Keyword::Flanking,
        Keyword::DoesntUntap,
        Keyword::Convoke,
        Keyword::Improvise,
        Keyword::Evoke,
        Keyword::Cascade,
        Keyword::Rebound,
        Keyword::Exploit,
        Keyword::Delve,
        Keyword::MustBlock,
        Keyword::MustBeBlocked,
        Keyword::Lure,
        Keyword::BlockAdditional,
        Keyword::BlockAny,
        Keyword::AttackDespiteDefender,
        Keyword::CantActivate,
        Keyword::CantActivateNonMana,
        Keyword::CantBecomeUntapped,
        Keyword::CantHaveCounters,
        Keyword::Banding,
        Keyword::CantCrew,
        Keyword::Decayed,
        Keyword::Phasing,
        Keyword::Cipher,
        Keyword::HexproofFromFilter,
        Keyword::Paradigm,
        Keyword::SplitSecond,
        Keyword::UntapsDuringOthers,
        Keyword::AssignsToughness,
        Keyword::Aftermath,
        Keyword::Fuse,
        Keyword::CantTransform,
        Keyword::LandwalkFilter,
        Keyword::MayNotUntap,
        Keyword::CantBeEquipped,
        Keyword::AssignsNegativePower,
        Keyword::StationsToughness,
        Keyword::CantBeSuspected,
        Keyword::CantBeAttacked,
        Keyword::CantBeBeamedUp,
        Keyword::AssignsAsUnblocked,
        Keyword::Epic,
        Keyword::TrampleOverPlaneswalkers,
        Keyword::ProtectionFromColoredSpells,
    ];

    /// The keyword as Oracle prints it.
    #[allow(clippy::too_many_lines)] // one arm per keyword
    pub const fn name(self) -> &'static str {
        match self {
            Keyword::Deathtouch => "deathtouch",
            Keyword::Defender => "defender",
            Keyword::DoubleStrike => "double strike",
            Keyword::FirstStrike => "first strike",
            Keyword::Flash => "flash",
            Keyword::Flying => "flying",
            Keyword::Haste => "haste",
            Keyword::Hexproof => "hexproof",
            Keyword::Indestructible => "indestructible",
            Keyword::Lifelink => "lifelink",
            Keyword::Menace => "menace",
            Keyword::Prowess => "prowess",
            Keyword::Reach => "reach",
            Keyword::Trample => "trample",
            Keyword::Vigilance => "vigilance",
            Keyword::CantAttack => "can't attack",
            Keyword::CantBlock => "can't block",
            Keyword::MustAttack => "attacks each combat if able",
            Keyword::Unblockable => "can't be blocked",
            Keyword::Plainswalk => "plainswalk",
            Keyword::Islandwalk => "islandwalk",
            Keyword::Swampwalk => "swampwalk",
            Keyword::Mountainwalk => "mountainwalk",
            Keyword::Forestwalk => "forestwalk",
            Keyword::ProtectionFromWhite => "protection from white",
            Keyword::ProtectionFromBlue => "protection from blue",
            Keyword::ProtectionFromBlack => "protection from black",
            Keyword::ProtectionFromRed => "protection from red",
            Keyword::ProtectionFromGreen => "protection from green",
            Keyword::Devoid => "devoid",
            Keyword::Changeling => "changeling",
            Keyword::Shroud => "shroud",
            Keyword::Fear => "fear",
            Keyword::Intimidate => "intimidate",
            Keyword::Shadow => "shadow",
            Keyword::Horsemanship => "horsemanship",
            Keyword::Skulk => "skulk",
            Keyword::Wither => "wither",
            Keyword::Infect => "infect",
            Keyword::Exalted => "exalted",
            Keyword::Persist => "persist",
            Keyword::Undying => "undying",
            Keyword::ProtectionFromFilter => "protection",
            Keyword::LandwalkFilter => "landwalk",
            Keyword::CantAttackAlone => "can't attack alone",
            Keyword::CantBlockAlone => "can't block alone",
            Keyword::Flanking => "flanking",
            Keyword::DoesntUntap => "doesn't untap during its controller's untap step",
            Keyword::CantBecomeUntapped => "can't become untapped",
            Keyword::CantHaveCounters => "can't have counters put on it",
            Keyword::Banding => "banding",
            Keyword::Decayed => "decayed",
            Keyword::Phasing => "phasing",
            Keyword::Cipher => "cipher",
            Keyword::HexproofFromFilter => "hexproof from",
            Keyword::Paradigm => "paradigm",
            Keyword::Epic => "epic",
            Keyword::TrampleOverPlaneswalkers => "trample over planeswalkers",
            Keyword::ProtectionFromColoredSpells => {
                "protection from spells that are one or more colors"
            }
            Keyword::SplitSecond => "split second",
            Keyword::Aftermath => "aftermath",
            Keyword::Fuse => "fuse",
            Keyword::CantTransform => "can't transform",
            Keyword::Convoke => "convoke",
            Keyword::Improvise => "improvise",
            Keyword::Evoke => "evoke",
            Keyword::Cascade => "cascade",
            Keyword::Rebound => "rebound",
            Keyword::Exploit => "exploit",
            Keyword::Delve => "delve",
            Keyword::MustBlock => "blocks each combat if able",
            Keyword::MustBeBlocked => "must be blocked if able",
            Keyword::Lure => "lure",
            Keyword::BlockAdditional => "can block an additional creature each combat",
            Keyword::BlockAny => "can block any number of creatures",
            Keyword::AttackDespiteDefender => "can attack as though it didn't have defender",
            Keyword::CantActivate => "its activated abilities can't be activated",
            Keyword::CantActivateNonMana => {
                "its activated abilities can't be activated unless they're mana abilities"
            }
            Keyword::CantCrew => "can't crew Vehicles",
            Keyword::UntapsDuringOthers => "untaps during each other player's untap step",
            Keyword::MayNotUntap => "may choose not to untap",
            Keyword::CantBeEquipped => "can't be equipped",
            Keyword::CantBeSuspected => "can't become suspected",
            Keyword::CantBeAttacked => "can't be attacked",
            Keyword::CantBeBeamedUp => "can't be beamed up",
            Keyword::AssignsAsUnblocked => "may assign combat damage as though it weren't blocked",
            Keyword::AssignsToughness => {
                "assigns combat damage equal to its toughness rather than its power"
            }
            Keyword::AssignsNegativePower => {
                "assigns combat damage as though its power were positive"
            }
            Keyword::StationsToughness => {
                "stations permanents using its toughness rather than its power"
            }
        }
    }

    /// The color a protection keyword protects from (CR 702.16).
    pub const fn protection(self) -> Option<Color> {
        match self {
            Keyword::ProtectionFromWhite => Some(Color::White),
            Keyword::ProtectionFromBlue => Some(Color::Blue),
            Keyword::ProtectionFromBlack => Some(Color::Black),
            Keyword::ProtectionFromRed => Some(Color::Red),
            Keyword::ProtectionFromGreen => Some(Color::Green),
            _ => None,
        }
    }

    /// The protection keyword for a color.
    pub const fn protection_from(c: Color) -> Keyword {
        match c {
            Color::White => Keyword::ProtectionFromWhite,
            Color::Blue => Keyword::ProtectionFromBlue,
            Color::Black => Keyword::ProtectionFromBlack,
            Color::Red => Keyword::ProtectionFromRed,
            Color::Green => Keyword::ProtectionFromGreen,
        }
    }

    /// The basic land type a landwalk keyword looks for (CR 702.14).
    pub const fn landwalk(self) -> Option<Color> {
        match self {
            Keyword::Plainswalk => Some(Color::White),
            Keyword::Islandwalk => Some(Color::Blue),
            Keyword::Swampwalk => Some(Color::Black),
            Keyword::Mountainwalk => Some(Color::Red),
            Keyword::Forestwalk => Some(Color::Green),
            _ => None,
        }
    }

    /// The landwalk keyword for a basic land type.
    pub const fn landwalk_for(c: Color) -> Keyword {
        match c {
            Color::White => Keyword::Plainswalk,
            Color::Blue => Keyword::Islandwalk,
            Color::Black => Keyword::Swampwalk,
            Color::Red => Keyword::Mountainwalk,
            Color::Green => Keyword::Forestwalk,
        }
    }
}

impl fmt::Debug for KeywordSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// A name an effect gives an object ("... named Legitimate Businessperson",
/// CR 201.1): interned in the pool (`CardPool::name_id`), since it is no
/// card's. Kept to two bytes so `Characteristics` stays small.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct NameId(pub std::num::NonZeroU16);

/// An interned subtype (creature type, land type, ...). The five basic land
/// types are interned first, in WUBRG order, so `Subtype::basic(color)` is
/// constant.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct Subtype(pub u16);

impl Subtype {
    pub const fn basic(c: Color) -> Subtype {
        Subtype(c as u16)
    }

    /// Interned in `NONCREATURE_SUBTYPES` order after the basic types.
    pub const EQUIPMENT: Subtype = Subtype(5 + 18);
    pub const FORTIFICATION: Subtype = Subtype(5 + 20);
    pub const AURA: Subtype = Subtype(5 + 30);
    pub const ROLE: Subtype = Subtype(5 + 36);
    pub const ARCANE: Subtype = Subtype(5 + 43);
    pub const TREASURE: Subtype = Subtype(5 + 27);
    pub const CAVE: Subtype = Subtype(5);
    pub const VEHICLE: Subtype = Subtype(5 + 28);
    pub const SPACECRAFT: Subtype = Subtype(5 + 29);
    pub const ROOM: Subtype = Subtype(5 + 37);
    pub const CASE: Subtype = Subtype(5 + 33);
    pub const SAGA: Subtype = Subtype(5 + 39);
    pub const SIEGE: Subtype = Subtype(5 + 47);
    pub const GATE: Subtype = Subtype(5 + 3);
    /// Not interned: "is every creature type" (layer 4), held among an
    /// object's subtypes in place of its creature types; `has_subtype`
    /// treats it as each of them, like changeling (CR 702.73a) but as a
    /// type-changing effect, not an ability.
    pub const ALL_CREATURE_TYPES: Subtype = Subtype(u16::MAX);

    /// The color a basic land type produces (CR 305.6), if this is one.
    pub fn basic_color(self) -> Option<Color> {
        Color::ALL.get(self.0 as usize).copied()
    }

    /// Whether this is a creature type (CR 205.3m), for changeling. The
    /// pool interns the basic land types and then `NONCREATURE_SUBTYPES`
    /// first, so every later index is a creature type (planeswalker types
    /// are counted as creature types; no filter tells them apart).
    pub const fn is_creature_type(self) -> bool {
        self.0 as usize >= 5 + NONCREATURE_SUBTYPES.len()
    }

    /// Whether this is a land type (CR 205.3i): the basic land types and
    /// the land types interned first among `NONCREATURE_SUBTYPES` (Cave to
    /// Planet).
    pub const fn is_land_type(self) -> bool {
        (self.0 as usize) < 5 + 13
    }
}

/// Land, artifact, enchantment, spell, and battle subtypes (CR 205.3g–k),
/// other than the basic land types: interned right after them.
pub const NONCREATURE_SUBTYPES: [&str; 52] = [
    "Cave",
    "Cloud",
    "Desert",
    "Gate",
    "Lair",
    "Locus",
    "Mine",
    "Power-Plant",
    "Sphere",
    "Tower",
    "Town",
    "Urza's",
    "Planet",
    "Attraction",
    "Blood",
    "Bobblehead",
    "Clue",
    "Contraption",
    "Equipment",
    "Food",
    "Fortification",
    "Gold",
    "Incubator",
    "Junk",
    "Lander",
    "Map",
    "Powerstone",
    "Treasure",
    "Vehicle",
    "Spacecraft",
    "Aura",
    "Background",
    "Cartouche",
    "Case",
    "Class",
    "Curse",
    "Role",
    "Room",
    "Rune",
    "Saga",
    "Shard",
    "Shrine",
    "Adventure",
    "Arcane",
    "Lesson",
    "Trap",
    "Omen",
    "Siege",
    "Infinity",
    "Stone",
    "Mutagen",
    "Chorus",
];

/// A small fixed-capacity list of `Copy` items. `Characteristics` is copied
/// on every rules query, so its lists must be plain data, not heap vectors.
/// Items beyond the capacity are dropped (with a debug assertion); the DSL
/// gate rejects cards that would need more.
#[derive(Copy, Clone, Eq, PartialEq, Hash)]
pub struct FixedVec<T: Copy + Default, const N: usize> {
    len: u8,
    items: [T; N],
}

impl<T: Copy + Default, const N: usize> Default for FixedVec<T, N> {
    fn default() -> Self {
        FixedVec {
            len: 0,
            items: [T::default(); N],
        }
    }
}

impl<T: Copy + Default + PartialEq, const N: usize> FixedVec<T, N> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_slice(items: &[T]) -> Self {
        let mut v = Self::new();
        for i in items {
            v.push(*i);
        }
        v
    }

    pub fn push(&mut self, item: T) {
        let i = usize::from(self.len);
        if i < N {
            self.items[i] = item;
            self.len += 1;
        } else {
            debug_assert!(false, "FixedVec capacity {N} exceeded");
        }
    }

    /// Whether another `push` would be dropped.
    pub fn is_full(&self) -> bool {
        usize::from(self.len) >= N
    }

    pub fn as_slice(&self) -> &[T] {
        &self.items[..usize::from(self.len)]
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.as_slice().iter()
    }

    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn contains(&self, item: &T) -> bool {
        self.as_slice().contains(item)
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        let mut out = Self::new();
        for i in self.as_slice() {
            if keep(i) {
                out.push(*i);
            }
        }
        *self = out;
    }
}

impl<T: Copy + Default + PartialEq, const N: usize> FromIterator<T> for FixedVec<T, N> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut v = Self::new();
        for i in iter {
            v.push(i);
        }
        v
    }
}

impl<T: Copy + Default + fmt::Debug, const N: usize> fmt::Debug for FixedVec<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(&self.items[..usize::from(self.len)])
            .finish()
    }
}

impl<T: Copy + Default + Serialize, const N: usize> Serialize for FixedVec<T, N> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.items[..usize::from(self.len)].serialize(serializer)
    }
}

impl<'de, T: Copy + Default + PartialEq + Deserialize<'de>, const N: usize> Deserialize<'de>
    for FixedVec<T, N>
{
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let items: Vec<T> = Vec::deserialize(deserializer)?;
        if items.len() > N {
            return Err(serde::de::Error::custom(format!(
                "list of {} exceeds capacity {N}",
                items.len()
            )));
        }
        Ok(FixedVec::from_slice(&items))
    }
}

impl<'a, T: Copy + Default, const N: usize> IntoIterator for &'a FixedVec<T, N> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.items[..usize::from(self.len)].iter()
    }
}

pub type SubtypeSet = FixedVec<Subtype, 6>;

/// Inline capacity of an `AbilitySet`.
const ABILITY_INLINE: usize = 8;
/// `AbilityId`s from here up are not abilities: the last inline slot of
/// a spilled `AbilitySet` holds `SPILL_BASE + i`, the index of an
/// interned list of the abilities beyond the first seven.
const SPILL_BASE: u32 = 0xF000_0000;

/// Interned overflow lists of `AbilitySet`s with more than eight
/// abilities (a merged permanent, a card printing nine or more, a
/// permanent with many granted abilities). Interned so that two sets with
/// the same abilities compare and hash equal; leaked, since the number of
/// distinct overflow lists a process meets is small.
#[derive(Default)]
struct AbilitySpill {
    lists: Vec<&'static [AbilityId]>,
    index: HashMap<&'static [AbilityId], u32>,
}

static ABILITY_SPILL: std::sync::LazyLock<std::sync::Mutex<AbilitySpill>> =
    std::sync::LazyLock::new(Default::default);

fn spill_list(i: u32) -> &'static [AbilityId] {
    let v = ABILITY_SPILL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    v.lists[(i - SPILL_BASE) as usize]
}

fn spill_intern(items: &[AbilityId]) -> AbilityId {
    let mut v = ABILITY_SPILL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(i) = v.index.get(items) {
        return AbilityId(SPILL_BASE + *i);
    }
    let list: &'static [AbilityId] = Box::leak(items.to_vec().into_boxed_slice());
    let i = u32::try_from(v.lists.len()).expect("spill index");
    assert!(i < u32::MAX - SPILL_BASE, "too many spilled ability lists");
    v.lists.push(list);
    v.index.insert(list, i);
    AbilityId(SPILL_BASE + i)
}

/// The abilities of an object's characteristics: eight inline (copied
/// with `Characteristics` on every rules query), more spilled to an
/// interned list (the last inline slot then names it). Reading a set of
/// eight or fewer never touches the spill.
/// An `AbilitySet`'s abilities: the inline ones, then the spilled ones.
pub type AbilityIter<'a> =
    std::iter::Chain<std::slice::Iter<'a, AbilityId>, std::slice::Iter<'a, AbilityId>>;

#[derive(Copy, Clone, Eq, PartialEq, Hash, Default)]
pub struct AbilitySet(FixedVec<AbilityId, ABILITY_INLINE>);

impl AbilitySet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_slice(items: &[AbilityId]) -> Self {
        items.iter().copied().collect()
    }

    /// The inline abilities and the spilled ones.
    #[inline]
    fn parts(&self) -> (&[AbilityId], &'static [AbilityId]) {
        let s = self.0.as_slice();
        match s.last() {
            Some(l) if l.0 >= SPILL_BASE => (&s[..s.len() - 1], spill_list(l.0)),
            _ => (s, &[]),
        }
    }

    pub fn push(&mut self, item: AbilityId) {
        if !self.0.is_full() {
            self.0.push(item);
            return;
        }
        let (inline, spill) = self.parts();
        let mut rest: Vec<AbilityId> = if spill.is_empty() {
            // The eighth inline ability moves to the spill.
            vec![inline[ABILITY_INLINE - 1]]
        } else {
            spill.to_vec()
        };
        rest.push(item);
        let head = FixedVec::from_slice(&inline[..ABILITY_INLINE - 1]);
        self.0 = head;
        self.0.push(spill_intern(&rest));
    }

    /// Never: a full inline list spills.
    pub fn is_full(&self) -> bool {
        false
    }

    pub fn iter(&self) -> AbilityIter<'_> {
        let (a, b): (&[AbilityId], &[AbilityId]) = self.parts();
        a.iter().chain(b.iter())
    }

    pub fn len(&self) -> usize {
        let (a, b) = self.parts();
        a.len() + b.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, item: &AbilityId) -> bool {
        self.iter().any(|a| a == item)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&AbilityId) -> bool) {
        if self.parts().1.is_empty() {
            self.0.retain(keep);
            return;
        }
        *self = self.iter().filter(|a| keep(a)).copied().collect();
    }

    pub fn to_vec(&self) -> Vec<AbilityId> {
        self.iter().copied().collect()
    }
}

impl FromIterator<AbilityId> for AbilitySet {
    fn from_iter<I: IntoIterator<Item = AbilityId>>(iter: I) -> Self {
        let mut v = Self::new();
        for i in iter {
            v.push(i);
        }
        v
    }
}

impl<'a> IntoIterator for &'a AbilitySet {
    type Item = &'a AbilityId;
    type IntoIter = AbilityIter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl fmt::Debug for AbilitySet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl Serialize for AbilitySet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_vec().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AbilitySet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let items: Vec<AbilityId> = Vec::deserialize(deserializer)?;
        Ok(AbilitySet::from_slice(&items))
    }
}

/// Reference to an ability definition in the pool.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct AbilityId(pub u32);

/// CR 613 layers.
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Serialize, Deserialize)]
pub enum Layer {
    L1Copy,
    L2Control,
    L3Text,
    L4Type,
    L5Color,
    L6Ability,
    L7aCda,
    L7bSetPt,
    L7cModifyPt,
    L7dSwitchPt,
}

impl Layer {
    /// This layer's bit in a set of layers (`CardPool::static_layers`).
    #[must_use]
    pub const fn bit(self) -> u16 {
        1 << self as u16
    }

    pub const ALL: [Layer; 10] = [
        Layer::L1Copy,
        Layer::L2Control,
        Layer::L3Text,
        Layer::L4Type,
        Layer::L5Color,
        Layer::L6Ability,
        Layer::L7aCda,
        Layer::L7bSetPt,
        Layer::L7cModifyPt,
        Layer::L7dSwitchPt,
    ];
}

/// Whose objects a filter matches, relative to the effect's controller.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Who {
    Any,
    You,
    Opponents,
}

/// How a filter relates to the effect's own source.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Relation {
    /// The source may match like any other object.
    #[default]
    Any,
    /// Excludes the source ("each other ...").
    Other,
    /// Only the source itself ("~", "this creature").
    This,
}

/// "with mana cost {0} or {1}" (`StatusQuals::mana_cost_generic`): `cost`
/// is a single generic symbol of the range's.
pub fn generic_cost_fits(f: &ObjFilter, cost: &crate::mana::ManaCost) -> bool {
    !f.status.mana_cost_generic
        || match (cost.symbols(), f.status.mana_value_range) {
            ([crate::mana::ManaSymbol::Generic(g)], Some((lo, hi))) => *g == lo || *g == hi,
            _ => false,
        }
}

/// Which battlefield objects a static ability's effect applies to
/// (CR 611.3: re-evaluated as the layers are applied).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize, Default)]
#[allow(clippy::struct_excessive_bools)] // independent conditions
pub struct ObjFilter {
    pub who: Option<Who>,
    /// Must have every one of these types.
    pub types: TypeSet,
    /// Must have none of these types.
    pub not_types: TypeSet,
    pub supertypes: SupertypeSet,
    pub not_supertypes: SupertypeSet,
    /// Must share a color with this set.
    pub colors: Option<ColorSet>,
    /// Must share no color with this set ("nonblack").
    pub not_colors: ColorSet,
    /// Must have every one of these keywords ("creature with flying").
    pub keywords: KeywordSet,
    /// Must have none of these keywords ("creature without flying").
    pub not_keywords: KeywordSet,
    /// Must have every one of these subtypes ("Goblin").
    pub subtypes: SubtypeSet,
    /// Must have none of these subtypes ("non-Aura").
    pub not_subtypes: SubtypeSet,
    /// Whether the source itself is excluded or required.
    pub relation: Relation,
    /// Only the object the source is attached to ("enchanted creature").
    pub enchanted: bool,
    /// Only the source and the creature it's paired with, while paired
    /// (soulbond, CR 702.95b: "both creatures", "each of those
    /// creatures").
    #[serde(default)]
    pub paired: bool,
    /// Only objects with no abilities.
    pub no_abilities: bool,
    /// Must have at least one of these types ("artifact or enchantment").
    pub any_types: TypeSet,
    /// "with power 2 or less" and the like.
    pub power: Option<(Cmp, i16)>,
    pub toughness: Option<(Cmp, i16)>,
    pub mana_value: Option<(Cmp, u8)>,
    /// "multicolored", "monocolored", "colorless".
    pub color_count: Option<ColorCount>,
    /// Game-state conditions `matches` leaves to the caller
    /// (`GameState::status_ok`): tapped or untapped, attacking, blocking.
    pub tapped: Option<bool>,
    pub attacking: bool,
    pub blocking: bool,
    /// "that was dealt damage this turn" (damage is marked until the
    /// cleanup step, CR 514.2).
    pub damaged: bool,
    /// More game-state qualifiers ("blocked", "enchanted", "that entered
    /// this turn", "with mana value X"), judged by `GameState::status_ok`.
    pub status: StatusQuals,
    /// An alternative: matches this filter or that one ("creature or
    /// Vehicle", "attacking or blocking creature").
    pub or: Option<Box<ObjFilter>>,
    /// A spell "that targets ..." (judged with the spell's targets, where a
    /// spell is targeted).
    pub targeting: Option<Box<SpellTargets>>,
    /// "of the chosen color", "of the chosen type", "of that type": of the
    /// color or type chosen as the source entered (CR 607.2a) or as the
    /// effect resolves (CR 608.2d). A placeholder the engine fills in
    /// (`with_chosen`) where the choice is known; unfilled, nothing
    /// matches.
    pub chosen: bool,
    /// "named ~", "not named ~", "with the same name as that creature",
    /// "that shares a color with it": a relation to the source or a target.
    /// A placeholder the engine fills in (`with_same`) where the object is
    /// known; unfilled, nothing matches.
    pub same: Option<Same>,
    /// "named ~" filled in: the object must (or, with `false`, must not)
    /// have this definition's name. The pool holds one definition per card
    /// name (CR 201.2), so the definition stands for the name; tokens of
    /// different definitions that share a name are not recognized as such.
    pub named: Option<(CardRef, bool)>,
    /// "attached to it" (CR 301.5, 303.4): the object must be attached to
    /// this. Judged where the source and targets are known (a count, a
    /// group of an effect); elsewhere it doesn't restrict.
    pub attached_to: Option<AttachedTo>,
    /// "blocking this creature", "it's blocking", "blocking or blocked by
    /// this creature" (CR 509.1g): a combat relation to the source. Judged
    /// where the source is known (a group of an effect, a target);
    /// elsewhere, or once the source has left the battlefield (its last
    /// known information, CR 113.7a), it doesn't restrict.
    pub combat_with: Option<CombatWith>,
    /// "target creature that player controls", "target card from that
    /// player's graveyard": a target controlled (in a graveyard, owned) by
    /// the triggering player or by an earlier target's controller.
    /// Judged with the stack object's targets (`GameState::that_player_ok`);
    /// elsewhere it doesn't restrict.
    pub that_player: Option<ThatPlayer>,
    /// "target creature other than enchanted creature": not what the source
    /// is attached to. Judged for targets of an ability of the source.
    pub not_attached: bool,
    /// "an artifact other than Dire Blunderbuss" in a quoted ability an
    /// Equipment grants: not that ability's granter (`Recipient::Granter`).
    /// Judged where a resolving ability chooses permanents
    /// (`Effect::ChooseAct`).
    #[serde(default)]
    pub not_granter: bool,
    /// "creatures enchanted player controls" (CR 303.4): controlled by the
    /// player the source, a Curse, is attached to. A placeholder the engine
    /// fills in (`with_enchanted_player`) where the source is known: a
    /// static ability's affected objects, a trigger's filter, an effect's
    /// group; unfilled, nothing matches.
    #[serde(default)]
    pub enchanted_player: bool,
    /// Controlled by this player: `enchanted_player` filled in.
    #[serde(default)]
    pub controlled_by: Option<crate::ids::PlayerId>,
    /// "that doesn't have the same name as a token you control", "... as
    /// another permanent you control" (CR 201.2): no other permanent its
    /// controller controls matching this filter has its name. Judged by
    /// `GameState::status_ok`; a face-down permanent has no name (CR
    /// 708.2), so it shares none.
    #[serde(default)]
    pub name_unlike: Option<Box<ObjFilter>>,
    /// "a legendary card with the same name as a legendary permanent you
    /// control" (Key to the Side-Door; CR 201.2): some permanent its
    /// controller (a card's owner) controls matching this filter has its
    /// name. Judged by `GameState::status_ok`.
    #[serde(default)]
    pub name_like: Option<Box<ObjFilter>>,
    /// "The chosen creature gets +3/+3 and has flying." (Tyrannical
    /// Pitlord): only the permanent the source chose as it entered
    /// (`GameState::chosen_links`), while both are on the battlefield.
    /// Only a static ability's affected objects (the compiler allows it
    /// nowhere else).
    #[serde(default)]
    pub chosen_linked: bool,
}

/// The player a filter's `that_player` means.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ThatPlayer {
    /// The triggering player ("Whenever this creature deals combat damage
    /// to a player, ... target creature that player controls").
    Triggering,
    /// The controller of the `n`th target ("Target creature an opponent
    /// controls deals damage ... to another target creature that player
    /// controls").
    ControllerOf(u8),
    /// The `n`th target, a player ("Creatures target player controls get
    /// -2/-2", "for each creature target opponent controls"). Judged for an
    /// effect's groups and counts; nothing matches if that target is
    /// illegal as the effect happens (CR 608.2b).
    Target(u8),
    /// The `n`th target if it's a player, else its controller ("deals 1
    /// damage to each creature that player or that planeswalker's
    /// controller controls"); `planeswalker` is only the wording. Judged
    /// for groups and counts like `Target`.
    TargetOrController { n: u8, planeswalker: bool },
    /// Every player the effect targets ("Choose any number of target
    /// players. Investigate X times, where X is the total number of
    /// creatures those players control.", Officious Interrogation): judged
    /// for an effect's counts, each legal player target.
    Targets,
    /// The player a per-player effect is acting on ("Each player loses 1
    /// life for each creature they control", "each player sacrifices half
    /// the creatures they control"; `ThisWayLog::acting`). Judged for an
    /// effect's counts; nothing matches outside such an effect.
    Acting,
    /// The player the source chose as it entered (`Chosen::Player`: "for
    /// each creature that player controls", Canker Abomination). Judged
    /// for an effect's groups and counts.
    Chosen,
}

/// How an object a filter matches must be in combat with the source.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum CombatWith {
    /// It is blocking the source.
    Blocking,
    /// The source is blocking it.
    BlockedBy,
    /// Either.
    BlockingOrBlockedBy,
    /// "creature that crewed it this turn" (CR 702.122): it was tapped to
    /// pay the source's crew cost this turn (`GameState::crewed`), judged
    /// even once the source has left the battlefield.
    Crewed,
    /// "creature that saddled it this turn" (CR 702.171): the same for a
    /// saddle cost.
    Saddled,
    /// "a Vehicle crewed by this creature this turn" (CR 702.122): the
    /// source was tapped to pay its crew cost this turn (Balthier and
    /// Fran).
    CrewedBy,
}

/// Game-state qualifiers of a filter beyond tapped, attacking, blocking,
/// and damage marked (`ObjFilter::status`); all are judged by
/// `GameState::status_ok`, so a filter without them costs nothing more.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent qualifiers
pub struct StatusQuals {
    /// "blocked creature" (`true`) or "unblocked creature" (`false`): an
    /// attacking creature once blockers are declared (CR 509.1h); before
    /// then it is neither.
    pub blocked: Option<bool>,
    /// "enchanted permanent" (`true`, CR 303.4: an Aura is attached to
    /// it) or "that isn't enchanted" (`false`).
    pub enchanted: Option<bool>,
    /// "equipped creature" (CR 301.5: an Equipment attached to it).
    pub equipped: bool,
    /// "that entered this turn": its timestamp, the time it entered (CR
    /// 613.7e), is from this turn.
    pub entered_this_turn: bool,
    /// "that dealt damage this turn": it was the source of damage dealt
    /// this turn (CR 120.1).
    pub dealt_damage: bool,
    /// "that blocked this turn": it was declared as a blocker this turn
    /// (CR 509.1).
    pub blocked_this_turn: bool,
    /// "that attacked this turn": it was declared as an attacker this turn
    /// (CR 508.1).
    #[serde(default)]
    pub attacked_this_turn: bool,
    /// "dealt damage by this creature this turn": the source dealt damage
    /// to it this turn (`GameState::damaged_by_this_turn`). Judged only by
    /// dies triggers ("Whenever a creature dealt damage by this creature
    /// this turn dies", looking back, CR 603.10a).
    pub damaged_by_source: bool,
    /// "dealt damage by enchanted creature this turn" (Kumano's
    /// Blessing): the permanent the source is attached to dealt damage to
    /// it this turn. Judged only by replacement effects.
    #[serde(default)]
    pub damaged_by_attached: bool,
    /// "with mana value X": `ObjFilter::mana_value`'s number is the X of
    /// the spell (CR 107.3, 601.2b: X is announced before targets are
    /// chosen), filled in by the engine where X is known; elsewhere the
    /// mana value doesn't restrict.
    pub mana_value_x: bool,
    /// Converge (CR 702.119): "with mana value less than or equal to the
    /// number of colors of mana spent to cast this spell" (and power
    /// likewise): `ObjFilter::mana_value`'s and `power`'s numbers are the
    /// colors spent to cast the source, filled in by the engine where the
    /// source is known; elsewhere they don't restrict.
    pub spent_colors: bool,
    /// "token" (`true`, CR 111.1) or "nontoken" (`false`).
    pub token: Option<bool>,
    /// "with a +1/+1 counter on it", "with a counter on it" (CR 122.1):
    /// at least one counter of the kind, or of any kind.
    pub counter: Option<CounterQual>,
    /// "modified creature" (CR 700.9): it has a counter, is equipped, or
    /// is enchanted by an Aura its controller controls.
    pub modified: bool,
    /// "with toxic", "if that creature has toxic" (CR 702.164): one of its
    /// abilities is toxic N, printed or granted.
    pub toxic: bool,
    /// "Aura attached to a creature", "Aura attached to a land": what it
    /// is attached to (CR 303.4) is of that kind.
    pub on: Option<OnHost>,
    /// "face-down creature" (CR 708.2): a face-down permanent.
    pub face_down: bool,
    /// "face-up nontoken creatures" (Whisperwood Elemental): not a
    /// face-down permanent (CR 708.2).
    #[serde(default)]
    pub face_up: bool,
    /// "creature with a morph ability" (CR 702.37; megamorph is morph,
    /// CR 702.37b, disguise isn't).
    pub morph: bool,
    /// "suspected creature" (`true`, CR 701.60) or not suspected.
    pub suspected: Option<bool>,
    /// "creature you own" (CR 108.3): owned by the player judging (the
    /// caster of a spell choosing targets, an effect's controller for its
    /// groups), whoever controls it. Judged for targets and effect
    /// groups; elsewhere it doesn't restrict.
    #[serde(default)]
    pub you_own: bool,
    /// In an `ObjFilter::name_like` filter only: "with the same name as a
    /// card in your graveyard" (Frostpyre Arcanist; "their graveyard",
    /// Dragonlord Kolaghan): a card in the graveyard of the object's
    /// controller (a card's owner) matching the filter has its name,
    /// rather than a permanent.
    #[serde(default)]
    pub in_graveyard: bool,
    /// "creatures you control but don't own" (CR 108.3): owned by another
    /// player than the one judging; judged like `you_own`.
    #[serde(default)]
    pub not_own: bool,
    /// "nonattacking creature": not an attacking creature (CR 508.1).
    #[serde(default)]
    pub nonattacking: bool,
    /// "with power or toughness 1 or less": `ObjFilter::power` and
    /// `toughness` (the same threshold) are alternatives, either enough.
    /// A characteristic, not game state: `any` leaves it out.
    #[serde(default)]
    pub pt_either: bool,
    /// "with power less than or equal to the number of creatures you
    /// control", "if its toughness is less than or equal to the number of
    /// cards in your graveyard": a characteristic compared with a count of
    /// the source's, filled in by the engine where the source is known
    /// (`GameState::fill_bound`); elsewhere it doesn't restrict.
    #[serde(default)]
    pub bound: Option<StatBound>,
    /// "with total power and toughness 5 or less": the sum compared. A
    /// characteristic, not game state: `any` leaves it out.
    #[serde(default)]
    pub pt_total: Option<(Cmp, i16)>,
    /// "with toughness greater than its power": a characteristic, like
    /// `pt_either`.
    #[serde(default)]
    pub toughness_over_power: bool,
    /// "with power equal to its toughness" (`Some(true)`, Master
    /// Symmetrist), "whose power and toughness aren't equal"
    /// (`Some(false)`, Gilt-Leaf Winnower): a characteristic, like
    /// `toughness_over_power`.
    #[serde(default)]
    pub pt_equal: Option<bool>,
    /// "with power greater than its base power" (Kutzil, Malamet
    /// Exemplar): its power exceeds its power after layers 7a and 7b
    /// (`layers::base_power`).
    #[serde(default)]
    pub power_over_base: bool,
    /// "transformed permanent": a transforming double-faced permanent with
    /// its back face up (CR 701.27g).
    #[serde(default)]
    pub transformed: bool,
    /// "creature you control that you've put one or more +1/+1 counters on
    /// this turn": its controller put +1/+1 counters on it this turn
    /// (`GameState::counters_put_this_turn`).
    #[serde(default)]
    pub counters_put: bool,
    /// "card in a graveyard that was put there this turn": it went to the
    /// graveyard this turn (its timestamp is this turn's).
    #[serde(default)]
    pub put_there_this_turn: bool,
    /// With `put_there_this_turn`: "that was put there from the
    /// battlefield this turn" (`CastInfo::from_battlefield`).
    #[serde(default)]
    pub from_battlefield: bool,
    /// "a spell that's both white and black": `ObjFilter::colors` must
    /// all be the object's, not just one (CR 105.2). A characteristic, not
    /// game state: `any` leaves it out.
    #[serde(default)]
    pub all_colors: bool,
    /// "commander creatures you own" (`Some(true)`: "you own" follows the
    /// noun), "a commander" (`Some(false)`): a commander (CR 903.3). The
    /// game has no commanders (it isn't a Commander game), so nothing
    /// matches.
    #[serde(default)]
    pub commander: Option<bool>,
    /// "If an opponent protects it", "if you protect it": the battle's
    /// protector (CR 310.8) relative to the effect's controller. Judged
    /// only by a check of a target (`Effect::IfTarget`); elsewhere it
    /// doesn't restrict.
    #[serde(default)]
    pub protector: Option<Who>,
    /// "another creature with a Communicator attached to it" (Combadge):
    /// a permanent of this subtype is attached to it (CR 301.5, 303.4).
    #[serde(default)]
    pub attached_sub: Option<Subtype>,
    /// "If that creature was cast for its warp cost" (Full Bore, CR
    /// 702.185): a permanent that was a spell cast for its warp cost.
    /// Judged only by a check of a target (`Effect::IfTarget`); elsewhere
    /// it doesn't restrict.
    #[serde(default)]
    pub warped: bool,
    /// "If the amount of mana spent to cast that spell was less than its
    /// mana value" (Unravel; CR 601.2h, 202.3): fewer mana was paid to
    /// cast the spell than its mana value, X included; a spell cast
    /// without paying its mana cost had none spent. Judged only by a check
    /// of a target or of the triggering spell (`Effect::IfTarget`, the
    /// trigger condition `StaticCondition::TriggerIs`), as it last
    /// existed; elsewhere it doesn't restrict.
    #[serde(default)]
    pub underpaid: bool,
    /// "a prepared spell" (Codie, Ravenous Codex; CR 722.3c): the copy of
    /// a prepare spell cast from a prepared permanent.
    #[serde(default)]
    pub prepared_spell: bool,
    /// "Whenever you cast a modal spell" (Riku of Many Paths, CR 700.2): a
    /// spell on the stack whose card has modes (a mode chosen as it was
    /// cast, spree's too).
    #[serde(default)]
    pub modal: bool,
    /// "target spell that's the second spell cast this turn" (Second
    /// Guess): a spell on the stack that is the `n`th spell any player
    /// cast this turn (`GameState::cast_this_turn`, CR 601.2i).
    #[serde(default)]
    pub nth_cast_this_turn: Option<u8>,
    /// "target spell you control that wasn't cast" (Errant, Street
    /// Artist): a spell on the stack that wasn't cast, a copy (CR 707.10);
    /// with `not_cast_from_hand`, "that wasn't cast from its owner's hand"
    /// (Wash Away): a copy, or a spell cast from any zone but a hand.
    #[serde(default)]
    pub not_cast: bool,
    #[serde(default)]
    pub not_cast_from_hand: bool,
    /// "all artifacts target player owns" (Hurkyl's Recall): the filter's
    /// `that_player` is the owner, not the controller (judged for an
    /// effect's group and a count).
    #[serde(default)]
    pub that_owns: bool,
    /// "a creature that attacked or blocked this turn" (Gideon's
    /// Triumph): it was declared as an attacker or as a blocker this turn
    /// (CR 508.1, 509.1).
    #[serde(default)]
    pub attacked_or_blocked_this_turn: bool,
    /// "creature that entered since your last turn ended" (Premature
    /// Burial): a permanent whose timestamp (CR 613.7e) is not older than
    /// the end of the judging player's most recent turn
    /// (`GameState::last_turn_ended_at`; any, before their first turn).
    /// Judged against a player (`player_quals`).
    #[serde(default)]
    pub entered_since_your_last_turn: bool,
    /// "each creature that entered the battlefield under your control
    /// this turn" (Shaile, Dean of Radiance): it entered this turn under
    /// the judging player's control (`GameState::entered_this_turn`) and
    /// is still the same permanent. Judged against a player
    /// (`player_quals`).
    #[serde(default)]
    pub entered_under_you_this_turn: bool,
    /// "target planeswalker that was activated this turn" (Cut Short): a
    /// loyalty ability of it was activated this turn
    /// (`GameState::loyalty_activated`, CR 606.3).
    #[serde(default)]
    pub activated_this_turn: bool,
    /// "Noncreature spells with mana value equal to the chosen number",
    /// "a spell with mana value, power, or toughness equal to the chosen
    /// number" (Sanctum Prelate, Talion): the number the source chose as
    /// it entered (`Chosen::Number`), filled in by
    /// `ObjFilter::with_chosen` (with `ObjFilter::chosen` set, so an
    /// unfilled one matches nothing).
    #[serde(default)]
    pub equal_chosen: Option<EqualChosen>,
    /// "all other creatures" after a choice, "all nonland permanents not
    /// chosen this way", "all creatures except creatures chosen this
    /// way": not chosen by the resolution's last `Effect::ChooseFor` or
    /// `PlayerChooses` (`ThisWayLog::chosen`). Judged for an effect's
    /// groups; elsewhere it doesn't restrict.
    #[serde(default)]
    pub unchosen: bool,
    /// "that don't share a creature type with the chosen creature they
    /// control" (Winnowing, CR 205.3m): shares no creature type with the
    /// permanent chosen for its controller (`false`), or shares one
    /// (`true`). Judged for an effect's groups like `unchosen`; nothing
    /// was chosen for a player, then nothing shares.
    #[serde(default)]
    pub shares_chosen: Option<bool>,
    /// "an artifact card with mana value 4 or 5": the mana value is one of
    /// the two (judged with the mana value, `GameState::status_ok`).
    #[serde(default)]
    pub mana_value_range: Option<(u8, u8)>,
    /// "a creature spell with power 4, 5, or 6" (Sarkhan's Unsealing),
    /// "with mana value 4, 5, or 6" (Kozilek's Unsealing): the stat is
    /// from the first number to the second, both included (judged by
    /// `GameState::status_ok`, a spell's mana value with its X).
    #[serde(default)]
    pub stat_span: Option<(Stat, u8, u8)>,
    /// "an artifact card with mana cost {0} or {1}" (Urza's Saga): with
    /// `mana_value_range`, the card's mana cost is exactly one of the two
    /// generic costs; a card with no mana cost, or with {X} or a colored
    /// symbol, doesn't match (CR 202.1).
    #[serde(default)]
    pub mana_cost_generic: bool,
    /// "a creature with the greatest power among creatures they control"
    /// (Consumed by Greed): no other permanent its controller controls
    /// that matches the rest of the filter has a greater power (mana
    /// value, toughness); ties all match (the chooser picks, per the
    /// rulings). Judged on the battlefield by `GameState::status_ok`; a
    /// card elsewhere doesn't match. `who` is ignored for the comparison:
    /// the group is the object's controller's.
    #[serde(default)]
    pub greatest: Option<Stat>,
    /// With `greatest`, the comparison is with every permanent matching
    /// the rest of the filter, whoever controls it ("if no other creature
    /// has greater power", Getaway Glamer).
    #[serde(default)]
    pub greatest_all: bool,
    /// With `greatest`, the least instead: "a creature with the least
    /// power among creatures they control" (Witch-king, Bringer of
    /// Ruin): no other matching permanent has a lesser value.
    #[serde(default)]
    pub least: bool,
    /// "any number of creature and/or Vehicle cards with different powers
    /// from among them" (Rip, Spawn Hunter): no two cards taken by a dig
    /// share a power. A constraint on the set taken, judged by the dig's
    /// choice; matching one object it doesn't restrict.
    #[serde(default)]
    pub different_powers: bool,
    /// "Return any number of cards with different mana values from your
    /// graveyard to your hand." (Seasons Past): no two cards a chosen
    /// return (`Effect::ChooseAct`) takes share a mana value. A
    /// constraint on the set, like `different_powers`.
    #[serde(default)]
    pub different_mana_values: bool,
    /// "creatures that aren't of the chosen type" (Kindred Judgment): the
    /// choice `ObjFilter::chosen` fills in is excluded instead of required
    /// (a changeling is of every type, CR 702.73a). A characteristic, not
    /// game state: `any` leaves it out.
    #[serde(default)]
    pub not_chosen: bool,
    /// "each creature except for tokens you control" (Ajani Unrelenting):
    /// not a token the effect's controller controls. A placeholder the
    /// engine fills in for an effect's groups (`chosen_filter`: a nontoken
    /// one, or one the other player controls); unfilled, nothing matches.
    #[serde(default)]
    pub except_your_tokens: bool,
    /// "a spell with {X} in its mana cost" (CR 107.3): the card's mana
    /// cost has an {X}. Judged on the card (`GameState::card_quals_ok`).
    #[serde(default)]
    pub x_in_cost: bool,
    /// "a noncreature spell with one or more blue mana symbols in its mana
    /// cost" (Namor the Sub-Mariner): the card's mana cost has a symbol of
    /// this color (a hybrid or Phyrexian one counts). Judged on the card
    /// (`GameState::card_quals_ok`).
    #[serde(default)]
    pub cost_symbol: Option<crate::mana::Color>,
    /// "that has an Adventure" (CR 715.2a):
    /// the card or permanent has an Adventure, used or not; an Adventure
    /// spell on the stack doesn't (its ruling). Judged on the card.
    #[serde(default)]
    pub adventure: bool,
    /// "creatures that don't have a name" (Pompous Gadabout): a
    /// face-down permanent, the only object without one here (CR 708.2a;
    /// a token always has a name, CR 111.4).
    #[serde(default)]
    pub nameless: bool,
    /// "a kicked spell" (CR 702.33d): a spell cast with its kicker or
    /// multikicker paid (not a promised gift, which shares the flag).
    #[serde(default)]
    pub kicked: bool,
    /// With `enchanted`, "enchanted by an Aura you control" (Archon of
    /// the Wild Rose, Eriette of the Charmed Apple): one of the Auras
    /// attached to it is controlled by the player judging, the static
    /// ability's controller. Judged in a static ability's affected set
    /// and an attack ban; elsewhere nothing matches.
    #[serde(default)]
    pub aura_yours: bool,
    /// "with warp" (CR 702.185): the card has warp. Judged on the card.
    #[serde(default)]
    pub has_warp: bool,
    /// "with flashback" (CR 702.34): the card has flashback (not retrace
    /// or another graveyard cast). Judged on the card.
    #[serde(default)]
    pub has_flashback: bool,
    /// "nonlands with activated abilities" (The Enigma Jewel's craft):
    /// it has an activated ability, a mana ability included (CR 602.1,
    /// 605.1a): a permanent's as it has them, a card's elsewhere as
    /// printed.
    #[serde(default)]
    pub has_activated: bool,
    /// "an artifact card with a mana ability" (Moonsilver Key, CR
    /// 605.1a): judged as `has_activated`.
    #[serde(default)]
    pub has_mana_ability: bool,
    /// "a land with an activated ability that isn't a mana ability"
    /// (Ravager Wurm, CR 602.1, 605.1a): judged as `has_activated`.
    #[serde(default)]
    pub has_nonmana_activated: bool,
    /// "a spell with {H} in its mana cost" (Rage Extractor): a Phyrexian
    /// mana symbol in its mana cost (CR 107.4f). Judged on the card.
    #[serde(default)]
    pub phyrexian_cost: bool,
    /// "a spell ... without {X} in its mana cost" (Titans' Nest): judged
    /// on the card.
    #[serde(default)]
    pub no_x_cost: bool,
    /// "a land ... that could produce {C}" (Obsidian Charmaw, CR 106.7):
    /// one of its mana abilities makes colorless mana, whatever it costs.
    #[serde(default)]
    pub could_produce_c: bool,
    /// "a card with a kicker ability" (CR 702.33; multikicker too):
    /// judged on the card.
    #[serde(default)]
    pub has_kicker: bool,
    /// "each creature you control with modular" (CR 702.43): judged on
    /// the card.
    #[serde(default)]
    pub has_modular: bool,
    /// "a card with flashback or disturb" (CR 702.146): the card has
    /// disturb, or, with `has_flashback` also set, either. Judged on the
    /// card.
    #[serde(default)]
    pub has_disturb: bool,
    /// "a card with cycling", "with a cycling ability" (CR 702.29;
    /// typecycling too): judged on the card.
    #[serde(default)]
    pub has_cycling: bool,
    /// "creature you control with level up" (CR 702.87; Venerated
    /// Teacher): it has a level up ability (a sorcery-speed activated
    /// ability putting a level counter on itself), as printed.
    #[serde(default)]
    pub has_level_up: bool,
    /// "a card with awaken" (CR 702.113): judged on the card.
    #[serde(default)]
    pub has_awaken: bool,
    /// "that's attacking alone" (CR 506.5): the only attacking creature.
    #[serde(default)]
    pub attacking_alone: bool,
    /// "that's attacking you or a planeswalker you control": attacking
    /// the player judging (the caster of a spell or ability choosing
    /// targets, an effect's controller for its groups) or a planeswalker
    /// they control (CR 506.3). Judged for targets and effect groups
    /// (`GameState::player_quals_ok`); elsewhere it doesn't restrict.
    #[serde(default)]
    pub attacking_you: bool,
    /// "that's attacking one of your opponents" (Oviya, Automech
    /// Artisan): attacking a player who is an opponent of the player
    /// judging, not a planeswalker or battle (CR 506.3). Judged like
    /// `attacking_you`, and in a static ability for its controller.
    #[serde(default)]
    pub attacking_opponent: bool,
    /// "creatures attacking you" (Boarded Window, Blessed Reversal):
    /// attacking the player judging, not a planeswalker or battle (CR
    /// 506.3). Judged like `attacking_opponent`, and in a count.
    #[serde(default)]
    pub attacking_you_player: bool,
    /// "that dealt damage to you this turn" (CR 120.1): it dealt damage to
    /// the player judging this turn (`GameState::damaged_players_this_turn`),
    /// judged like `attacking_you`.
    #[serde(default)]
    pub damaged_you: bool,
    /// "whose controller was dealt combat damage by this creature this
    /// turn" (Steel Hellkite): the object's controller was dealt combat
    /// damage by the source this turn
    /// (`GameState::combat_damaged_players_this_turn`). Filled in for an
    /// effect's group (the source known); elsewhere nothing matches.
    #[serde(default)]
    pub controller_combat_damaged: bool,
}

/// What a chosen number is compared with (`StatusQuals::equal_chosen`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum EqualChosen {
    /// "with mana value equal to the chosen number".
    ManaValue,
    /// "with mana value, power, or toughness equal to the chosen number":
    /// any of the three.
    ManaValuePowerToughness,
}

/// A characteristic compared with an amount the source counts
/// (`StatusQuals::bound`): `stat` is at most `n` (less than `n` with
/// `strict`), or `n` exactly with `Cmp::Exactly`.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct StatBound {
    pub stat: Stat,
    pub cmp: Cmp,
    pub n: Num,
    pub strict: bool,
}

/// The kind of permanent `StatusQuals::on` asks the object to be attached
/// to.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum OnHost {
    Creature,
    Land,
    /// "an Equipment named Bride's Gown is attached to a creature you
    /// control" (Groom's Finery): a creature the condition's player
    /// controls (where no player is known, the attached object's
    /// controller).
    CreatureYouControl,
}

/// The counters `StatusQuals::counter` asks for.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum CounterQual {
    /// "with a counter on it": any kind.
    Any,
    /// "with a +1/+1 counter on it".
    Kind(CounterKind),
    /// "with three or more level counters on it".
    AtLeast(CounterKind, u32),
    /// "with no counters on it": none of any kind (Heartless Act).
    NoCounters,
    /// "that doesn't have a +1/+1 counter on it" (Coiling Stalker): none
    /// of this kind.
    Without(CounterKind),
}

impl StatusQuals {
    /// Whether any qualifier is set.
    pub const fn any(&self) -> bool {
        self.blocked.is_some()
            || self.enchanted.is_some()
            || self.equipped
            || self.token.is_some()
            || self.entered_this_turn
            || self.dealt_damage
            || self.blocked_this_turn
            || self.attacked_this_turn
            || self.damaged_by_source
            || self.damaged_by_attached
            || self.mana_value_x
            || self.spent_colors
            || self.counter.is_some()
            || self.modified
            || self.toxic
            || self.on.is_some()
            || self.face_down
            || self.face_up
            || self.transformed
            || self.counters_put
            || self.put_there_this_turn
            || self.morph
            || self.suspected.is_some()
            || self.you_own
            || self.not_own
            || self.nonattacking
            || self.bound.is_some()
            || self.commander.is_some()
            || self.protector.is_some()
            || self.mana_value_range.is_some()
            || self.stat_span.is_some()
            || self.mana_cost_generic
            || self.attached_sub.is_some()
            || self.greatest.is_some()
            || self.except_your_tokens
            || self.x_in_cost
            || self.adventure
            || self.nameless
            || self.kicked
            || self.aura_yours
            || self.has_warp
            || self.has_flashback
            || self.has_activated
            || self.has_mana_ability
            || self.has_nonmana_activated
            || self.phyrexian_cost
            || self.no_x_cost
            || self.could_produce_c
            || self.warped
            || self.underpaid
            || self.controller_combat_damaged
            || self.prepared_spell
            || self.modal
            || self.nth_cast_this_turn.is_some()
            || self.not_cast
            || self.not_cast_from_hand
            || self.attacked_or_blocked_this_turn
            || self.entered_since_your_last_turn
            || self.entered_under_you_this_turn
            || self.activated_this_turn
            || self.cost_symbol.is_some()
            || self.has_kicker
            || self.has_modular
            || self.has_disturb
            || self.has_cycling
            || self.has_level_up
            || self.has_awaken
            || self.attacking_alone
            || self.attacking_you
            || self.attacking_opponent
            || self.attacking_you_player
            || self.damaged_you
            || self.power_over_base
    }

    /// Whether a qualifier judged against a player is set
    /// (`GameState::player_quals_ok`).
    pub const fn player_quals(&self) -> bool {
        self.attacking_you
            || self.attacking_opponent
            || self.attacking_you_player
            || self.damaged_you
            || self.entered_since_your_last_turn
            || self.entered_under_you_this_turn
    }
}

/// What an object a filter matches must be attached to.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum AttachedTo {
    /// The source ("for each Aura and Equipment attached to it" on a
    /// creature).
    Source,
    /// What the source is attached to ("for each Equipment attached to
    /// it" on an Equipment: the equipped creature).
    SourceHost,
    /// The `n`th target ("Destroy all Equipment attached to that
    /// creature").
    Target(u8),
    /// The triggering object ("destroy all Auras attached to that
    /// creature" after "Whenever this creature blocks or becomes blocked by
    /// a creature").
    TriggeringObject,
    /// The ability's controller, a player ("destroy all Curses attached to
    /// you", Witchbane Orb); judged only for an effect's group.
    Controller,
}

/// What a filter's `same` relates the object to (CR 201.2: "named ~" is
/// the object's name, CR 201.4b; CR 105.4: sharing a color).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct Same {
    pub of: SameOf,
    pub what: SameWhat,
}

/// The object a `Same` relation is about.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum SameOf {
    /// The source ("named ~").
    Source,
    /// The `n`th target ("with the same name as that creature").
    Target(u8),
    /// The object that triggered the ability ("return up to one target
    /// creature you control with lesser mana value", "target creature you
    /// control other than that creature"), as it is or last existed. Only
    /// a relation for a triggered ability's targets
    /// (`GameState::trigger_rel_ok`); elsewhere it doesn't restrict.
    Triggering,
    /// The cards exiled with the source (CR 607.2a, imprint: "with the
    /// same name as the exiled card"; with `true`, "... as a card exiled
    /// with this creature"): any of them, as each is in exile now (a card
    /// exiled face down has no name, card types or colors, CR 406.3a).
    /// Filled in by `GameState::with_same_of` with the source; none
    /// exiled, nothing matches.
    Exiled(bool),
}

/// What a `Same` relation compares.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum SameWhat {
    /// Has the same name.
    Name,
    /// Doesn't have the same name ("not named ~").
    NotName,
    /// Shares a color ("that shares a color with it").
    Color,
    /// Has lesser power ("target attacking creature with lesser power",
    /// mentor, CR 702.134a).
    LesserPower,
    /// Has greater power ("This creature can't attack unless a creature
    /// with greater power also attacks.", Okk).
    GreaterPower,
    /// Has mana value at most the source's power ("with mana value less
    /// than or equal to this creature's power"); no source, nothing.
    ManaValueAtMostPower,
    /// Shares a card type (CR 205.2a: "two target permanents that share a
    /// card type").
    SharesType,
    /// Shares a permanent type (CR 110.4a: artifact, battle, creature,
    /// enchantment, land, planeswalker; not kindred): "two target
    /// permanents that share a permanent type" (Role Reversal).
    SharesPermanentType,
    /// Shares a creature type (CR 205.3m; a changeling has every one, CR
    /// 702.73a): "two target creature cards that share a creature type".
    /// Only a relation between targets (`GameState::that_player_ok`).
    SharesCreatureType,
    /// Controlled by a player other than the other targets' controllers
    /// ("two target creatures controlled by different players"; as they
    /// last existed if they have left the battlefield). Only a relation
    /// between targets (`GameState::that_player_ok`).
    DifferentController,
    /// Controlled by the same player as the other targets ("two target
    /// creatures controlled by the same player", "... the same opponent";
    /// "another target creature with the same controller"), as they last
    /// existed if they have left the battlefield. Only a relation between
    /// targets (`GameState::that_player_ok`).
    SameController,
    /// Has a lesser mana value (than the triggering object: Clement, the
    /// Worrywort; Jackdaw Savior).
    LesserManaValue,
    /// Isn't that object ("other than that creature", Pawpatch Recruit):
    /// neither it nor the card it became.
    NotIt,
    /// Has the same total power and toughness (Wild Pair: "a creature card
    /// with the same total power and toughness" as the triggering
    /// creature, as it is or last existed). Filled in by
    /// `GameState::with_same_of`.
    TotalPowerToughness,
}

/// What a spell must target ("that targets a creature", "that targets you
/// or a permanent you control").
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // each is one printed qualifier
pub struct SpellTargets {
    /// "you" (the player judging).
    pub you: bool,
    /// "a player".
    pub player: bool,
    /// "a creature", "a permanent you control".
    pub filter: Option<ObjFilter>,
    /// "an opponent" (of the player judging).
    #[serde(default)]
    pub opponent: bool,
    /// "with a single target" (nothing else set), "that targets only a
    /// single creature you control": the spell has one target, or every
    /// one of its targets is the same object or player (CR 115.3: one
    /// object may be chosen for each instance of "target"), and that
    /// matches.
    #[serde(default)]
    pub single: bool,
}

/// A comparison in a filter.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Cmp {
    AtMost,
    AtLeast,
    Exactly,
    /// "with mana value of the chosen quality" once odd was chosen (the
    /// number is ignored; filled in by `ObjFilter::with_chosen`).
    Odd,
    /// ... once even was chosen ("Zero is even.").
    Even,
}

impl Cmp {
    pub fn holds<T: PartialOrd + Copy + Into<i64>>(self, have: T, n: T) -> bool {
        match self {
            Cmp::AtMost => have <= n,
            Cmp::AtLeast => have >= n,
            Cmp::Exactly => have == n,
            Cmp::Odd => have.into().rem_euclid(2) == 1,
            Cmp::Even => have.into().rem_euclid(2) == 0,
        }
    }
}

/// How many colors.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ColorCount {
    Colorless,
    Monocolored,
    Multicolored,
    /// "that's one or more colors": not colorless (CR 105.2).
    Colored,
    /// "that's exactly two colors".
    TwoColors,
    /// "spells with exactly three colors" (Meeting of the Five).
    ThreeColors,
    /// "that isn't exactly two colors" (Invasion of Ravnica): any other
    /// number of colors, colorless included.
    NotTwoColors,
}

impl ObjFilter {
    pub fn creatures() -> Self {
        ObjFilter {
            types: TypeSet::of([CardType::Creature]),
            ..Default::default()
        }
    }

    pub fn enchanted() -> Self {
        ObjFilter {
            enchanted: true,
            ..Default::default()
        }
    }

    /// The source itself.
    pub fn this() -> Self {
        ObjFilter {
            relation: Relation::This,
            ..Default::default()
        }
    }

    /// Controlled by `w`, on every alternative: "if you control an Island
    /// or a Swamp" asks for your Island or your Swamp, never an
    /// opponent's (hillsim fork patch: only the first alternative was
    /// bound, so a Verge made its second color off the opponent's land).
    #[must_use]
    pub fn who(mut self, w: Who) -> Self {
        self.who = Some(w);
        self.or = self.or.map(|alt| Box::new(alt.who(w)));
        self
    }

    #[must_use]
    pub fn colors(mut self, c: ColorSet) -> Self {
        self.colors = Some(c);
        self
    }

    #[must_use]
    pub fn subtype(mut self, s: Subtype) -> Self {
        self.subtypes.push(s);
        self
    }

    #[must_use]
    pub fn other(mut self) -> Self {
        self.relation = Relation::Other;
        self
    }

    /// The filter with "enchanted player controls" filled in: controlled
    /// by `player`, the player the source is attached to; with none, a
    /// filter nothing matches.
    #[must_use]
    pub fn with_enchanted_player(&self, player: Option<crate::ids::PlayerId>) -> Self {
        let mut f = self.clone();
        if player.is_some() {
            f.enchanted_player = false;
            f.controlled_by = player;
        }
        if let Some(alt) = &f.or {
            f.or = Some(Box::new(alt.with_enchanted_player(player)));
        }
        f
    }

    /// The filter with "the chosen color/type" filled in: that color or
    /// that subtype; with nothing chosen, a filter nothing matches.
    #[must_use]
    pub fn with_chosen(&self, chosen: crate::state::Chosen) -> Self {
        let mut f = self.clone();
        f.chosen = false;
        match chosen {
            // "that aren't of the chosen type".
            crate::state::Chosen::Color(c) if f.status.not_chosen => {
                f.not_colors = f.not_colors.union(ColorSet::of([c]));
            }
            crate::state::Chosen::Subtype(s) if f.status.not_chosen => f.not_subtypes.push(s),
            crate::state::Chosen::Color(c) => f.colors = Some(ColorSet::of([c])),
            crate::state::Chosen::Subtype(s) => f.subtypes.push(s),
            // "Spells of the chosen type" (a card type).
            crate::state::Chosen::CardType(t) => f.types = f.types.with(t),
            // "spell with the chosen name".
            crate::state::Chosen::Card(_) => f.named = chosen.card_ref().map(|d| (d, true)),
            // "with mana value of the chosen quality" (odd or even).
            // "without mana value of the chosen quality" (Ashling's
            // Prerogative): the other parity (zero is even).
            crate::state::Chosen::Parity(odd) => {
                let odd = odd != f.status.not_chosen;
                f.mana_value = Some((if odd { Cmp::Odd } else { Cmp::Even }, 0));
            }
            // "with mana value equal to the chosen number"; "with mana
            // value, power, or toughness equal to ...": three alternatives
            // (`ObjFilter::or`), the mana value judged by `status_ok`.
            crate::state::Chosen::Number(n) if f.status.equal_chosen.is_some() => {
                let any =
                    f.status.equal_chosen.take() == Some(EqualChosen::ManaValuePowerToughness);
                let mut base = f.clone();
                f.mana_value = Some((Cmp::Exactly, n));
                if any {
                    let mut toughness = base.clone();
                    toughness.toughness = Some((Cmp::Exactly, i16::from(n)));
                    base.power = Some((Cmp::Exactly, i16::from(n)));
                    base.or = Some(Box::new(toughness));
                    f.or = Some(Box::new(base));
                }
            }
            crate::state::Chosen::None
            | crate::state::Chosen::Votes(_)
            | crate::state::Chosen::Option(_)
            | crate::state::Chosen::Number(_)
            | crate::state::Chosen::Player(_) => {
                f.colors = Some(ColorSet::default());
            }
        }
        f
    }

    /// The filter with its `same` relation filled in from the object it
    /// relates to: that object's definition (`None` for an object with no
    /// name, CR 708.2: nothing has the same name as it), colors (sharing
    /// a color with a colorless object is impossible, CR 105.2c), and
    /// power (`None`: no object, so nothing has lesser power).
    #[must_use]
    pub fn with_same(
        &self,
        def: Option<CardRef>,
        colors: ColorSet,
        power: Option<i16>,
        types: TypeSet,
    ) -> Self {
        let mut f = self.clone();
        let Some(same) = f.same.take() else {
            return f;
        };
        match same.what {
            // No name: a definition no object has.
            SameWhat::Name => f.named = Some((def.unwrap_or(CardRef(u32::MAX)), true)),
            SameWhat::NotName => f.named = def.map(|d| (d, false)),
            SameWhat::Color => f.colors = Some(colors),
            SameWhat::LesserPower => {
                f.power = Some((Cmp::AtMost, power.map_or(i16::MIN, |p| p.saturating_sub(1))));
            }
            // No object: nothing has greater power.
            SameWhat::GreaterPower => {
                f.power = Some((
                    Cmp::AtLeast,
                    power.map_or(i16::MAX, |p| p.saturating_add(1)),
                ));
            }
            // A negative power (or none): no mana value is that small.
            SameWhat::ManaValueAtMostPower => match power.and_then(|p| u8::try_from(p).ok()) {
                Some(p) => f.mana_value = Some((Cmp::AtMost, p)),
                None => f.named = Some((CardRef(u32::MAX), true)),
            },
            // No card types (or no object): nothing shares one.
            SameWhat::SharesType if types.is_empty() => {
                f.named = Some((CardRef(u32::MAX), true));
            }
            SameWhat::SharesType => f.any_types = types,
            SameWhat::SharesPermanentType => {
                let t = types
                    .without(CardType::Kindred)
                    .without(CardType::Instant)
                    .without(CardType::Sorcery);
                if t.is_empty() {
                    f.named = Some((CardRef(u32::MAX), true));
                } else {
                    f.any_types = t;
                }
            }
            // Judged against the other target (`that_player_ok`).
            SameWhat::SharesCreatureType
            | SameWhat::DifferentController
            | SameWhat::SameController
            | SameWhat::LesserManaValue
            | SameWhat::NotIt
            | SameWhat::TotalPowerToughness => {}
        }
        f
    }

    /// Whether an object with characteristics `c` controlled by
    /// `obj_controller` matches, judged for an effect or ability of `source`
    /// controlled by `controller`. The `enchanted` field needs game state and
    /// is the caller's job.
    pub fn matches(
        &self,
        obj: crate::ids::ObjId,
        obj_controller: crate::ids::PlayerId,
        c: &crate::state::Characteristics,
        source: Option<crate::ids::ObjId>,
        controller: Option<crate::ids::PlayerId>,
    ) -> bool {
        self.matches_one(obj, obj_controller, c, source, controller)
            || self
                .or
                .as_ref()
                .is_some_and(|a| a.matches_alt(obj, obj_controller, c, source, controller))
    }

    /// `matches` for an "or" side, out of line: inlined, the chain became
    /// a loop whose invariant loads of `c` were hoisted ahead of the first
    /// check, about seventy instructions a call even for a filter that
    /// fails on its controller.
    #[inline(never)]
    fn matches_alt(
        &self,
        obj: crate::ids::ObjId,
        obj_controller: crate::ids::PlayerId,
        c: &crate::state::Characteristics,
        source: Option<crate::ids::ObjId>,
        controller: Option<crate::ids::PlayerId>,
    ) -> bool {
        self.matches(obj, obj_controller, c, source, controller)
    }

    #[allow(clippy::too_many_lines)] // one check per qualifier
    fn matches_one(
        &self,
        obj: crate::ids::ObjId,
        obj_controller: crate::ids::PlayerId,
        c: &crate::state::Characteristics,
        source: Option<crate::ids::ObjId>,
        controller: Option<crate::ids::PlayerId>,
    ) -> bool {
        // An unfilled "of the chosen type" (`with_chosen`), "named ~"
        // (`with_same`), or "enchanted player controls"
        // (`with_enchanted_player`) matches nothing; nor does "commander"
        // (CR 903.3: the game has no commanders).
        if self.chosen
            || self.same.is_some()
            || self.enchanted_player
            || self.status.commander.is_some()
        {
            return false;
        }
        if self.controlled_by.is_some_and(|p| p != obj_controller) {
            return false;
        }
        // A name an effect gave it replaces its card's (CR 201.1).
        if let Some((def, named)) = self.named
            && (c.def == def && c.name.is_none()) != named
        {
            return false;
        }
        let is_source = source == Some(obj);
        let relation_ok = match self.relation {
            Relation::Any => true,
            Relation::Other => !is_source,
            Relation::This => is_source,
        };
        if !relation_ok {
            return false;
        }
        if let Some(w) = self.who
            && let Some(ctl) = controller
        {
            let ok = match w {
                Who::Any => true,
                Who::You => obj_controller == ctl,
                Who::Opponents => obj_controller != ctl,
            };
            if !ok {
                return false;
            }
        }
        if !c.types.contains_all(self.types) || c.types.intersects(self.not_types) {
            return false;
        }
        if !c.supertypes.contains_all(self.supertypes)
            || c.supertypes.intersects(self.not_supertypes)
        {
            return false;
        }
        if let Some(cs) = self.colors
            && !(if self.status.all_colors {
                c.colors.union(cs) == c.colors
            } else {
                c.colors.intersects(cs)
            })
        {
            return false;
        }
        if c.colors.intersects(self.not_colors) {
            return false;
        }
        if !c.keywords.contains_all(self.keywords) || c.keywords.intersects(self.not_keywords) {
            return false;
        }
        if c.subtypes.iter().any(|s| self.not_subtypes.contains(s))
            || self.subtypes.iter().any(|s| !c.has_subtype(*s))
            || ((c.has(Keyword::Changeling) || c.subtypes.contains(&Subtype::ALL_CREATURE_TYPES))
                && self.not_subtypes.iter().any(|s| s.is_creature_type()))
        {
            return false;
        }
        if !self.any_types.is_empty() && !c.types.intersects(self.any_types) {
            return false;
        }
        if self.status.toughness_over_power && c.toughness <= c.power {
            return false;
        }
        if let Some(eq) = self.status.pt_equal
            && (c.power == c.toughness) != eq
        {
            return false;
        }
        // "with total power and toughness 5 or less" (Cut Down).
        if let Some((cmp, n)) = self.status.pt_total
            && !cmp.holds(i32::from(c.power) + i32::from(c.toughness), i32::from(n))
        {
            return false;
        }
        if self.status.pt_either {
            // "with power or toughness 1 or less": either is enough.
            let p = self.power.is_some_and(|(cmp, n)| cmp.holds(c.power, n));
            let t = self
                .toughness
                .is_some_and(|(cmp, n)| cmp.holds(c.toughness, n));
            if !p && !t {
                return false;
            }
        } else {
            if let Some((cmp, n)) = self.power
                && !cmp.holds(c.power, n)
            {
                return false;
            }
            if let Some((cmp, n)) = self.toughness
                && !cmp.holds(c.toughness, n)
            {
                return false;
            }
        }
        if let Some(cc) = self.color_count {
            let n = c.colors.iter().count();
            let ok = match cc {
                ColorCount::Colorless => n == 0,
                ColorCount::Monocolored => n == 1,
                ColorCount::Multicolored => n >= 2,
                ColorCount::Colored => n >= 1,
                ColorCount::TwoColors => n == 2,
                ColorCount::NotTwoColors => n != 2,
                ColorCount::ThreeColors => n == 3,
            };
            if !ok {
                return false;
            }
        }
        !self.no_abilities || c.has_no_abilities()
    }

    /// Whether characteristics alone match (no relation, controller, or
    /// state parts): protection's qualities (CR 702.16a).
    pub fn matches_characteristics(&self, c: &crate::state::Characteristics) -> bool {
        let mut f = self.clone();
        f.relation = Relation::Any;
        f.who = None;
        f.matches(
            crate::ids::ObjId::default(),
            crate::ids::PlayerId(0),
            c,
            None,
            None,
        )
    }

    /// Whether the filter has conditions on game state beyond
    /// characteristics (see `GameState::status_ok`) or the mana value.
    pub const fn needs_state(&self) -> bool {
        self.or.is_some() || self.needs_state_own()
    }

    /// Whether this side or any alternative judges state at all: unlike
    /// `needs_state`, an alternative alone doesn't count ("a red or
    /// artifact source you control" matches a red spell on the stack,
    /// Mechanized Warfare).
    pub fn needs_state_any(&self) -> bool {
        self.needs_state_own() || self.or.as_ref().is_some_and(|a| a.needs_state_any())
    }

    /// `needs_state` of this side alone, its alternative (`or`) aside.
    pub const fn needs_state_own(&self) -> bool {
        self.tapped.is_some()
            || self.attacking
            || self.blocking
            || self.damaged
            || self.mana_value.is_some()
            || self.status.any()
            || self.name_unlike.is_some()
            || self.name_like.is_some()
    }
}

/// A power or toughness value set by a layer 7b effect.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum PtValue {
    Fixed(i32),
    /// Left as it is ("has base power 4": the toughness isn't set, CR
    /// 613.4b).
    Unchanged,
    /// The object's mana value (CR 202.3).
    ManaValue,
}

/// One part of a continuous effect. Each part applies in exactly one layer.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Modification {
    /// "that's no longer an Equipment" (Haunted Plate Mail): the subtype
    /// removed (layer 4).
    RemoveSubtype(Subtype),
    /// "is a creature in addition to its other types" (layer 4).
    AddTypes(TypeSet),
    /// "Enchanted land is snow." (layer 4, CR 205.4: a supertype added
    /// to its others).
    AddSupertype(Supertype),
    /// "Target snow permanent isn't snow until end of turn." (Thermal
    /// Flux, layer 4): the supertype removed.
    RemoveSupertype(Supertype),
    /// "... named Legitimate Businessperson" (CR 201.1): the object's name
    /// becomes this one, its others lost. Applied with the types (layer
    /// 4); no layer is named for it, and nothing in this engine reads a
    /// name in between.
    SetName(NameId),
    /// "becomes an artifact creature" (layer 4): these card types replace
    /// its others (CR 205.1a), except land ("It's still a land", CR
    /// 205.1b; see `Effect::Animate`).
    BecomeTypes(TypeSet),
    /// "Enchanted creature ... is a blue Frog creature" (layer 4): these
    /// card types replace all its others, land included ("It loses all
    /// other card types"); supertypes stay (CR 205.1a).
    SetTypes(TypeSet),
    /// "is a Swamp in addition to its other land types" (layer 4; CR 305.7
    /// does not apply).
    AddLandType(Color),
    /// "is a Mountain" (layer 4): loses its other land types and, per CR
    /// 305.7, the abilities from its rules text (applied in layer 6).
    SetLandType(Color),
    /// "is an Assembly-Worker" (layer 4): gains a creature type.
    AddSubtype(Subtype),
    /// "becomes a Merfolk" (layer 4): the creature type replaces its
    /// others (CR 205.1b), changeling's included.
    SetCreatureType(Subtype),
    /// "Enchanted land is the chosen type" (layer 4): `SetLandType` of the
    /// basic land type the source chose as it entered (CR 607.2a).
    ChosenLandType,
    /// "is the chosen type in addition to its other types" (layer 4): the
    /// creature or basic land type the source chose as it entered.
    AddChosenType,
    /// "is the chosen color" (layer 5): the color the static ability's
    /// source chose as it entered (CR 607.2a).
    ChosenColor,
    /// "has protection from the chosen color" (layer 6).
    ProtectionFromChosen,
    /// "has protection from each mana value of the chosen quality"
    /// (Lavabrink Venturer, layer 6): the source's chosen odd or even
    /// (`Chosen::Parity`) picks the granted protection, even first.
    ProtectionFromChosenParity([AbilityId; 2]),
    /// "has protection from each color among permanents you control"
    /// (Empty-Shrine Kannushi; layer 6, CR 702.16): the colors the static
    /// ability's controller's permanents have once layer 5 has applied.
    ProtectionFromColorsYouControl,
    /// The effect's controller controls the object (layer 2, CR 613.1b).
    /// Applied by `GameState::sync_control`, not through characteristics.
    Control,
    /// "is white in addition to its other colors" (layer 5).
    AddColors(ColorSet),
    /// "is blue" (layer 5).
    SetColors(ColorSet),
    /// "has flying" (layer 6).
    AddKeywords(KeywordSet),
    /// "This creature has flying as long as a card exiled with it has
    /// flying. The same is true for ..." (Urborg Scavengers; CR 607.2a):
    /// each keyword of the set that a card the source exiled has (as
    /// printed), while it stays exiled (layer 6).
    ExiledKeywords(KeywordSet),
    /// "has '{T}: Add {G}.'": an ability granted (layer 6), registered in
    /// the pool.
    AddAbility(AbilityId),
    /// "has all activated abilities of all Elf cards in your graveyard"
    /// (layer 6, CR 613.1f): the activated abilities, mana abilities
    /// included, of the objects `from` counts, worked out as the effect
    /// applies: a permanent's as it has them so far in the layer pass
    /// (`Permanents`), a card's elsewhere as printed (`CardsInGraveyard`,
    /// `CardsInAllGraveyards`, `ExiledWith`: "cards exiled with it").
    /// Abilities that work only from a hand or a graveyard (cycling,
    /// unearth) are left out; they could never be activated here.
    AddActivatedOf(Box<CountExpr>),
    /// `AddActivatedOf` except mana abilities ("Sharkey has all activated
    /// abilities of lands your opponents control except mana abilities.",
    /// CR 605.1a).
    AddNonmanaActivatedOf(Box<CountExpr>),
    /// "loses flying" (layer 6).
    RemoveKeywords(KeywordSet),
    /// "can't have or gain flying" (layer 6; the Archetypes): the
    /// keywords are removed, and no effect can give them back. A static
    /// ability with this part applies after every other layer-6 effect,
    /// whatever their timestamps, so a later grant ("gains flying until
    /// end of turn") doesn't restore them.
    CantHaveKeywords(KeywordSet),
    /// "loses all abilities" (layer 6).
    RemoveAllAbilities,
    /// "lose all abilities except mana abilities" (Blood Sun; layer 6,
    /// CR 605.1): every ability but its mana abilities.
    RemoveAllButManaAbilities,
    /// "is every creature type", "gains all creature types" (layer 4):
    /// its creature types become all of them (`Subtype::ALL_CREATURE_TYPES`).
    AllCreatureTypes,
    /// "The same is true for creature spells you control and creature
    /// cards you own that aren't on the battlefield." (Leyline of
    /// Transformation): the static's other creature-type parts
    /// (`AddChosenType`, `AddSubtype`, `AllCreatureTypes`) also apply to
    /// the spells its controller controls and the cards they own, in every
    /// zone but the battlefield, that match its filter's characteristics
    /// (`GameState::zone_types`). No effect on the battlefield.
    OffBattlefieldToo,
    /// "loses all creature types" (layer 4): no creature types, a
    /// changeling's included (as for `SetCreatureType`).
    NoCreatureTypes,
    /// "loses all land types" (layer 4, CR 205.3i): no land types; its
    /// card types and supertypes stay (Ultima, Origin of Oblivion).
    NoLandTypes,
    /// "Purphoros isn't a creature" (layer 4): these card types go, its
    /// others stay, with the subtypes that went with them (CR 205.3d: the
    /// Theros Gods lose the creature type God).
    RemoveTypes(TypeSet),
    /// "has base power and toughness 1/1" (layer 7b).
    SetPt { power: PtValue, toughness: PtValue },
    /// "+1/+1" (layer 7c).
    ModifyPt { power: i32, toughness: i32 },
    /// "+1/+1 for each creature you control" (layer 7c), the count judged
    /// from the static ability's controller as the layer applies. Counts
    /// that the characteristics cache does not track (hand, life) are not
    /// allowed here.
    ModifyPtPer {
        power: i32,
        toughness: i32,
        count: CountExpr,
    },
    /// "switch power and toughness" (layer 7d).
    SwitchPt,
    /// A characteristic-defining ability setting colors (CR 604.3;
    /// Transguild Courier): layer 5, applied before other layer 5 effects
    /// (CR 613.2).
    CdaColors(ColorSet),
    /// A characteristic-defining ability setting power and/or toughness
    /// (CR 604.3, layer 7a): what `sets` names is the count (toughness the
    /// count plus `plus_toughness`); the other keeps its printed value. The
    /// count is judged from the source's controller as the layer applies
    /// (`CountExpr`, as for `ModifyPtPer`). `granted`: the ability is on
    /// the object only by a grant ("this gains '... base power is equal to
    /// ...'", Ms. Marvel), so it isn't a characteristic-defining ability
    /// (CR 604.3a) and sets base power in layer 7b by timestamp; set as the
    /// layers gather it, never by a card definition.
    CdaPt {
        count: CountExpr,
        sets: CdaSets,
        plus_toughness: i32,
        granted: bool,
    },
}

/// Which of power and toughness a characteristic-defining ability defines
/// ("~'s power is equal to ...", "~'s toughness is equal to ...", "~'s
/// power and toughness are each equal to ...").
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum CdaSets {
    #[default]
    Both,
    Power,
    Toughness,
}

impl CdaSets {
    pub const fn power(self) -> bool {
        matches!(self, CdaSets::Both | CdaSets::Power)
    }
    pub const fn toughness(self) -> bool {
        matches!(self, CdaSets::Both | CdaSets::Toughness)
    }
}

impl Modification {
    pub const fn layer(&self) -> Layer {
        match self {
            Modification::Control => Layer::L2Control,
            Modification::AddTypes(_)
            | Modification::AddSupertype(_)
            | Modification::RemoveSupertype(_)
            | Modification::SetName(_)
            | Modification::BecomeTypes(_)
            | Modification::SetTypes(_)
            | Modification::AddLandType(_)
            | Modification::SetLandType(_)
            | Modification::AddSubtype(_)
            | Modification::SetCreatureType(_)
            | Modification::ChosenLandType
            | Modification::AddChosenType
            | Modification::AllCreatureTypes
            | Modification::OffBattlefieldToo
            | Modification::NoCreatureTypes
            | Modification::NoLandTypes
            | Modification::RemoveTypes(_)
            | Modification::RemoveSubtype(_) => Layer::L4Type,
            Modification::AddColors(_)
            | Modification::SetColors(_)
            | Modification::CdaColors(_)
            | Modification::ChosenColor => Layer::L5Color,
            Modification::AddKeywords(_)
            | Modification::ExiledKeywords(_)
            | Modification::ProtectionFromChosen
            | Modification::ProtectionFromChosenParity(_)
            | Modification::ProtectionFromColorsYouControl
            | Modification::AddAbility(_)
            | Modification::AddActivatedOf(_)
            | Modification::AddNonmanaActivatedOf(_)
            | Modification::RemoveKeywords(_)
            | Modification::CantHaveKeywords(_)
            | Modification::RemoveAllAbilities
            | Modification::RemoveAllButManaAbilities => Layer::L6Ability,
            Modification::CdaPt { granted: false, .. } => Layer::L7aCda,
            Modification::SetPt { .. } | Modification::CdaPt { granted: true, .. } => {
                Layer::L7bSetPt
            }
            Modification::ModifyPt { .. } | Modification::ModifyPtPer { .. } => Layer::L7cModifyPt,
            Modification::SwitchPt => Layer::L7dSwitchPt,
        }
    }

    /// Whether this is a characteristic-defining ability's effect (CR
    /// 604.3): it applies before other effects in its layer (CR 613.2).
    pub const fn is_cda(&self) -> bool {
        matches!(
            self,
            Modification::CdaColors(_) | Modification::CdaPt { granted: false, .. }
        )
    }
}

/// What a variable amount counts, judged from the effect's controller.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum CountExpr {
    /// "for each of those cards that are still exiled" in a delayed
    /// trigger (Dragonhawk, Fate's Tempest): the cards the resolution that
    /// created it exiled (`GameState::remembered_exiles`, indexed by the
    /// delayed ability's `trigger_amount`), still in exile (CR 400.7).
    ThoseStillExiled,
    /// Battlefield permanents matching the filter ("creatures you
    /// control", "Elves on the battlefield").
    Permanents(ObjFilter),
    /// Basic land types among lands you control (domain).
    Domain,
    /// Cards in your hand.
    CardsInHand,
    /// Cards in your graveyard, all or matching the filter.
    CardsInGraveyard(Option<ObjFilter>),
    /// The source's power ("equal to its power" on a creature's ability).
    SourcePower,
    /// The `n`th target's power, or toughness (last known information
    /// once it has left: CR 608.2h).
    TargetStat { n: usize, toughness: bool },
    /// The loyalty of the `n`th target, a planeswalker: the loyalty
    /// counters on it (CR 306.5b), last known information once it has
    /// left (CR 608.2h). "Target planeswalker you control deals damage
    /// equal to its loyalty to ..." (Compel Brutality).
    TargetLoyalty(usize),
    /// The counters of every kind on the `n`th target, last known
    /// information once it has left (CR 608.2h): "You gain life equal to
    /// the number of counters on it." (Flay Essence).
    TargetCounters(usize),
    /// Your life total.
    Life,
    /// Your speed (CR 702.179: "where X is your speed"; 0 with none).
    Speed,
    /// N times another count ("2 life for each creature you control").
    Times(u32, Box<CountExpr>),
    /// Another count divided by `by`, rounded down or (`up`) up: "half the
    /// number of artifacts you control, rounded down" (CR 107.1a), "for
    /// every seven cards in your graveyard".
    Divided {
        by: u32,
        up: bool,
        inner: Box<CountExpr>,
    },
    /// Cards in all graveyards, all or matching the filter ("the number of
    /// cards named ~ in all graveyards").
    CardsInAllGraveyards(Option<ObjFilter>),
    /// N plus another count ("2 plus the number of cards named ~ in your
    /// graveyard").
    Plus(u32, Box<CountExpr>),
    /// Objects the resolution moved `verb`'s way that match the filter
    /// ("for each enchantment destroyed this way", "draw that many
    /// cards" after a discard), judged as they last existed.
    ThisWay(ThisWay, Option<ObjFilter>),
    /// Life the resolution made players lose ("You gain life equal to the
    /// life lost this way").
    LifeLostThisWay,
    /// "the chosen number": the number chosen earlier in the resolution
    /// (`ChoiceKind::Number`), 0 with none.
    ChosenNumber,
    /// The objects the most recent group of this resolution denoted ("You
    /// gain 1 life for each of those creatures"; `Recipient::ThoseObjects`).
    ThoseObjects,
    /// Counters of a kind on the triggering object, as it last existed
    /// once it has left (CR 608.2h): "Whenever a creature you control with
    /// a +1/+1 counter on it leaves the battlefield, create a Mutagen token
    /// for each +1/+1 counter on it."
    TriggerCounters(CounterKind),
    /// Creatures blocking the triggering object, or else the source ("for
    /// each creature blocking it"), less `beyond` ("beyond the first").
    BlockingIt { beyond: u32 },
    /// The `n`th target's mana value ("where X is its mana value"), last
    /// known information once it has left (CR 608.2h).
    TargetManaValue(usize),
    /// The mana value of the resolution's card ("that card's mana value":
    /// a card revealed this way, `Effect::RevealTop`), last known
    /// information once it has moved; 0 with none.
    CardManaValue,
    /// The power or toughness of the resolution's card, as
    /// `CardManaValue` ("you draw cards equal to its power and you gain
    /// life equal to its toughness" after "reveal the top card of your
    /// library", Nissa's Revelation, Sapling of Colfenor).
    CardStat(Stat),
    /// The greatest power among battlefield permanents matching the
    /// filter ("the greatest power among creatures you control"); 0 with
    /// none.
    GreatestPower(ObjFilter),
    /// Different names among battlefield permanents matching the filter
    /// ("the number of differently named lands you control"); a nameless
    /// face-down permanent adds none.
    DifferentlyNamed(ObjFilter),
    /// The most battlefield permanents matching the filter that share one
    /// name ("eight or more artifacts with the same name as one another",
    /// Mechanized Production); a nameless face-down permanent counts with
    /// none.
    MostSameNamed(ObjFilter),
    /// Devour (CR 702.82c): the permanents the source devoured matching
    /// the filter, as they last existed ("for each creature it devoured",
    /// "the number of Goblins it devoured").
    Devoured(ObjFilter),
    /// The number of creatures in your party (CR 700.8): up to one each
    /// matching these four filters (Cleric, Rogue, Warrior, Wizard
    /// creatures you control), as many as can be assigned.
    Party(Box<[ObjFilter; 4]>),
    /// The greatest mana value among permanents you control.
    GreatestManaValue,
    /// The other instant and sorcery spells you've cast this turn (not
    /// the source or triggering spell itself); with `before`, only those
    /// cast before it ("copy it for each other instant and sorcery spell
    /// you've cast before it this turn").
    OtherInstantSorceryCast { before: bool },
    /// The instant and sorcery spells you've cast this turn ("This spell
    /// costs {U} less to cast for each instant and sorcery spell you've
    /// cast this turn.", Demilich).
    InstantSorceryCastThisTurn,
    /// The source's toughness ("where X is its toughness").
    SourceToughness,
    /// Colors among permanents you control (vivid).
    ColorsAmongPermanents,
    /// Cards in your opponents' graveyards, all or matching the filter.
    CardsInOpponentsGraveyards(Option<ObjFilter>),
    /// Opponents you're attacking: those a creature you control is
    /// attacking (CR 506.2).
    OpponentsAttacked,
    /// Converge: the number of colors of mana spent to cast the source
    /// (CR 601.2h).
    SpentColors,
    /// "for each creature that convoked it" (CR 702.51c): the creatures
    /// tapped to convoke the source's spell.
    Convoked,
    /// "for each time it was kicked": how many times the source's
    /// multikicker cost was paid (CR 702.33d).
    TimesKicked,
    /// "the number of times this creature has mutated" (CR 702.140d):
    /// how many mutating creature spells have merged with the source.
    TimesMutated,
    /// "for each {E} paid this way": the energy the resolution's "pay any
    /// amount of {E}" paid (its X).
    EnergyPaid,
    /// The mana from Treasures spent to cast the source ("for each mana
    /// from a Treasure spent to cast it").
    SpentTreasure,
    /// The mana from Caves spent to cast the source ("for each mana from a
    /// Cave spent to cast it", Bat Colony).
    SpentCave,
    /// "the amount of {S} spent to cast this spell" (CR 107.4h, 601.2h):
    /// the mana snow permanents made while the source was paid for.
    SpentSnow,
    /// "the amount of mana spent to cast it" (CR 601.2h): all the mana
    /// paid to cast the source, X included.
    SpentTotal,
    /// "the amount of mana spent to cast that spell": the spell that
    /// triggered the ability ("Whenever you cast an instant or sorcery
    /// spell"); 0 for one not cast.
    ThatSpellSpent,
    /// "the number of times that spell was kicked" (Rumbling
    /// Aftershocks): the triggering spell's kicks (CR 702.33d); 0 for
    /// one not cast.
    ThatSpellKicks,
    /// "for each color of mana spent to cast that spell".
    ThatSpellSpentColors,
    /// The X of the spell that triggered the ability ("Whenever you cast a
    /// spell with {X} in its mana cost, look at the top X cards", CR
    /// 107.3m); 0 once it has left the stack.
    ThatSpellX,
    /// "the number of times you chose a mode for that spell" (Riku of Many
    /// Paths, CR 700.2): how many modes the triggering spell's chosen set
    /// is made of, a mode chosen twice counted twice; 0 for a spell with
    /// no modes or no mode chosen.
    ModesChosen,
    /// "the number of times this ability has resolved this turn" (Bronze
    /// Cudgels): counting this time (`GameState::resolution_number`).
    TimesResolved,
    /// "create that many ..." after "a spell with one or more blue mana
    /// symbols in its mana cost" (Namor the Sub-Mariner): the symbols of
    /// these colors in the triggering spell's mana cost (CR 107.4, a hybrid
    /// or Phyrexian symbol counted once).
    ThatSpellSymbols(crate::mana::ColorSet),
    /// The votes the resolution's vote (`Effect::Vote`) gave its `n`th
    /// choice ("for each sprout vote").
    Votes(u8),
    /// The greatest power among cards in your graveyard matching the
    /// filter ("the greatest power among creature cards in your
    /// graveyard"); 0 with none.
    GreatestPowerInGraveyard(ObjFilter),
    /// A characteristic of the triggering object ("When enchanted creature
    /// dies, its controller loses life equal to its toughness"), as it
    /// last existed once it has left (CR 608.2h).
    TriggerStat(Stat),
    /// A characteristic of what the source is attached to ("It deals
    /// damage to you equal to its power" of enchanted creature).
    AttachedStat(Stat),
    /// A characteristic of the first object the resolution, or its costs,
    /// moved `verb`'s way ("life equal to the sacrificed creature's
    /// toughness", "sacrifices a creature, then gains life equal to that
    /// creature's toughness"), as it last existed (CR 608.2h). With
    /// `greatest`, the greatest among all of them ("the greatest mana value
    /// among cards discarded this way", Ill-Timed Explosion; 0 with none).
    MovedStat {
        verb: ThisWay,
        stat: Stat,
        #[serde(default)]
        greatest: bool,
        /// The sum over all of them ("where X is their total power",
        /// Kylox, Visionary Inventor; negative values count as 0, CR
        /// 107.1b).
        #[serde(default)]
        total: bool,
    },
    /// Cards in the hand of the `n`th target player ("the number of cards
    /// in that player's hand").
    TargetHand(usize),
    /// The greatest toughness among battlefield permanents matching the
    /// filter; 0 with none.
    GreatestToughness(ObjFilter),
    /// The greatest power or toughness, whichever is greater, among
    /// battlefield permanents matching the filter ("the greatest power
    /// and/or toughness among other creatures you control", Freelance
    /// Muscle); 0 with none. Resolving effects only.
    GreatestPowerOrToughness(ObjFilter),
    /// One count plus another ("the number of creatures on the battlefield
    /// plus the number of artifacts on the battlefield").
    Sum(Box<CountExpr>, Box<CountExpr>),
    /// The damage the resolution has dealt (CR 120.3), or of it the
    /// excess (CR 120.4a: beyond lethal damage to a creature, beyond its
    /// loyalty to a planeswalker): "You gain life equal to the damage
    /// dealt this way", "the excess damage dealt this way".
    DamageThisWay { excess: bool },
    /// The mana value of the card the resolution's discover exiled and
    /// cast or put into its controller's hand (CR 701.57a): "the
    /// discovered card's mana value" (Hit the Mother Lode); `u32::MAX`
    /// with none (so "is less than 10" fails).
    DiscoveredMv,
    /// The spells and abilities the resolution countered: "for each spell
    /// and ability countered this way" (Glen Elendra's Answer).
    CounteredThisWay,
    /// Card types among cards in all graveyards (Tarmogoyf; CR 205.2a).
    CardTypesInAllGraveyards,
    /// Counters of a kind on the source ("the number of +1/+1 counters on
    /// this creature", "for each scream counter on this Aura"), as it last
    /// existed on the battlefield once it has left (CR 608.2h: "When this
    /// creature dies, ... the number of +1/+1 counters on this creature").
    SourceCounters(CounterKind),
    /// Cards, all or matching the filter, in the graveyard of the
    /// controller of what the source is attached to ("Enchanted creature
    /// gets -X/-X, where X is the number of creature cards in its
    /// controller's graveyard"); 0 unattached.
    HostGraveyard(Option<ObjFilter>),
    /// Cards, all or matching the filter, in the defending player's
    /// graveyard ("where X is the number of creature cards in defending
    /// player's graveyard", Animus of Night's Reach): the player the
    /// triggering attacker attacks (a planeswalker's controller), else
    /// the controller's opponent.
    DefendingGraveyard(Option<ObjFilter>),
    /// Permanents matching the filter that the controller of what the
    /// source is attached to controls, that one excluded ("as long as its
    /// controller controls no other creatures", Predator's Gambit); 0
    /// unattached.
    HostControllerOthers(ObjFilter),
    /// Devotion (CR 700.5): the mana symbols of these colors among the
    /// mana costs of permanents you control ("your devotion to green");
    /// a hybrid symbol of two of them counts once (CR 700.5a). Also
    /// chroma's "the number of red mana symbols in the mana costs of
    /// permanents you control".
    Devotion(ColorSet),
    /// "your devotion to that color" (Nykthos, Shrine to Nyx; CR 700.5):
    /// devotion to the color the resolution chose ("Choose a color. Add
    /// an amount of mana of that color equal to ..."), else the source's
    /// chosen color; 0 with none.
    DevotionChosen,
    /// "the amount of unspent mana you have" (CR 106.4: the mana in the
    /// controller's pool, restricted mana included); with a color, "for
    /// each unspent green mana you have" (Omnath, Locus of Mana).
    UnspentMana(Option<crate::mana::Color>),
    /// "for each {U}{U} spent to cast it" (Bladecoil Serpent, CR 601.2h):
    /// the mana of this color spent to cast the source, halved, rounded
    /// down.
    SpentPairs(crate::mana::Color),
    /// Card types among cards in your graveyard (CR 205.2a; Nethergoyf).
    CardTypesInGraveyard,
    /// Counters of every kind on the source ("the number of counters on
    /// Savanti Romero"), as it last existed on the battlefield once it
    /// has left (CR 608.2h).
    SourceAllCounters,
    /// 2 to the power of the source's X ("draws 2ˣ cards"), capped so it
    /// fits.
    TwoToX,
    /// Opponents who have more cards in hand than you.
    OpponentsMoreCards,
    /// Opponents who have at most this many cards in hand ("for each
    /// opponent who has one or fewer cards in hand", Bandit's Talent).
    OpponentsHandAtMost(u32),
    /// The total power, toughness, or mana value of the battlefield
    /// permanents matching the filter ("the total power of creatures you
    /// control"): the values as they are, negative ones included, and 0
    /// if the sum is negative (CR 107.1b).
    Total(Stat, ObjFilter),
    /// Cards exiled with the source (CR 607.2a), all or matching the
    /// filter, still in exile ("for each card exiled with this
    /// enchantment").
    ExiledWith(Option<ObjFilter>),
    /// "the last chosen card" (Koh, the Face Stealer): the card exiled with
    /// the source its "Choose a creature card exiled with ~" chose last
    /// (`LinkedExile::chosen`), still in exile. Only in
    /// `Modification::AddActivatedOf`, where it grants the card's triggered
    /// abilities too ("has all activated and triggered abilities of the
    /// last chosen card").
    LastChosen,
    /// "the mana value of the exiled card" (Skyclave Apparition): the
    /// total mana value of the cards the source's linked ability exiled
    /// (`Recipient::ExiledCard`), still in exile (its ruling: the sum for
    /// several); 0 with none.
    ExiledCardManaValue,
    /// The total power, toughness, or mana value of the cards exiled with
    /// the source still in exile, as printed (CR 607.2a, 702.167c:
    /// "Mastercraft Raptor's power is equal to the total power of the
    /// exiled cards used to craft it"); 0 with none.
    ExiledStat(Stat),
    /// The number of colors among the cards exiled with the source still
    /// in exile, face-up ones as printed ("the number of colors among the
    /// exiled cards used to craft it", Sunbird Effigy).
    ExiledColors,
    /// Cards you own in exile, all or matching the filter ("the number of
    /// cards you own in exile"); with `graveyard`, and in your graveyard
    /// too ("for each creature card you own in exile and in your
    /// graveyard").
    CardsInExile {
        filter: Option<ObjFilter>,
        graveyard: bool,
        /// "the total mana value of cards you own in exile" (Ashiok,
        /// Wicked Manipulator): their mana values summed, a face-down
        /// card's 0 (CR 708.2), rather than the cards counted.
        #[serde(default)]
        mana_value: bool,
    },
    /// `n` minus the count, at least 0: "if you have fewer than ten cards
    /// in hand, draw cards equal to the difference".
    Difference(u32, Box<CountExpr>),
    /// Cards in the library of the `n`th target player ("Target opponent
    /// mills half their library, rounded down").
    TargetLibrary(usize),
    /// The greatest mana value among battlefield permanents matching the
    /// filter ("the greatest mana value among artifacts you control"); 0
    /// with none.
    GreatestManaValueOf(ObjFilter),
    /// The greatest mana value among cards in your graveyard, all or
    /// matching the filter ("the greatest mana value among cards in your
    /// graveyard"); 0 with none.
    GreatestManaValueInGraveyard(Option<ObjFilter>),
    /// The greater of `n` and the count: "equal to 2 or the greatest
    /// power among Dinosaurs you control, whichever is greater".
    AtLeast(u32, Box<CountExpr>),
    /// The colors of the spell that triggered the ability ("for each of
    /// that spell's colors"), as it last existed once it has left the
    /// stack (CR 608.2h).
    ThatSpellColors,
    /// The damage dealt to the source this turn ("where X is the amount of
    /// damage dealt to it this turn" of a creature that died): the damage
    /// marked on it, as it last existed on the battlefield (CR 120.6).
    SourceDamage,
    /// The triggering event's amount as a count ("where X is the amount of
    /// damage dealt", Kotis, the Fangkeeper): `Num::ThatMuch`'s value.
    TriggerAmount,
    /// The colors of the `n`th target ("for each of its colors"), as it
    /// last existed once it has left (CR 608.2h).
    TargetColors(usize),
    /// The mana spent to cast the `n`th target, a spell (CR 601.2h; "the
    /// amount of mana spent to cast that spell" after "Counter target
    /// spell", Mana Sculpt): 0 for a spell not cast. While a card with it
    /// is in the game every cast records what was spent.
    TargetSpent(usize),
    /// The turn's count of a kind of event ("the life you've lost this
    /// turn", "the amount of life you gained this turn", "for each
    /// opponent who lost life this turn"; `GameState::turn_count`).
    Happened(TurnCount),
    /// A turn count judged for another player than the ability's
    /// controller: the `n`th target player ("the number of cards that were
    /// put into target player's graveyard from their library this turn"),
    /// or with none the player the ability triggered for ("the number of
    /// noncreature spells they've cast this turn"). Resolving effects
    /// only.
    HappenedTo {
        count: TurnCount,
        target: Option<usize>,
    },
    /// The count less `n`, at least 0 ("for each spell you've cast this
    /// turn other than the first").
    Less(u32, Box<CountExpr>),
    /// Different mana values among the battlefield permanents matching
    /// the filter ("for each different mana value among nonland
    /// permanents you control"), or (`graveyard`) among the cards in your
    /// graveyard matching it, every card with none ("the number of
    /// different mana values among cards in your graveyard"). Resolving
    /// effects only.
    DifferentManaValues {
        filter: Option<ObjFilter>,
        graveyard: bool,
    },
    /// A count of the player a per-player effect is acting on ("each
    /// player discards half the cards in their hand", "any number of
    /// target players each mill half their library"): that player's hand,
    /// library, or life, judged as the effect happens for them
    /// (`ThisWayLog::acting`); 0 outside such an effect.
    Their(PlayerCount),
    /// "for each card in the chosen player's hand" (Nyxathid), "the number
    /// of cards in their hand" (`their`, The Rack: wording only): the
    /// hand of the player the source chose as it entered.
    ChosenHand { their: bool },
    /// Players among those the resolution's last per-player act asked
    /// (`ThisWayLog::asked`) who didn't discard `n` cards matching the
    /// filter this way ("For each opponent who didn't discard two nonland
    /// cards this way, you draw a card."), judged by the discarded cards
    /// as they last existed.
    PlayersDidntDiscard { n: u32, filter: Option<ObjFilter> },
    /// Opponents who controlled an object the resolution moved `verb`'s
    /// way that matches the filter, as it last existed ("For each opponent
    /// who controlled a creature returned this way", Faerie Slumber Party,
    /// CR 608.2h).
    OpponentsControlledThisWay { verb: ThisWay, filter: ObjFilter },
    /// The top card of your library (1, or 0 with an empty library): "this
    /// creature has all activated abilities of that card" (Conspicuous
    /// Snoop, `Modification::AddActivatedOf`), its printed abilities.
    LibraryTop,
    /// Colors among battlefield permanents matching the filter ("for each
    /// color among Allies you control", "the number of colors among other
    /// artifacts you control"; CR 105.2: colorless is not a color).
    ColorsAmong(ObjFilter),
    /// Card types among battlefield permanents matching the filter ("the
    /// number of card types among other nonland permanents you control",
    /// CR 205.2a).
    CardTypesAmong(ObjFilter),
    /// Creature types (CR 205.3m) among battlefield permanents matching
    /// the filter ("the number of creature types among non-Borg creatures
    /// you control", federation): each counted once however many have
    /// it; a changeling counts every creature type the pool knows.
    CreatureTypesAmong(ObjFilter),
    /// Planeswalker types (CR 205.3j) among battlefield permanents
    /// matching the filter ("the number of planeswalker types among
    /// planeswalkers you control", Tam, the Possibility): the subtypes
    /// printed on their cards that aren't noncreature subtypes.
    PlaneswalkerTypesAmong(ObjFilter),
    /// Different color pairs among battlefield permanents matching the
    /// filter that are exactly two colors ("the number of different color
    /// pairs among permanents you control that are exactly two colors",
    /// Niv-Mizzet, Guildpact).
    ColorPairsAmong(ObjFilter),
    /// Opponents who control a permanent matching the filter ("the number
    /// of opponents who control an artifact", Journey On).
    OpponentsControlling(ObjFilter),
    /// Permanents matching the filter that the player a per-player effect
    /// is acting on controls ("deals damage to each player equal to the
    /// number of nonbasic lands that player controls", Sunspine Lynx);
    /// 0 outside such an effect.
    TheirPermanents(ObjFilter),
    /// Unlocked doors among Rooms you control (CR 709.5: "the number of
    /// unlocked doors among Rooms you control", Misty Salon).
    UnlockedDoors,
    /// The creature types of the object the count is read for, at most
    /// `max` ("Each non-Human creature you control gets +1/+1 for each of
    /// its creature types, to a maximum of 10", Diligent Zookeeper): in a
    /// static ability over a group, each creature's own (a changeling has
    /// every creature type, CR 702.73a); elsewhere the source's.
    ItsCreatureTypes(u32),
    /// The count if it is a prime number, else 0 ("you control a prime
    /// number of lands", Zimone, All-Questioning: as a condition, the
    /// count at least 1; "put that many +1/+1 counters" after it, the
    /// count itself).
    Prime(Box<CountExpr>),
    /// Card types among spells you've cast this turn ("for each card type
    /// among spells you've cast this turn"), from the cards cast.
    CardTypesCastThisTurn,
    /// Card types among the cards the resolution moved `verb`'s way ("for
    /// each card type among cards discarded this way"), as they last
    /// existed.
    CardTypesThisWay(ThisWay),
    /// Permanent types (CR 110.4a: artifact, battle, creature, enchantment,
    /// land, planeswalker) among cards in your graveyard.
    PermanentTypesInGraveyard,
    /// Graveyards with at least this many cards in them ("for each
    /// graveyard with seven or more cards in it").
    GraveyardsWithAtLeast(u32),
    /// Counters of a kind (or of every kind, `CounterKind::Any`) on the
    /// battlefield permanents matching the filter ("the number of +1/+1
    /// counters on lands you control").
    CountersAmong(CounterKind, ObjFilter),
    /// Different kinds of counters among the battlefield permanents
    /// matching the filter ("three or more different kinds of counters
    /// among creatures you control").
    CounterKindsAmong(ObjFilter),
    /// Different powers among the battlefield permanents matching the
    /// filter ("for each different power among creatures you control").
    DifferentPowers(ObjFilter),
    /// The greatest number of the battlefield permanents matching the
    /// filter that share a creature type ("the greatest number of
    /// creatures you control that have a creature type in common"; a
    /// changeling shares every one, CR 702.73a).
    SharingCreatureType(ObjFilter),
    /// The difference between the triggering object's power and toughness
    /// ("where X is the difference between its power and toughness"), as
    /// it last existed (CR 608.2h).
    TriggerPtDifference,
    /// "a number of +1/+1 counters on that creature equal to the
    /// difference" between each recipient's power and its base power
    /// (Sovereign Okinec Ahau; `layers::base_power`): judged per
    /// recipient by `Effect::AddCounters`, 0 anywhere else.
    PowerOverBase,
    /// "the difference between the chosen creatures' powers" (Spry and
    /// Mighty): of the first two permanents the resolution chose
    /// (`ThisWayLog::chosen`), as they are now; 0 with fewer.
    ChosenPowerDifference,
    /// "the number of coins that came up heads" after "Flip five coins."
    /// (`Effect::FlipCoins`, CR 705) in the same resolution.
    CoinsHeads,
    /// X of the resolving spell or of the source (CR 107.3), for a count
    /// built on it ("half X, rounded up").
    X,
    /// One count less another: "that many cards minus one", "7 minus the
    /// number of cards in that creature's controller's hand", "20 minus
    /// the highest life total among players". A resolving effect's amount
    /// is at least 0 (CR 107.1b); a static's power or toughness may go
    /// below 0 (Scourge of the Skyclaves' ruling).
    Minus(Box<CountExpr>, Box<CountExpr>),
    /// A fixed number, as one side of `Minus`.
    Const(u32),
    /// The highest life total among players ("20 minus the highest life
    /// total among players"); 0 if it is negative.
    HighestLife,
    /// Cards in your opponents' hands ("for each card in your opponents'
    /// hands").
    CardsInOpponentsHands,
    /// Card types among cards in your opponents' graveyards (CR 205.2a).
    CardTypesInOpponentsGraveyards,
    /// Cards, all or matching the filter, in the hand or (`graveyard`) the
    /// graveyard of the `n`th target player ("the number of cards in that
    /// player's graveyard"), or with `controller` of the `n`th target's
    /// controller, as it last existed (CR 608.2h: "the number of land
    /// cards in that player's graveyard" after "Destroy target land",
    /// "the number of cards in that creature's controller's hand").
    /// Resolving effects only.
    TargetPlayerCards {
        n: usize,
        graveyard: bool,
        controller: bool,
        filter: Option<ObjFilter>,
    },
    /// The players still in the game (CR 102.1), or with `opponents` your
    /// opponents among them (CR 102.2: "the number of opponents you
    /// have", "1 life for each player"). Resolving effects only.
    Players { opponents: bool },
    /// Cards in your library ("the number of cards in your library").
    /// Resolving effects only.
    CardsInLibrary,
    /// The poison counters your opponents have, together ("for each poison
    /// counter your opponents have", CR 122.1f). A poison change bumps the
    /// characteristics cache (`Engine::add_poison_by`), so a static may
    /// read it.
    OpponentsPoison,
    /// The colors of each affected object ("Each other multicolored
    /// creature you control gets +1/+1 for each of its colors", CR 105.2):
    /// in a static ability over a group, each object's own, as layer 5
    /// left them; elsewhere the source's.
    ItsColors,
    /// The mana value of each affected object ("Equipped creature gets
    /// +X/+X, where X is its mana value", Hedron Matrix), as `ItsColors`.
    ItsManaValue,
    /// Counters of a kind on each affected object ("Creatures you don't
    /// control get -1/-1 for each slime counter on them", Toxrill, the
    /// Corrosive), as `ItsColors`.
    ItsCounters(CounterKind),
    /// The mana symbols of these colors in each affected object's mana
    /// cost ("Each creature you control gets +1/+1 for each white mana
    /// symbol in its mana cost", Light from Within; CR 107.4, a hybrid
    /// symbol counting once), as `ItsColors`.
    ItsSymbols(ColorSet),
    /// The other battlefield permanents matching the filter that share a
    /// creature type with each affected object ("for each other creature
    /// on the battlefield that shares at least one creature type with
    /// it", Coat of Arms; CR 205.3m, 702.73a), as `ItsColors`.
    SharesTypeWithIt(ObjFilter),
    /// The cards in the hand of the opponent with the most cards in hand
    /// (Adamaro, First to Desire); 0 with no opponent.
    OpponentMostCards,
    /// The highest life total among your opponents (Malignus); 0 if it is
    /// negative.
    HighestOpponentLife,
    /// The greatest number of battlefield permanents matching the filter
    /// that one player controls ("the greatest number of creatures a
    /// player controls", Investigator's Journal). Resolving effects only.
    MostControlled(ObjFilter),
    /// The mana symbols of these colors in the mana costs of the cards in
    /// your graveyard (chroma, Umbra Stalker; CR 107.4, a hybrid symbol
    /// counting once).
    GraveyardSymbols(ColorSet),
    /// The mana symbols of these colors in the mana cost of the first
    /// object the resolution, or its costs, moved `verb`'s way, as it last
    /// existed ("the number of red mana symbols in the sacrificed
    /// creature's mana cost", Fiery Bombardment; CR 107.4, a hybrid
    /// symbol counting once).
    MovedSymbols { verb: ThisWay, colors: ColorSet },
    /// The mana symbols of these colors in the mana costs of the
    /// resolution's revealed cards ("for each green mana symbol in those
    /// cards' mana costs" after "Reveal any number of cards in your
    /// hand", Phosphorescent Feast).
    RevealedSymbols(ColorSet),
    /// Different mana costs among the cards in your graveyard matching the
    /// filter ("for each different mana cost among nonland cards in your
    /// graveyard", Embodiment of Agonies: {2}{B} and {1}{B}{B} differ).
    /// Resolving effects only.
    DifferentManaCosts(Option<ObjFilter>),
    /// The battlefield permanents matching the filter attached to the
    /// player the source enchants ("the number of Curses attached to
    /// them", Curse of Thirst; CR 303.4). Resolving effects only.
    AttachedToEnchantedPlayer(ObjFilter),
    /// The greatest number of cards one player's own moved `verb`'s way
    /// by the resolution ("the greatest number of cards a player
    /// discarded this way", Whispering Madness: each player's discards are
    /// cards they own). Resolving effects only.
    MostThisWay(ThisWay),
    /// A characteristic of the object the resolution last created or
    /// amassed onto (`EffectCtx::created`; "the amassed Army's power",
    /// Surrounded by Orcs, CR 701.47a); in a reflexive ability ("Amass
    /// Orcs 2. When you do, ..."), the object the ability carries from it.
    /// Resolving effects only.
    CreatedStat(Stat),
}

/// `Effect::RemoveCounters::count` for "remove all -1/-1 counters from
/// it": every counter of the kind (a kind, not `CounterKind::Any`).
pub const REMOVE_ALL: u32 = u32::MAX;

/// `Effect::HandToLibrary::count`: every card in the hand ("put the cards
/// in your hand on the bottom of your library in any order", Mindmoil).
pub const HAND_ALL: u32 = u32::MAX;

/// `Effect::Mill::count`: not a mill but "puts the bottom card of their
/// library into their graveyard" (Cellar Door), that card the
/// resolution's card.
pub const MILL_BOTTOM: u32 = u32::MAX;

/// What `CountExpr::Their` counts of a player.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum PlayerCount {
    /// Cards in their hand.
    Hand,
    /// Cards in their library.
    Library,
    /// Their life total (0 if it is negative).
    Life,
    /// Cards in their graveyard ("each mill cards equal to the number of
    /// cards in their graveyard").
    Graveyard,
    /// The life they've lost this turn ("each opponent loses life equal to
    /// the life that player lost this turn", Gul Dukat, Colonial Prefect;
    /// `TurnEvent::LifeLost`).
    LifeLostThisTurn,
    /// Their poison counters ("that player discards a card for each poison
    /// counter they have", Whispering Specter; CR 122.1f).
    Poison,
    /// The cards they've drawn this turn ("equal to the number of cards
    /// that player has drawn this turn", Molten Psyche; CR 121.1).
    Drawn,
}

impl CountExpr {
    /// `n` if it is a prime number, else 0 (`CountExpr::Prime`).
    #[must_use]
    pub fn prime_or_zero(n: u32) -> u32 {
        let prime = n >= 2 && (2..=n.isqrt()).all(|d| !n.is_multiple_of(d));
        if prime { n } else { 0 }
    }

    /// `n` divided by `by`, rounded down or (`up`) up (CR 107.1a).
    #[must_use]
    pub fn divide(n: u32, by: u32, up: bool) -> u32 {
        let by = by.max(1);
        if up { n.div_ceil(by) } else { n / by }
    }

    /// Whether the count is the cards in a hand, possibly multiplied: a
    /// static that reads it must be re-read as hands change.
    pub fn reads_hand(&self) -> bool {
        match self {
            CountExpr::CardsInHand
            | CountExpr::CardsInOpponentsHands
            | CountExpr::OpponentMostCards
            | CountExpr::ChosenHand { .. } => true,
            // Through a wrapper ("half the highest life total among your
            // opponents, rounded up", Malignus).
            CountExpr::Times(_, inner)
            | CountExpr::Plus(_, inner)
            | CountExpr::Difference(_, inner)
            | CountExpr::Less(_, inner)
            | CountExpr::AtLeast(_, inner)
            | CountExpr::Prime(inner)
            | CountExpr::Divided { inner, .. } => inner.reads_hand(),
            CountExpr::Minus(a, b) | CountExpr::Sum(a, b) => a.reads_hand() || b.reads_hand(),
            _ => false,
        }
    }

    /// Whether the count reads a life total, so a static ability using it
    /// must be recomputed as life totals change (`DefFlags::LIFE_CDA`).
    pub fn reads_life(&self) -> bool {
        match self {
            CountExpr::Life | CountExpr::HighestLife | CountExpr::HighestOpponentLife => true,
            // Through a wrapper ("half the highest life total among your
            // opponents, rounded up", Malignus).
            CountExpr::Times(_, inner)
            | CountExpr::Plus(_, inner)
            | CountExpr::Difference(_, inner)
            | CountExpr::Less(_, inner)
            | CountExpr::AtLeast(_, inner)
            | CountExpr::Prime(inner)
            | CountExpr::Divided { inner, .. } => inner.reads_life(),
            CountExpr::Minus(a, b) | CountExpr::Sum(a, b) => a.reads_life() || b.reads_life(),
            _ => false,
        }
    }

    /// Whether the count reads tapped state ("for each untapped permanent
    /// your opponents control", Copperhoof Vorrac), so a static ability
    /// using it must be recomputed as permanents tap
    /// (`DefFlags::TAP_STATIC`).
    pub fn reads_tapped(&self) -> bool {
        match self {
            CountExpr::Permanents(f) => f.tapped.is_some(),
            CountExpr::Times(_, c)
            | CountExpr::Plus(_, c)
            | CountExpr::Difference(_, c)
            | CountExpr::Less(_, c)
            | CountExpr::AtLeast(_, c) => c.reads_tapped(),
            CountExpr::Divided { inner, .. } => inner.reads_tapped(),
            CountExpr::Sum(a, b) | CountExpr::Minus(a, b) => a.reads_tapped() || b.reads_tapped(),
            _ => false,
        }
    }

    /// Whether the count reads cards in exile ("the number of instant and
    /// sorcery cards you own in exile and in your graveyard", Crackling
    /// Drake; "cards exiled with it"), so a static ability using it must
    /// be recomputed as cards enter or leave exile
    /// (`DefFlags::EXILE_STATIC`).
    pub fn reads_exile(&self) -> bool {
        match self {
            CountExpr::CardsInExile { .. }
            | CountExpr::ExiledWith(_)
            | CountExpr::ExiledStat(_)
            | CountExpr::ExiledColors
            | CountExpr::ExiledCardManaValue
            | CountExpr::LastChosen
            | CountExpr::ThoseStillExiled => true,
            CountExpr::Times(_, c)
            | CountExpr::Plus(_, c)
            | CountExpr::Difference(_, c)
            | CountExpr::Less(_, c)
            | CountExpr::AtLeast(_, c)
            | CountExpr::Prime(c) => c.reads_exile(),
            CountExpr::Divided { inner, .. } => inner.reads_exile(),
            CountExpr::Sum(a, b) | CountExpr::Minus(a, b) => a.reads_exile() || b.reads_exile(),
            _ => false,
        }
    }

    /// Whether the count reads the turn's history, so a static ability
    /// using it must be recomputed as that changes (`history_static`).
    pub fn reads_history(&self) -> bool {
        match self {
            CountExpr::Happened(_) | CountExpr::HappenedTo { .. } => true,
            CountExpr::Times(_, c)
            | CountExpr::Plus(_, c)
            | CountExpr::Difference(_, c)
            | CountExpr::Less(_, c)
            | CountExpr::AtLeast(_, c) => c.reads_history(),
            CountExpr::Divided { inner, .. } => inner.reads_history(),
            CountExpr::Sum(a, b) | CountExpr::Minus(a, b) => a.reads_history() || b.reads_history(),
            _ => false,
        }
    }
}

impl CountExpr {
    /// Whether a static ability can read this count (`layers::per_count`):
    /// the rest exist only while an effect resolves (its targets, what it
    /// did) and read 0 in a static ability, so the card language rejects
    /// them there.
    #[must_use]
    #[allow(clippy::too_many_lines)] // one arm per count
    pub fn in_static(&self) -> bool {
        match self {
            // The card language keeps the rest (your draws, discards, life
            // lost, spells cast, attackers, deaths) for a resolving effect.
            CountExpr::Happened(c) => {
                matches!(
                    (c.kind, c.who),
                    (
                        TurnEvent::LifeGained
                            | TurnEvent::Sacrificed
                            | TurnEvent::CreatureEntered
                            | TurnEvent::CreatureLeft,
                        _
                    ) | (TurnEvent::Attacked, TurnWho::Anyone)
                        | (TurnEvent::Drew, TurnWho::You)
                        | (TurnEvent::LifeLost, TurnWho::Opponent)
                ) && c.filter.is_none()
            }
            CountExpr::Sum(a, b) | CountExpr::Minus(a, b) => a.in_static() && b.in_static(),
            CountExpr::Plus(_, c)
            | CountExpr::Times(_, c)
            | CountExpr::Difference(_, c)
            | CountExpr::Less(_, c)
            | CountExpr::AtLeast(_, c)
            | CountExpr::Prime(c) => c.in_static(),
            CountExpr::Divided { inner, .. } => inner.in_static(),
            CountExpr::Permanents(_)
            | CountExpr::Domain
            | CountExpr::ColorsAmongPermanents
            | CountExpr::CardsInGraveyard(_)
            | CountExpr::CardsInAllGraveyards(_)
            | CountExpr::CardsInOpponentsGraveyards(_)
            | CountExpr::SourceCounters(_)
            | CountExpr::HostGraveyard(_)
            | CountExpr::HostControllerOthers(_)
            | CountExpr::CardTypesInAllGraveyards
            | CountExpr::GreatestPowerInGraveyard(_)
            | CountExpr::GreatestManaValue
            | CountExpr::GreatestManaValueOf(_)
            | CountExpr::GreatestManaValueInGraveyard(_)
            | CountExpr::Devotion(_)
            | CountExpr::UnspentMana(_)
            | CountExpr::CardsInHand
            | CountExpr::CardTypesInGraveyard
            | CountExpr::SourceAllCounters
            | CountExpr::OpponentsMoreCards
            | CountExpr::OpponentsHandAtMost(_)
            | CountExpr::ExiledWith(_)
            | CountExpr::ExiledStat(_)
            | CountExpr::ExiledColors
            | CountExpr::LastChosen
            | CountExpr::CardsInExile { .. }
            | CountExpr::Speed
            | CountExpr::ColorsAmong(_)
            | CountExpr::CardTypesAmong(_)
            | CountExpr::CreatureTypesAmong(_)
            | CountExpr::PlaneswalkerTypesAmong(_)
            | CountExpr::ColorPairsAmong(_)
            | CountExpr::UnlockedDoors
            | CountExpr::DifferentlyNamed(_)
            | CountExpr::MostSameNamed(_)
            | CountExpr::ItsCreatureTypes(_)
            | CountExpr::PermanentTypesInGraveyard
            | CountExpr::GraveyardsWithAtLeast(_)
            | CountExpr::CountersAmong(..)
            | CountExpr::CounterKindsAmong(_)
            | CountExpr::SharingCreatureType(_)
            | CountExpr::OpponentsPoison
            | CountExpr::ItsColors
            | CountExpr::ItsManaValue
            | CountExpr::ItsCounters(_)
            | CountExpr::ItsSymbols(_)
            | CountExpr::SharesTypeWithIt(_)
            | CountExpr::OpponentMostCards
            | CountExpr::HighestOpponentLife
            | CountExpr::GraveyardSymbols(_)
            | CountExpr::Const(_)
            | CountExpr::HighestLife
            | CountExpr::CardsInOpponentsHands
            | CountExpr::CardTypesInOpponentsGraveyards
            | CountExpr::ChosenHand { .. }
            // "for each creature in your party" (Ravager's Mace): the
            // creature types as layer 4 left them.
            | CountExpr::Party(_)
            | CountExpr::Life => true,

            // Total power and toughness would read the characteristics
            // being computed; total mana value does not.
            CountExpr::Total(stat, _) => *stat == Stat::ManaValue,
            CountExpr::TwoToX
            | CountExpr::SourcePower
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
            | CountExpr::DamageThisWay { .. }
            | CountExpr::DiscoveredMv
            | CountExpr::CounteredThisWay
            | CountExpr::Players { .. }
            | CountExpr::CardsInLibrary
            | CountExpr::MostControlled(_)
            | CountExpr::DifferentManaCosts(_)
            | CountExpr::AttachedToEnchantedPlayer(_)
            | CountExpr::MostThisWay(_)
            | CountExpr::CreatedStat(_)
            | CountExpr::ThoseStillExiled => false,
        }
    }
}

/// A characteristic a count reads from an object.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Stat {
    Power,
    Toughness,
    /// CR 202.3: on the stack, X is its chosen value (CR 202.3e).
    ManaValue,
}

/// Where a spell countered this way goes (CR 701.5a: its owner's
/// graveyard unless the effect says otherwise).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum CounteredTo {
    #[default]
    Graveyard,
    /// "exile it instead of putting it into its owner's graveyard".
    Exile,
    /// "put it on top of its owner's library instead of into that
    /// player's graveyard".
    LibraryTop,
    /// "If the spell is countered this way, exile it with three time
    /// counters on it instead of putting it into its owner's graveyard. If
    /// it doesn't have suspend, it gains suspend." (Delay, CR 702.62).
    Suspended(u32),
    /// "If a permanent spell is countered this way, exile it instead of
    /// putting it into its owner's graveyard." (Thranduil's Decree): only
    /// a permanent spell; the exiled card is the resolution's card ("that
    /// card").
    ExilePermanent,
    /// "If that spell is countered this way, put it into its owner's hand
    /// instead of into that player's graveyard." (Remand).
    Hand,
    /// "If that spell is countered this way, put that card on your choice
    /// of the top or bottom of its owner's library instead of into that
    /// player's graveyard." (Hinder): the countering effect's controller
    /// chooses.
    LibraryTopOrBottom,
}

/// Which cards an `Effect::PutCard` moves.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum CardSet {
    /// The resolution's card ("it", "that card").
    It,
    /// Every card revealed this way ("all cards revealed this way").
    Revealed,
    /// The revealed cards but the resolution's card ("all other cards
    /// revealed this way").
    OtherRevealed,
    /// The resolution's card unless the controller chose to cast it this
    /// way ("Put the exiled card into your hand if it wasn't cast this
    /// way.": no cast of it is waiting, `ExileCasts::pending`).
    ItUnlessCast,
    /// The cards the resolution exiled still in exile, but those chosen to
    /// be cast as it finishes ("Then put the rest of the exiled cards into
    /// your hand.", Portent of Calamity).
    RestOfExiled,
}

/// Where an `Effect::PutCard` moves cards.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum CardDest {
    /// Its owner's hand.
    Hand,
    /// Its owner's graveyard.
    Graveyard,
    /// The battlefield under the effect's controller's control (CR
    /// 110.2a).
    Battlefield { tapped: bool },
    /// The bottom of its owner's library, in the order revealed ("in any
    /// order": the engine keeps it).
    LibraryBottom,
}

/// `Effect::Dig::field`: when a card taken may be put onto the battlefield
/// under the controller's control instead of into the hand, the
/// controller choosing (Whiskervale Forerunner, Break Out).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct DigField {
    /// "if it's your turn": a pooled condition (`CardPool::condition`),
    /// judged as the card would be put.
    pub cond: Option<u16>,
    /// "If that card has mana value 2 or less": its printed mana value.
    pub max_mv: Option<u8>,
    /// "and it gains haste until end of turn".
    pub haste: bool,
}

/// `Effect::Dig::per`: the take is at most one card for each card type or
/// color, the player saying which one a card of several stands for.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum DigPer {
    /// "For each card type, you may exile a card of that type from among
    /// them." (Portent of Calamity; CR 205.2a: the nine card types).
    CardType,
    /// "For each of those colors, you may exile a card of that color from
    /// among the revealed cards." after "X is the number of colors among
    /// permanents you control" (Sanar, Innovative First-Year): the colors
    /// among the controller's permanents as the dig happens.
    YourPermanentsColor,
}

/// Where `Effect::DigSplit` puts one of the cards looked at: its owner's
/// hand, graveyard, the top or bottom of its library, or exile.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum SplitDest {
    Hand,
    Graveyard,
    Top,
    Bottom,
    Exile,
}

/// What `Effect::Cloak` cloaks.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum CloakFrom {
    /// A card the controller chooses from their hand.
    Hand,
    /// Any number of face-up creatures the controller controls with
    /// disguise (CR 702.168), chosen, exiled, then cloaked: the cards that
    /// reached exile.
    Disguised,
}

/// Where in its owner's library an object is put.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum LibraryPlace {
    Top,
    Bottom,
    /// "second from the top" is `FromTop(2)` (CR 401.7 for a library
    /// with fewer cards: it goes on the bottom).
    FromTop(u8),
    /// "on their choice of the top or bottom of their library": the
    /// owner chooses.
    TopOrBottom,
    /// "into their library second from the top or on the bottom": the
    /// owner chooses.
    FromTopOrBottom(u8),
    /// "on your choice of the top or bottom of its owner's library" (Not
    /// Forgotten, Arashin Sovereign): the effect's controller chooses.
    ChosenTopOrBottom,
    /// "shuffles it into their library" (CR 701.24).
    Shuffle,
    /// "just beneath the top X cards of that library, where X is the
    /// number of Plains you control" (Quarry Colossus): `FromTop` of the
    /// count plus one, counted as the effect happens.
    BeneathTop(Num),
}

/// A card's physical layout (CR 709 split, 712 double-faced, 715
/// adventurer, 722 preparation). `ModalDfc`'s face is its back face (CR
/// 712.3), which may be cast or played instead of the front (CR 712.11b,
/// 712.12). `Omen` is an adventurer whose spell is
/// shuffled into its owner's library as it resolves instead of exiled.
/// `Prepare`'s face is its prepare spell (CR 722.2a): never cast itself,
/// only copies of it while the permanent is prepared (CR 722.3). `Flip`'s
/// face is its flipped half (CR 710.1b), with the card's mana cost (CR
/// 710.1c): `Effect::Flip` turns the permanent to it, for good.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Normal,
    Adventure,
    Omen,
    Transform,
    Split,
    Prepare,
    ModalDfc,
    Flip,
}

/// A restriction on how this creature blocks or is blocked.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum BlockRule {
    /// "can't be blocked by Walls".
    NotBy(ObjFilter),
    /// "can't be blocked except by creatures with flying".
    OnlyBy(ObjFilter),
    /// "can't be blocked by more than one creature".
    AtMostOne,
    /// "can block only creatures with flying".
    BlocksOnly(ObjFilter),
    /// "can't block creatures with flying".
    CantBlock(ObjFilter),
    /// "Creatures with power less than this creature's power can't block
    /// it." (judged as blockers are declared, CR 509.1b).
    NotByLesserPower,
    /// "This creature can't be blocked by creatures with greater power."
    /// (Prehistoric Pet; judged as blockers are declared, CR 509.1b).
    NotByGreaterPower,
    /// "can't be blocked except by three or more creatures" (CR 509.1b,
    /// like menace's two).
    MinBlockers(u8),
    /// "can block creatures with shadow as though it had shadow" (`had`)
    /// or "... as though they didn't have shadow" (CR 702.28b): shadow
    /// doesn't stop it blocking.
    BlocksShadow { had: bool },
    /// "can block creatures with landwalk abilities as though they didn't
    /// have those abilities" (CR 702.14b).
    BlocksLandwalk,
    /// "can block an additional seven creatures each combat" (CR 509.1a).
    BlocksAdditional(u8),
    /// "can block Dragons as though it had reach" (Dragon Hunter, CR
    /// 702.17b): flying doesn't stop it blocking a matching attacker.
    BlocksAsReach(ObjFilter),
}

/// A duration other than "until end of turn" for the continuous effects
/// an `Effect::Lasting` creates (CR 611.2b).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Lasting {
    /// "until your next turn": ends as its controller's next turn begins.
    YourNextTurn,
    /// "for as long as this creature remains on the battlefield".
    SourceOnBattlefield,
    /// "for as long as it remains tapped": each affected object, while it
    /// stays tapped.
    WhileTapped,
    /// "for as long as you control this creature".
    YouControlSource,
    /// "for as long as this creature remains tapped": while the source
    /// stays a tapped permanent (Phyrexian Gremlins).
    SourceTapped,
    /// "until this card is cast from exile" (an ability activated from the
    /// hand that exiled its card as a cost): while that card stays in
    /// exile.
    UntilCastFromExile,
    /// No duration at all ("That token gains haste.", "It gains
    /// \"...\"" from a resolving spell or ability): the effect lasts as
    /// long as the object it affects (CR 611.2a, 400.7).
    Forever,
    /// "until end of combat", "this combat" (CR 500.5a, 511.2): ends as
    /// the combat phase ends (or with the turn, if it has no combat).
    EndOfCombat,
    /// "until the end of your next turn": only a delayed trigger takes it
    /// ("Until the end of your next turn, whenever you cast a spell, ...",
    /// `crate::state::DelayedUntil::EndOfYourNextTurn`).
    EndOfYourNextTurn,
    /// "for as long as that land has a blight counter on it": each
    /// affected permanent, while it has a counter of that kind (Ultima,
    /// Origin of Oblivion).
    WhileCounter(CounterKind),
    /// "for as long as that Aura is attached to it" (Eriette, the
    /// Beguiler): after an `TriggerSpec::AuraAttachedTo` trigger, while the
    /// Aura stays attached to the triggering permanent.
    WhileAttached,
    /// "for as long as that creature is enchanted" (Rootwater Matriarch):
    /// each affected permanent, while an Aura is attached to it (CR
    /// 303.4).
    WhileEnchanted,
}

/// How long cards exiled by an impulse effect stay playable.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum PlayUntil {
    /// "this turn", "until end of turn" (CR 514.2).
    ThisTurn,
    /// "until the end of your next turn".
    EndOfYourNextTurn,
    /// "until your next end step": until the controller's next end step
    /// begins.
    YourNextEndStep,
    /// "You may play them." with no duration (Runestone Caverns): for as
    /// long as the card stays in exile.
    Forever,
    /// "You may play that card for as long as you control Lightning": while
    /// the source stays on the battlefield under the player's control
    /// (the same object, CR 400.7).
    WhileYouControlSource,
    /// "Until your next turn, players may play cards they exiled this
    /// way" (Memory Vessel): until the effect's controller's next turn
    /// begins (CR 611.2b; `PlayableExile::own_ends` holds that player's
    /// index).
    UntilYourNextTurn,
    /// "You may play that card until you exile another card with this
    /// creature." (Superior Foes of Spider-Man; CR 607.2a): the card is
    /// linked to the source, and the permission ends when the source's
    /// abilities exile another card (`link_exile`). It doesn't end when
    /// the source leaves the battlefield.
    UntilAnotherExiled,
    /// "During any turn you put a lore counter on this Saga, you may play
    /// that card." (Summon: Brynhildr): only during a turn its controller
    /// has put a lore counter on the source (the same object, CR 400.7;
    /// `GameState::lore_put_this_turn`); it ends once the source has left
    /// the battlefield.
    LoreCounterTurns,
    /// "During your next turn, you may play that card." (Galvanic Relay):
    /// only during its controller's next turn, not the rest of this one
    /// (`PlayableExile::own_ends` counts down as for
    /// `EndOfYourNextTurn`; playable while it is 1 and the player is
    /// active).
    DuringYourNextTurn,
}

/// The rest of a permission to play the cards exiled with a permanent
/// (`AbilityDef::PlayExiled`, CR 601.3, 607.2a).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // each is one printed rider
pub struct PlayExiledMore {
    /// "Mana of any type can be spent to cast those spells." (CR 609.4b).
    pub spend: SpendAs,
    /// "... and you may cast them as though they had flash" (CR 702.8a).
    pub flash: bool,
    /// "As long as there are seven or more cards in your graveyard, ...":
    /// a pool condition judged for the permanent whenever the card could
    /// be played (CR 611.3a).
    pub condition: Option<u16>,
    /// "If you cast a spell this way, that creature enters with a finality
    /// counter on it." (CR 122.1h).
    pub finality: bool,
    /// "If you cast a spell this way, pay life equal to its mana value
    /// rather than pay its mana cost." (Valgavoth, Terror Eater; CR 118.9,
    /// 119.4): cast `AltCast::PayLife`.
    #[serde(default)]
    pub life: bool,
    /// "... by removing three counters from among creatures you control
    /// in addition to paying their other costs" (Dawnhand Dissident; CR
    /// 601.2b, 118.3): counters of any kind, this many, paid as the spell
    /// is cast (`GameState::exile_cast_costs`); 0 for none.
    #[serde(default)]
    pub remove: u8,
    /// "Once each turn, you may cast ..." (Maralen, Fae Ascendant): one
    /// spell each turn by this permission (`activated_once`, keyed by the
    /// source and the ability), recorded as the cast begins.
    #[serde(default)]
    pub once: bool,
    /// "... without paying its mana cost" (CR 118.9): cast
    /// `AltCast::Free`.
    #[serde(default)]
    pub free: bool,
    /// "from among cards exiled with Maralen this turn": only the cards
    /// the source exiled this turn (`LinkedExile::turn`).
    #[serde(default)]
    pub this_turn: bool,
    /// "you may play cards you don't own with stash counters on them from
    /// exile" (Tinybones, Bauble Burglar): every exiled card with a counter
    /// of this kind, in any player's exile, rather than the cards linked
    /// to the source (`DefFlags::COUNTER_PLAY`).
    #[serde(default)]
    pub counter: Option<CounterKind>,
    /// "cards you don't own": only cards another player owns.
    #[serde(default)]
    pub not_owned: bool,
}

/// How a player may spend mana on a spell or an ability (CR 609.4b).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum SpendAs {
    /// As the mana is.
    #[default]
    Normal,
    /// "... as though it were mana of any color": colored symbols take
    /// any mana, {C} still colorless mana.
    AnyColor,
    /// "mana of any type can be spent": {C} too.
    AnyType,
}

impl SpendAs {
    /// The more permissive of the two.
    #[must_use]
    pub const fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::AnyType, _) | (_, Self::AnyType) => Self::AnyType,
            (Self::AnyColor, _) | (_, Self::AnyColor) => Self::AnyColor,
            _ => Self::Normal,
        }
    }

    /// `req` paid this way (`ManaRequirement::spend_as_any`).
    pub fn apply(self, req: &mut crate::mana::ManaRequirement) {
        match self {
            Self::Normal => {}
            Self::AnyColor => req.spend_as_any(false),
            Self::AnyType => req.spend_as_any(true),
        }
    }
}

/// What a permission to play a card adds to casting it that way (CR
/// 601.3): how mana may be spent ("and mana of any type can be spent to
/// cast that spell"), and a cost increase ("A spell cast this way costs
/// {2} more to cast."). Seen by the offer and by payment alike
/// (`cost_of`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent riders
pub struct CastRider {
    pub spend: SpendAs,
    /// Generic mana more.
    pub more: u8,
    /// "If that spell would be put into a graveyard, exile it instead."
    /// (CR 614.1a).
    pub exile: bool,
    /// "If you cast a spell this way, pay life equal to its mana value
    /// rather than pay its mana cost." (CR 118.9, 119.4; Inside
    /// Information): cast `AltCast::PayLife`.
    #[serde(default)]
    pub life: bool,
    /// "If that spell would be put into a graveyard, put it on the bottom
    /// of its owner's library instead." (CR 614.1a).
    #[serde(default)]
    pub bottom: bool,
    /// "Each land played this way enters tapped." (Lightstall
    /// Inquisitor; CR 305.1, 614.1c).
    #[serde(default)]
    pub land_tapped: bool,
    /// "... by waterbending {X} rather than paying its mana cost, where X
    /// is its mana value" (Hama, the Bloodbender; CR 118.9, 701.67a):
    /// cast `AltCast::Waterbend`.
    #[serde(default)]
    pub waterbend: bool,
    /// "... during your turn": the permission only while its holder is
    /// the active player.
    #[serde(default)]
    pub your_turn: bool,
    /// "You may cast Equipment spells this way without paying their mana
    /// costs." (Nahiri, Forged in Fury): an Equipment card is cast free.
    #[serde(default)]
    pub free_equipment: bool,
}

impl CastRider {
    pub fn is_none(self) -> bool {
        self == Self::default()
    }
}

/// How an effect exiles cards (CR 406.3).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum ExileFace {
    /// Face up, as usual.
    #[default]
    Up,
    /// Face down: no player may look at the cards ("(You can't look at
    /// it.)").
    Down,
    /// Face down; the controller may look at them.
    Look,
}

/// Where searched-for cards go.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum SearchTo {
    Hand,
    Battlefield {
        tapped: bool,
    },
    /// "put that card on top" (after shuffling).
    TopOfLibrary,
    /// "put one onto the battlefield tapped and the other into your hand"
    /// (Cultivate): the searcher chooses which.
    BattlefieldAndHand,
    /// "put that card into your graveyard" (Vile Entomber).
    Graveyard,
    /// "put it into your hand or graveyard" (Dina's Guidance): the
    /// searcher chooses, for each card.
    HandOrGraveyard,
    /// "exile them, then shuffle" (Foresight): face up, not linked to
    /// anything.
    Exile,
    /// "exile it face down, then shuffle" (Beseech the Mirror, CR 406.3):
    /// the searcher may look at it; it is the resolution's card, linked
    /// to the resolving object ("the exiled card").
    ExileFaceDown,
    /// "Put one into your hand and the other into your graveyard" (Fork
    /// in the Road): the searcher chooses the one for the hand.
    HandAndGraveyard,
    /// "You may put that card onto the battlefield instead of putting it
    /// into your hand" (Caravan Vigil): the searcher chooses, for each
    /// card.
    HandOrBattlefield,
}

/// The rarer parts of a search (`Effect::Search::more`).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent parts of a search
pub struct SearchMore {
    /// "a black card, a green card, and a blue card", "a card named
    /// Magnifying Glass and/or a card named Thinking Cap": after the
    /// search's own filter (and name) finds its card, one card more for
    /// each of these, by its own filter and name (`|`-joined names, as
    /// `Effect::Search::name`). Any of them may be left unfound (CR
    /// 701.19b); a card found for one doesn't count for another.
    #[serde(default)]
    pub slots: Vec<(ObjFilter, Option<Box<str>>)>,
    /// "search your graveyard, hand, and/or library": the hand's cards may
    /// be found too (with `Effect::Search::graveyard`).
    #[serde(default)]
    pub hand: bool,
    /// "search your graveyard, hand, and library ... then shuffle": every
    /// zone is searched, so the library is shuffled whatever is found.
    #[serde(default)]
    pub all: bool,
    /// "with different names" (CR 201.2): no two found cards share a name.
    #[serde(default)]
    pub different_names: bool,
    /// "Put it onto the battlefield if its mana value is 2 or less.
    /// Otherwise, put it into your hand." (Guidelight Pathmaker): a found
    /// card matching this filter (its printed characteristics) goes here
    /// instead of the search's `to`.
    #[serde(default)]
    pub split: Option<(ObjFilter, SearchTo)>,
    /// "Target opponent chooses two of those cards. Put the chosen cards
    /// into your graveyard and the rest into your hand." (Gifts Ungiven):
    /// another player chooses some of the found cards for another
    /// destination.
    #[serde(default)]
    pub pick: Option<SearchPick>,
    /// "put it onto the battlefield tapped with a stun counter on it"
    /// (Magmatic Hellkite): a found card put onto the battlefield enters
    /// with these counters (CR 122.6).
    #[serde(default)]
    pub counters: Option<(CounterKind, Num)>,
    /// "Search target opponent's library for a creature card and put that
    /// card onto the battlefield under your control. Then that player
    /// shuffles." (Bribery, CR 701.19): the searcher looks through this
    /// player's library instead of their own; that library is the one
    /// shuffled. A card put onto the battlefield enters under the
    /// searcher's control; one put into a graveyard or exiled goes to its
    /// owner's.
    #[serde(default)]
    pub library: Option<Recipient>,
    /// "put it onto the battlefield attached to this creature", "attached
    /// to target player" (CR 303.4f): a found Aura or Equipment put onto
    /// the battlefield is attached to this object or player instead of
    /// one its controller chooses. An Aura that can't legally be attached
    /// to it stays where it is (CR 303.4g).
    #[serde(default)]
    pub attach: Option<Recipient>,
    /// "Put that card into your hand if you control an Assassin.
    /// Otherwise, put that card on top of your library." (Loyal
    /// Inventor): while the pooled condition (`CardPool::condition`,
    /// judged for the searcher as the cards are put) holds, the found
    /// cards go to this destination instead of the search's `to`; with
    /// `.2` the searcher may choose the search's `to` anyway ("You may
    /// put that card onto the battlefield tapped if you control a land
    /// named Wastes. Otherwise, ...", Ruin in Their Wake).
    #[serde(default)]
    pub split_cond: Option<(u16, SearchTo, bool)>,
    /// `SearchTo::BattlefieldAndHand` of "up to three": "Put two of them
    /// onto the battlefield tapped and the other into your hand"
    /// (Viewpoint Synchronization): all but one of the most the search
    /// may find go onto the battlefield, not one.
    #[serde(default)]
    pub field_all_but_one: bool,
}

/// `SearchMore::pick`: `by` (an opponent of the searcher's choice with
/// `None`, which is the next opponent in turn order) chooses `n` of the
/// found cards, which go to `chosen`; the rest go to the search's
/// destination. With `n` or fewer cards found, all are chosen (Gifts
/// Ungiven's ruling).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct SearchPick {
    pub n: u32,
    pub by: Option<Recipient>,
    pub chosen: SearchTo,
}

/// A static ability (CR 604) that generates a continuous effect while its
/// source is on the battlefield (CR 611.3).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct StaticAbility {
    pub affected: ObjFilter,
    pub parts: Vec<Modification>,
    /// "As long as ..." (CR 611.3a): the effect exists only while this
    /// holds, judged from the source's controller.
    pub condition: Option<StaticCondition>,
}

/// A kind of event the turn log counts for each player (`TurnLog::tally`),
/// what "this turn" conditions and counts read (`TurnCount`): "if you
/// gained life this turn", "an opponent lost life this turn".
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum TurnEvent {
    /// Life the player gained (CR 119.3), in life rather than in gains.
    LifeGained,
    /// Life the player lost (CR 119.3: damage to a player is life loss
    /// too), in life.
    LifeLost,
    /// Times the player was dealt damage (CR 120.3), after prevention.
    Damaged,
    /// Times the player was dealt noncombat damage.
    NoncombatDamaged,
    /// Permanents that entered the battlefield under the player's control,
    /// by their characteristics just before they entered: creatures,
    /// nonland permanents, lands, artifacts, and face-down permanents (CR
    /// 708.3).
    CreatureEntered,
    NonlandEntered,
    LandEntered,
    ArtifactEntered,
    FaceDownEntered,
    /// Permanents that left the battlefield under the player's control
    /// (revolt), as they last existed: any, creatures, nonland ones.
    PermanentLeft,
    CreatureLeft,
    NonlandLeft,
    /// Creatures put into a graveyard from the battlefield under the
    /// player's control (CR 700.4), as they last existed.
    Died,
    /// Permanents put into the player's graveyard from the battlefield
    /// (by owner, CR 404.1), with their card types as they last existed
    /// (`TurnLog::types`).
    ToGraveyard,
    /// Spells the player cast for their warp cost (CR 702.185a).
    Warped,
    /// Cards the player drew (CR 121.1).
    Drew,
    /// Cards the player discarded (CR 701.8).
    Discarded,
    /// Permanent cards put into the player's graveyard from anywhere: the
    /// player descended (CR 700.11).
    Descended,
    /// Cards put into the player's graveyard from anywhere (tokens are no
    /// cards), with their card types there (`TurnLog::types`).
    CardToGraveyard,
    /// Cards that left the player's graveyard.
    LeftGraveyard,
    /// Permanents the player sacrificed (CR 701.21), with their card types
    /// as they last existed (`TurnLog::types`).
    Sacrificed,
    /// Times the player scried (CR 701.22b: scry 0 is no scry) and
    /// surveilled (CR 701.25c).
    Scried,
    Surveilled,
    /// Crimes the player committed (CR 700.13), one per spell or ability.
    Crime,
    /// Times +1/+1 counters were put on a permanent the player controls.
    PlusCountersOn,
    /// Times the player put +1/+1 counters on a permanent (CR 122.6: as
    /// the controller of the effect, or of a permanent entering with
    /// them).
    PlusCountersBy,
    /// Whether the player put counters of any kind on a creature (CR
    /// 122.6): counted once a turn, since asking what the permanent is
    /// costs characteristics.
    CountersOnCreatureBy,
    /// Equip abilities the player activated ("the first equip ability you
    /// activate each turn").
    Equipped,
    /// Creatures the player declared as attackers (CR 508.1), counted as
    /// they are declared, before any is tapped.
    Attacked,
    /// Combat damage dealt to a player by an Assassin creature the player
    /// controlled (freerunning, CR 702.173a); counted only with a
    /// freerunning card in the pool.
    AssassinDamage,
    /// Permanents that entered the battlefield under the player's control.
    Entered,
    /// Spells the player cast (CR 601.2i), and those cast from their hand
    /// (CR 601.2a).
    Cast,
    CastFromHand,
    /// Damage dealt to the player (CR 120.3), after prevention, in damage
    /// ("an opponent was dealt 7 or more damage this turn").
    DamageTaken,
    /// Cards put into exile from anywhere, by their owner ("if one or more
    /// cards were put into exile this turn"; tokens are no cards).
    Exiled,
    /// Creatures put into exile from the battlefield under the player's
    /// control, as they last existed ("the number of creatures that were
    /// exiled under your opponents' control this turn").
    CreatureExiled,
    /// Creature cards put into the player's graveyard from anywhere, by
    /// their types there ("three or more creature cards were put into
    /// graveyards from anywhere this turn").
    CreatureCardToGraveyard,
    /// Sources the player controlled that dealt damage, each once (CR
    /// 120.1; "three or more sources you controlled dealt damage this
    /// turn"), counted as each first deals damage.
    DamageSource,
    /// Loyalty abilities the player activated (CR 606.3; "if you've
    /// activated a loyalty ability this turn").
    LoyaltyActivated,
    /// Times the player was dealt combat damage by a legendary creature
    /// ("if an opponent was dealt combat damage by a legendary creature
    /// this turn").
    LegendaryCombatDamaged,
    /// Cards put into the player's graveyard from their library, by their
    /// owner ("the number of cards that were put into target player's
    /// graveyard from their library this turn"; tokens are no cards).
    LibraryToGraveyard,
    /// Events in which the player would create one or more tokens (one per
    /// token-making instruction, CR 614.1a; "the first time you would
    /// create one or more tokens each turn", `Replacement::CopiesOfAttached`).
    TokenEvents,
    /// Creatures the player declared as attackers in the current combat
    /// (CR 506.1, 508.1: "if a Pirate and a Vehicle attacked this
    /// combat"), still attacking or removed from combat since. Never
    /// tallied: only a filtered count, read from the combat
    /// (`GameState::listed`).
    CombatAttacked,
    /// Exhaust abilities the player activated (CR 702.177a; "as long as
    /// you haven't activated an exhaust ability this turn", Elvish
    /// Refueler).
    ExhaustActivated,
    /// Permanents the player turned face up (CR 702.37e, 708.8): by the
    /// special action, or by an effect the player controlled ("you turned
    /// a permanent face up this turn", Oblivious Bookworm).
    TurnedFaceUp,
    /// Coin-flipping instructions the player followed (CR 705; one per
    /// "flip a coin" or "flip five coins"): "The first time you flip one
    /// or more coins each turn" (`Replacement::WinFirstFlips`).
    CoinFlips,
    /// Artifacts put into a graveyard from the battlefield under the
    /// player's control, as they last existed ("the number of artifacts
    /// that were put into graveyards from the battlefield this turn",
    /// Anzrag's Rampage).
    ArtifactToGraveyard,
    /// Lands the player played (CR 305.1) and spells the player cast (CR
    /// 601.2a) from anywhere other than their hand ("if you've played a
    /// land or cast a spell this turn from anywhere other than your
    /// hand", Spider-Man 2099).
    PlayedNotFromHand,
    /// Combat damage dealt to the player (CR 510.2), after prevention, in
    /// damage ("if a player was dealt 6 or more combat damage this turn",
    /// Sidequest: Play Blitzball).
    CombatDamageTaken,
    /// Noncombat damage (CR 120.2) red sources the player controlled
    /// dealt, after prevention, in damage, to players and permanents alike
    /// ("Activate only if red sources you controlled dealt 4 or more
    /// noncombat damage this turn", Temple of Power).
    RedNoncombatDamage,
    /// Times the player waterbent (paid a waterbend cost, CR 701.67c),
    /// earthbent (CR 701.66b), firebent (a firebending ability of theirs
    /// resolved, CR 702.189b), and airbent (exiled objects to airbend, CR
    /// 701.65b): "if you've done all four this turn" (Avatar Aang).
    Waterbent,
    Earthbent,
    Firebent,
    Airbent,
    /// Dilemmas the player faced: times they chose one or more modes for
    /// a spell or ability (one however many modes; none chosen is none;
    /// "for each dilemma you've faced this turn", The Caretaker).
    Dilemmas,
    /// Permanents put into the player's hand from the battlefield, by
    /// owner ("if a permanent was returned to your hand from the
    /// battlefield this turn", Miles O'Brien, Transporter Ops).
    ReturnedToHand,
    /// Times the player searched their library (CR 701.23; "if an
    /// opponent searched their library this turn", Archive Trap).
    Searched,
    /// +1/+1 counters the player put on creatures they control, in
    /// counters ("for each +1/+1 counter you've put on creatures under
    /// your control this turn", Iridescent Hornbeetle; CR 122.6).
    PlusCountersOnOwnCreatures,
    /// Creatures and planeswalkers the player controlled that were dealt
    /// excess damage (CR 120.4a), once per damage event; counted only
    /// with such a card in the pool (`CardPool::HISTORY_EXCESS`).
    ExcessDamaged,
    /// Lands the player played (CR 305.1) and spells the player cast (CR
    /// 601.2a) from exile ("if you didn't play a card from exile this
    /// turn", Visions of Phyrexia).
    PlayedFromExile,
    /// Creatures that dealt damage to the player, each once (CR 120.3;
    /// "if you've been dealt damage by two or more creatures this turn",
    /// Inferno Trap), judged as each first dealt damage to them.
    DamagedByCreature,
    /// Creature spells the player cast that a spell or ability of an
    /// opponent's countered (CR 701.5; Summoning Trap), judged on the
    /// stack as countered.
    CreatureSpellCounteredByOpponent,
    /// Noncreature permanents the player controlled that a resolving
    /// spell or ability of an opponent's destroyed (CR 701.7; Cobra
    /// Trap), as they last existed.
    NoncreatureDestroyedByOpponent,
}

impl TurnEvent {
    /// The number of kinds: the turn log's rows.
    pub const COUNT: usize = 63;

    /// Whether a static ability reading this kind must be refreshed as it
    /// is counted (`CardDef::history_static`), the kinds counted without a
    /// zone change that refreshes characteristics anyway; a count of any
    /// kind in a static ability refreshes (`CountExpr::reads_history`).
    #[must_use]
    pub const fn refreshes(self) -> bool {
        match self {
            TurnEvent::LifeGained
            | TurnEvent::LifeLost
            | TurnEvent::Damaged
            | TurnEvent::NoncombatDamaged
            | TurnEvent::DamageTaken
            | TurnEvent::CombatDamageTaken
            | TurnEvent::RedNoncombatDamage
            | TurnEvent::NonlandLeft
            | TurnEvent::Warped
            | TurnEvent::CardToGraveyard
            | TurnEvent::LeftGraveyard
            | TurnEvent::Sacrificed
            | TurnEvent::Scried
            | TurnEvent::Surveilled
            | TurnEvent::Crime
            | TurnEvent::PlusCountersBy
            | TurnEvent::PlusCountersOnOwnCreatures
            | TurnEvent::ExcessDamaged
            | TurnEvent::DamagedByCreature
            | TurnEvent::CreatureSpellCounteredByOpponent
            | TurnEvent::NoncreatureDestroyedByOpponent
            | TurnEvent::CountersOnCreatureBy
            | TurnEvent::Attacked
            | TurnEvent::CombatAttacked
            | TurnEvent::Exiled
            | TurnEvent::CreatureCardToGraveyard
            | TurnEvent::DamageSource
            | TurnEvent::LoyaltyActivated
            | TurnEvent::LegendaryCombatDamaged
            | TurnEvent::LibraryToGraveyard
            | TurnEvent::TurnedFaceUp
            | TurnEvent::Dilemmas => true,
            TurnEvent::TokenEvents
            | TurnEvent::Waterbent
            | TurnEvent::Earthbent
            | TurnEvent::Firebent
            | TurnEvent::Airbent
            | TurnEvent::CoinFlips
            | TurnEvent::PlayedNotFromHand
            | TurnEvent::PlayedFromExile
            | TurnEvent::ExhaustActivated
            | TurnEvent::CreatureEntered
            | TurnEvent::NonlandEntered
            | TurnEvent::LandEntered
            | TurnEvent::ArtifactEntered
            | TurnEvent::FaceDownEntered
            | TurnEvent::PermanentLeft
            | TurnEvent::CreatureLeft
            | TurnEvent::Died
            | TurnEvent::ToGraveyard
            | TurnEvent::ArtifactToGraveyard
            | TurnEvent::Drew
            | TurnEvent::Discarded
            | TurnEvent::Descended
            | TurnEvent::PlusCountersOn
            | TurnEvent::Equipped
            | TurnEvent::AssassinDamage
            | TurnEvent::Entered
            | TurnEvent::Cast
            | TurnEvent::CastFromHand
            | TurnEvent::ReturnedToHand
            | TurnEvent::Searched
            | TurnEvent::CreatureExiled => false,
        }
    }

    /// Whether a static ability reading this kind must be refreshed as a
    /// card leaves a hand (`CardDef::hand_static`).
    #[must_use]
    pub const fn with_hand(self) -> bool {
        matches!(
            self,
            TurnEvent::Drew | TurnEvent::Discarded | TurnEvent::Cast | TurnEvent::CastFromHand
        )
    }
}

/// Whose events a turn count counts, judged from the ability's controller.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum TurnWho {
    You,
    /// As a condition, any one opponent's ("an opponent lost life this
    /// turn"); as a count, the opponents with one or more ("for each
    /// opponent who lost life this turn").
    Opponent,
    /// Every player's together ("two or more creatures died this turn").
    Anyone,
    /// Every opponent's together ("the number of creatures that were
    /// exiled under your opponents' control this turn").
    Opponents,
}

/// What a source-history condition asks about the source
/// (`StaticCondition::SourceHistory`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum SourceHistory {
    /// "you've put one or more +1/+1 counters on this creature this turn"
    /// (`plus`), "you put a counter on this creature this turn".
    CountersPut { plus: bool },
    /// "it has dealt damage" (`combat`: combat damage) since it became
    /// this object, negated for "as long as it hasn't dealt damage yet".
    DealtDamage { combat: bool },
    /// "this creature entered the battlefield this turn", negated for
    /// "if this creature didn't enter the battlefield this turn".
    EnteredThisTurn,
    /// "if Tolsimir attacked this combat": declared as an attacker in the
    /// current combat.
    AttackedThisCombat,
    /// "if this creature dealt damage to an opponent this turn" (Dunerider
    /// Outlaw): to a player other than you (`GameState::
    /// damaged_players_this_turn`).
    DamagedOpponentThisTurn,
    /// "if this creature attacked or blocked this turn" (Inferno Hellion):
    /// declared as an attacker or a blocker this turn.
    AttackedOrBlockedThisTurn,
    /// "if this creature didn't attack this turn" (Homicidal Brute, with
    /// `Not`): declared as an attacker this turn.
    AttackedThisTurn,
}

/// "Events of kind K by player P this turn": what a `StaticCondition::
/// Happened` compares and a `CountExpr::Happened` counts, read from the
/// turn log.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct TurnCount {
    pub kind: TurnEvent,
    pub who: TurnWho,
    /// Only events about objects with one of these card types ("an
    /// artifact or creature was put into a graveyard"); empty, all. The
    /// log keeps the types each player's events had, not each event's, so
    /// with types a count is 1 or 0: whether one or more happened.
    pub types: TypeSet,
    /// "Another": not counting the source's own event ("another creature
    /// entered the battlefield under your control this turn", "another
    /// blue spell").
    pub other: bool,
    /// Only events about objects matching the filter ("you attacked with
    /// three or more Merfolk this turn", "for each Zubera that died this
    /// turn"), read from the turn's list of those objects, for the kinds
    /// that keep one (`GameState::listed`): attackers, entered permanents,
    /// dead creatures as they last existed, spells as they were cast.
    pub filter: Option<Box<ObjFilter>>,
}

impl TurnCount {
    #[must_use]
    pub const fn of(kind: TurnEvent, who: TurnWho) -> Self {
        TurnCount {
            kind,
            who,
            types: TypeSet::EMPTY,
            other: false,
            filter: None,
        }
    }
}

/// What a conditional static ability checks (threshold, metalcraft,
/// delirium, "during your turn", "as long as you control an Island").
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum StaticCondition {
    /// "seven or more cards are in your graveyard" (threshold).
    CardsInGraveyard(u32),
    /// "there are seven or more cards in exile": every player's exile
    /// (Ketramose, the New Dawn). Judged where it is read (an attack or
    /// block restriction, a trigger's condition), not in the layers.
    CardsInExile(u32),
    /// "there are two or more unlocked doors among Rooms you control"
    /// (CR 709.5j).
    UnlockedDoors(u32),
    /// "there are eight or more different names among unlocked doors of
    /// Rooms you control" (Promising Stairs; CR 709.5: an unlocked door's
    /// name is the permanent's).
    UnlockedDoorNames(u32),
    /// "there are four or more card types among cards in your graveyard"
    /// (delirium).
    CardTypesInGraveyard(u32),
    /// "you control three or more artifacts" (metalcraft); `at_least` 1 is
    /// "you control an Island".
    YouControl {
        filter: ObjFilter,
        at_least: u32,
    },
    /// "it's your turn" ("during your turn"). The turn change bumps the
    /// characteristics cache.
    YourTurn,
    /// "during turns other than yours": it isn't the controller's turn.
    /// The turn change bumps the characteristics cache, as for `YourTurn`.
    NotYourTurn,
    /// "if it's not their turn": "they" is the player the ability
    /// triggered for ("Whenever a player casts a spell, if it's not their
    /// turn, ...") or a spell's targeted player; false without one.
    NotTheirTurn,
    /// "If target player has exactly 10 life": the life total of the
    /// player the ability triggered for, else the resolving spell's first
    /// targeted player, compared with `n` (judged by `condition_about`;
    /// never in a static ability).
    ThatLife {
        n: i32,
        cmp: Cmp,
    },
    /// "If they lost life this turn" (Thought-Stalker Warlock): the
    /// resolving spell or ability's first targeted player lost life this
    /// turn (CR 119.3; judged by `Engine::if_condition_holds`, false
    /// elsewhere).
    ThatLostLife,
    /// "If you won" after "Whenever you clash" (CR 701.23): the trigger's
    /// amount is 1 for a won clash (`KeywordAction::Clash`; judged by
    /// `Engine::if_condition_holds`, false elsewhere).
    WonClash,
    /// "Whenever this creature attacks the player with the most life or
    /// tied for most life" (Preacher of the Schism): the triggering
    /// attacker attacks a player whose life total no player's exceeds
    /// (judged by `GameState::condition_for`; false elsewhere).
    DefenderMostLife,
    /// "if a Rat is attacking" (any attacking creature matching), "if a
    /// creature is attacking you" (`you`: attacking the controller, not a
    /// planeswalker or battle, CR 506.3). Judged as the effect happens or
    /// the cost is determined; not in a static ability.
    Attacking {
        filter: ObjFilter,
        you: bool,
    },
    /// "if its toughness was less than 1" in "Whenever a creature an
    /// opponent controls dies, ...": the triggering object matches, as it
    /// is or as it last existed (CR 603.10a); false without one.
    TriggerIs(ObjFilter),
    /// "it's your main phase" (CR 505.1), "it's your combat phase" (CR
    /// 506.1), and "it's the first combat phase of the turn": for effects
    /// that add phases (`Effect::AdditionalPhases`), judged as they
    /// resolve.
    YourMainPhase,
    YourCombatPhase,
    FirstCombatPhase,
    /// "it's the first end step of the turn" (CR 500.10: an additional
    /// end step is the second).
    FirstEndStep,
    /// "if equipped creature didn't deal combat damage to a creature this
    /// turn" (Thirsting Axe, with `Not`): the permanent the source is
    /// attached to dealt combat damage to a creature this turn
    /// (`GameState::combat_damaged_creature_this_turn`). Judged by
    /// triggers and effects, not by a static ability.
    HostCombatDamagedCreature,
    /// "if it isn't being declared as an attacker" (Verity Circle, after
    /// "Whenever a creature ... becomes tapped"): the tapping isn't
    /// attacking's own (CR 508.1f; `GameState::declaring_attackers`, set
    /// while attackers are tapped as they're declared). Judged by
    /// triggers, not by a static ability.
    NotBeingDeclaredAttacker,
    /// "if it has dealt 10 or more damage to that player this turn"
    /// (Vessel of the All-Consuming): the damage the source dealt to the
    /// triggering player this turn, in all
    /// (`GameState::damage_to_players_this_turn`), is at least this.
    /// Judged by triggers, not by a static ability.
    SourceDamagedThatPlayer(u32),
    /// "At the beginning of enchanted player's first upkeep each turn"
    /// (Paradox Haze): the current step is the turn's first upkeep step
    /// (an additional one, CR 500.10, is the second).
    FirstUpkeep,
    /// "this is the second time this ability has resolved this turn": the
    /// resolving ability's object has resolved it this many times this
    /// turn, counting this time.
    NthResolution(u8),
    /// "as long as it's attacking" (the source).
    SourceAttacking,
    /// "as long as it attacked a battle this turn" (the source, CR
    /// 310.5).
    SourceAttackedBattle,
    /// "as long as it's enchanted" / "as long as it's equipped".
    SourceEnchanted,
    SourceEquipped,
    /// "as long as this creature is monstrous" (CR 701.37b).
    SourceMonstrous,
    /// "as long as this creature is renowned", "if it's renowned" (CR
    /// 702.112b).
    SourceRenowned,
    /// "this creature is suspected" (`true`) or "it's not suspected" (CR
    /// 701.60).
    SourceSuspected(bool),
    /// "as long as an opponent has 10 or less life"; "as long as you have
    /// 30 or more life" (`at_least`), "you have 5 or less life".
    OpponentLifeAtMost(i32),
    YourLife {
        n: i32,
        at_least: bool,
    },
    /// "if you have exactly 1 life" (Near-Death Experience).
    YourLifeExactly(i32),
    /// Your life total against your starting life total (CR 103.4): at
    /// least `at_least` more than it ("greater than": 1; "at least 10
    /// greater", "at least 7 life more": 10, 7; "greater than or equal
    /// to": 0), or with `below`, less than it.
    LifeVsStarting {
        at_least: i32,
        below: bool,
    },
    /// "your life total is less than or equal to half your starting life
    /// total" (CR 103.4; Cecil, Dark Knight).
    LifeAtMostHalfStarting,
    /// "a player has 13 or less life".
    AnyPlayerLifeAtMost(i32),
    /// "you have more life than an opponent".
    MoreLifeThanOpponent,
    /// "there are three or more basic land types among lands you control"
    /// (domain, CR 305.6).
    BasicLandTypes(u32),
    /// "an opponent has three or more poison counters" (corrupted).
    OpponentPoisonAtLeast(u32),
    /// "this creature has four or more oil counters on it" (`at_least`);
    /// "there are no arrowhead counters on this artifact" (`n` 0).
    SourceCounters {
        kind: CounterKind,
        n: u32,
        at_least: bool,
    },
    /// "it has an even number of counters on it" (`even`; zero is even),
    /// "an odd number": of every kind together (Sab-Sunen).
    SourceCounterParity {
        even: bool,
    },
    /// "defending player controls an Island" (the opponent, judged as
    /// attackers are declared); `at_least` 0: "defending player controls
    /// no Glimmer creatures".
    DefenderControls {
        filter: ObjFilter,
        at_least: u32,
    },
    /// "there is a Mountain on the battlefield", "there are five or more
    /// Islands on the battlefield": permanents of any controller.
    OnBattlefield {
        filter: ObjFilter,
        at_least: u32,
    },
    /// "defending player is poisoned" (an opponent, judged as attackers
    /// are declared).
    DefenderPoisoned,
    /// "at least two other creatures attack" (`at_least` 2), "a black or
    /// green creature also attacks" (`also`), "... block" (`block`): of
    /// "can't attack unless" / "can't block unless", judged on the whole
    /// declaration (CR 508.1c, 509.1c).
    OthersInCombat {
        filter: ObjFilter,
        at_least: u32,
        also: bool,
        block: bool,
    },
    /// "you control more creatures than defending player" (`attacking`
    /// false) / "than attacking player": than an opponent.
    MoreCreaturesThanOpponent {
        attacking: bool,
    },
    /// "you control no untapped lands": fewer than one.
    YouControlNone(ObjFilter),
    /// "a player controls no creatures": some player in the game, you
    /// included, controls none matching (Sothera, the Supervoid).
    PlayerControlsNone(ObjFilter),
    /// "If you control a Villain with greater mana value than that
    /// creature" (Evil's Thrall): you control a permanent matching the
    /// filter whose mana value is greater than the resolution's target
    /// `target`'s (as it is, or last existed). Judged only as an effect
    /// resolves.
    YouControlGreaterMv {
        filter: ObjFilter,
        target: u8,
    },
    /// "if it's attached to a creature you control": the triggering
    /// object is attached to a permanent matching the filter (Stolen
    /// Uniform's Equipment). Judged by a triggered ability only.
    TriggerAttachedTo(ObjFilter),
    /// "you control two or fewer other lands" (the fast lands): at most
    /// `n` permanents matching the filter.
    YouControlAtMost {
        filter: ObjFilter,
        n: u32,
    },
    /// "you control an Urza's Mine and an Urza's Power-Plant": at least
    /// one permanent matching each filter.
    YouControlEach(Vec<ObjFilter>),
    /// "if it attacked during your last turn" (Giant Turtle, Goblin Rock
    /// Sled): the source was declared as an attacker during its
    /// controller's most recent turn before this one (or this one, while
    /// it is not theirs).
    AttackedLastTurn,
    /// The entering object was cast with escape ("escapes with").
    Escaped,
    /// Hellbent-style: "you have N or fewer cards in hand" (`at_most`) /
    /// "N or more".
    CardsInHand {
        n: u32,
        at_most: bool,
    },
    /// "you have exactly thirteen cards in your hand" (Triskaidekaphile).
    HandExactly(u32),
    /// "each player has no cards in hand" (Howltooth Hollow).
    EachHandEmpty,
    /// "a library has twenty or fewer cards in it" (Shelldock Isle): any
    /// player's.
    LibraryAtMost(u32),
    /// "if you have 200 or more cards in your library" (Battle of Wits).
    YourLibraryAtLeast(u32),
    /// "if a graveyard has twenty or more cards in it" (Visions of
    /// Beyond), "as long as there are ten or more cards in a single
    /// graveyard": any one player's.
    AnyGraveyardAtLeast(u32),
    /// "if each player has 10 or less life" (Cryptolith Fragment).
    EachPlayerLifeAtMost(i32),
    /// "as long as an opponent owns a card in exile" (Warden of the
    /// Beyond).
    OpponentOwnsCardInExile,
    /// "if you control a Ring-bearer" (`source` false, CR 701.54a), "as
    /// long as Frodo Baggins is your Ring-bearer" (`source`).
    RingBearer {
        source: bool,
    },
    /// "if you played a land this turn" (River of Tears; CR 305.1).
    PlayedLandThisTurn,
    /// "if an opponent has at least four more cards in hand than you"
    /// (Teachings of the Archaics), "controls at least four more
    /// creatures" (Avatar of Might): any one opponent's count is at least
    /// `by` more than yours. Judged where it is read, not by a static
    /// ability's layers.
    OpponentHasMoreBy {
        what: MoreWhat,
        by: u8,
    },
    /// "if you control more creatures than each other player" (Advice
    /// from the Fae): yours is greater than every other player's. Judged
    /// where it is read, not by a static ability's layers.
    MoreThanEach(MoreWhat),
    /// "if its controller has three or more poison counters" (Bring the
    /// Ending), "if its controller is poisoned" (Corrupted Resolve): the
    /// controller of the resolving effect's `n`th target (as it last
    /// existed once it has left) has at least `at_least` poison counters.
    /// Only while an effect resolves.
    TargetControllerPoison {
        n: u8,
        at_least: u32,
    },
    /// "if you're the defending player" (Kazuul, Tyrant of the Cliffs; CR
    /// 506.2): the triggering attacker attacks you, or a planeswalker you
    /// control or a battle you protect. Only with a triggering attacker.
    YouDefending,
    /// "If this ability has been activated four or more times this turn"
    /// (Initiates of the Ebon Hand): the source's counted abilities
    /// (`ActivatedAbility::counted`) activated at least N times this turn
    /// (`GameState::activated_once`), this activation included.
    ActivatedThisTurn(u32),
    /// The entering or resolving object was kicked (CR 702.33c): "If this
    /// creature was kicked, it enters with ..." and the abilities it then
    /// has.
    Kicked,
    /// The spell or permanent was bargained (CR 702.166b): "If this spell
    /// was bargained", "if it was bargained". A card in hand counts as
    /// bargained if it could be ("This spell costs {2} less to cast if
    /// it's bargained", judged as the spell is offered).
    Bargained,
    /// Its offspring cost was paid (CR 702.175a).
    OffspringPaid,
    /// "If this spell was cast using teamwork": its teamwork cost was paid.
    Teamwork,
    /// "If a Dragon was beheld": the spell's behold cost was paid (CR
    /// 701.69).
    Beheld,
    /// "If evidence was collected", "if this spell's additional cost was
    /// paid": its optional additional cost (`CardDef::optional_cost`) was
    /// paid. A card in hand counts as paid when the cost could be ("This
    /// spell costs {2} less to cast if evidence was collected").
    OptionalCostPaid,
    /// The source is saddled (CR 702.171b): "whenever this creature
    /// attacks while saddled".
    Saddled,
    /// "there are two or more instant and/or sorcery cards in your
    /// graveyard" (spell mastery), "three or more creature cards".
    GraveyardCards {
        filter: ObjFilter,
        at_least: u32,
    },
    /// "you have no land cards in hand": no card in your hand matches.
    NoCardInHand(ObjFilter),
    /// Either holds ("you control a Desert or there is a Desert card in
    /// your graveyard").
    Or(Box<StaticCondition>, Box<StaticCondition>),
    /// The other doesn't hold: a conditional static ability's "Otherwise,
    /// it gets -2/-2." (CR 611.3a).
    Not(Box<StaticCondition>),
    /// The condition judged for "that player" in place of you: the player
    /// the ability triggered for, else the targeted player ("unless they
    /// control two or more basic lands", Furnace Punisher; "if that player
    /// didn't cast a creature spell this turn", Predatory Advantage).
    /// Judged where it is read; without such a player it doesn't hold.
    ThatPlayer(Box<StaticCondition>),
    /// "you control three or more creatures that share a creature type"
    /// (Littjara Kinseekers; CR 205.3m, a changeling has every creature
    /// type): some creature type at least `n` of your creatures have.
    /// Judged where it is read.
    SharedCreatureType(u32),
    /// You could cast a sorcery now (CR 307.1: your main phase, the stack
    /// empty but for the source): "You may cast this spell as though it had
    /// flash if you pay {2} more to cast it" is flash and {2} more while
    /// this doesn't hold.
    SorceryTiming,
    /// The condition as the spell was cast ("If you cast this spell during
    /// your main phase", "if you controlled a Mount as you cast this
    /// spell"): judged then and remembered by the spell (the definition's
    /// `cast_snapshot`).
    AsCast(Box<StaticCondition>),
    /// "an opponent has eight or more cards in their graveyard".
    OpponentGraveyard(u32),
    /// "defending player has seven or more cards in their graveyard"
    /// (Vantress Gargoyle, in an attack restriction): judged like
    /// `DefenderPoisoned`, for the creature's opponent.
    DefenderGraveyard(u32),
    /// "there are five or more mana values among cards in your graveyard".
    ManaValuesInGraveyard(u32),
    /// "an opponent controls a Human" (judged now, unlike
    /// `DefenderControls`).
    OpponentControls {
        filter: ObjFilter,
        at_least: u32,
    },
    /// "it's untapped", "it's a Wall", "this permanent is a creature": the
    /// source matches (characteristics and status).
    SourceIs(ObjFilter),
    /// "it's modified" (CR 700.9): it has a counter, is equipped, or is
    /// enchanted by an Aura its controller controls.
    SourceModified,
    /// "if Shirei is still on the battlefield": the source, the same
    /// object (CR 400.7), is on the battlefield (no last known
    /// information).
    SourceOnBattlefield,
    /// "If it entered under your control" after a delayed trigger returns
    /// the object it is about (Phelia, Exuberant Shepherd): what that
    /// object became (CR 400.7) is on the battlefield under your control.
    ItEnteredUnderYourControl,
    /// "it's attacking alone" (CR 506.5).
    SourceAttackingAlone,
    /// "if this creature attacked or blocked this combat" (the Clockwork
    /// creatures): it is an attacking or blocking creature of the combat
    /// now ending.
    SourceAttackedOrBlocked,
    /// Pack tactics: "if you attacked with creatures with total power 6 or
    /// greater this combat": the creatures you declared as attackers this
    /// combat, their total power as they were declared.
    AttackedTotalPower(u16),
    /// "this creature is blocked" (CR 509.1h).
    SourceBlocked,
    /// "at least one creature is blocking this creature": blocked, by a
    /// creature still blocking it.
    SourceBeingBlocked,
    /// "equipped creature is legendary": the permanent the source is
    /// attached to matches.
    AttachedIs(ObjFilter),
    /// "as long as it's blocking or blocked by a Goblin or Orc" (Sting,
    /// the Glinting Dagger, of the equipped creature; CR 509.1g): the
    /// permanent the source is attached to is blocking, or blocked by, a
    /// creature matching the filter. Declaring blockers bumps the cache
    /// (`combat_bump`, `CardDef::combat_static`).
    AttachedInCombatWith(ObjFilter),
    /// "if you cast it from your hand", "if this spell was cast from a
    /// graveyard" (CR 601.2a): where the source was cast from; a
    /// permanent remembers it from its spell.
    CastFrom(crate::state::Zone),
    /// "you've cast another spell named <this card> this game" (Approach
    /// of the Second Sun): the source's controller cast two or more
    /// spells with the source's name this game, the source among them
    /// (`GameState::cast_this_game`).
    CastSelfNamedThisGame,
    /// "it's night" (CR 731).
    Night,
    /// "you have more cards in hand than each opponent".
    MoreCardsInHand,
    /// "an opponent is poisoned" (1), "an opponent has three or more poison
    /// counters".
    OpponentPoison(u32),
    /// "you own a card in exile".
    OwnCardInExile,
    /// "as long as you own a card in exile that has an Adventure": one of
    /// your cards in exile matches, by its printed characteristics. A
    /// static ability with it bumps the characteristics cache as cards
    /// enter or leave exile (`DefFlags::EXILE_STATIC`).
    OwnInExile(ObjFilter),
    /// "there are three or more cards exiled with this creature" (CR
    /// 607.2a: what the source's abilities exiled, still in exile).
    ExiledWith(u32),
    /// "there are four or more card types among cards exiled with this
    /// creature".
    TypesExiledWith(u32),
    /// "all cards exiled with this Saga share a card type" (All Good
    /// Things...): one card type common to every card exiled with the
    /// source; true with one card, and with none (vacuously, per the
    /// card's ruling).
    ExiledWithShareType,
    /// Formidable: "creatures you control have total power 8 or greater".
    TotalPower(u32),
    /// Coven: "you control three or more creatures with different powers".
    DifferentPowers(u32),
    /// A part of the turn (CR 602.5b timing restrictions): "during your
    /// upkeep", "before attackers are declared".
    During(TurnTime),
    /// "you're the monarch" (CR 725).
    Monarch,
    /// "you've completed a dungeon" (CR 309.7).
    CompletedDungeon,
    /// "you have the city's blessing" (CR 702.131c).
    CityBlessing,
    /// "you haven't begun an extra turn this game" (H.M.S. Bounty; CR
    /// 500.7, `PlayerState::began_extra_turn`).
    NoExtraTurnBegun,
    /// "during extra turns" (Medomai the Ageless; CR 500.7): this turn
    /// is an extra turn (`GameState::extra_turn_now`).
    ExtraTurn,
    /// "you have an enduring story" (CR 702.195b).
    EnduringStory,
    /// "unless you have an enduring story": the controller doesn't have
    /// one.
    NoEnduringStory,
    /// Max speed (CR 702.179e): "you have max speed", speed 4.
    MaxSpeed,
    /// "• Khans — ...": the source's controller chose this one of its
    /// named options as it entered (`ChoiceKind::Named`; the Sieges).
    Chose(u8),
    /// "If {B} was spent to cast this spell", "if at least three red mana
    /// was spent to cast it" (adamant), "if mana from a Treasure was spent
    /// to cast it": at least `at_least` of the mana paid to cast the
    /// source (CR 601.2h) was of that kind. A spell not cast (a copy, a
    /// permanent put onto the battlefield) had no mana spent on it. With
    /// `that`, the spell is the one that triggered the ability ("Whenever
    /// you cast a noncreature spell, if at least four mana was spent to
    /// cast it"; "If five or more mana was spent to cast that spell").
    ManaSpent {
        kind: SpentKind,
        at_least: u8,
        that: bool,
    },
    /// "If mana from a Treasure was spent to activate this ability"
    /// (Jetmir's Fixer), "if exactly three colors of mana were spent to
    /// activate this ability" (Paragon of Modernity, `exactly`): of the
    /// mana paid to activate the resolving ability (CR 602.2b, 601.2h),
    /// at least (or exactly) `n` was of that kind. An activation records
    /// what it spent only when its own effects ask
    /// (`GameState::spent_mana`, read through `ThisWayLog`).
    ActivationSpent {
        kind: SpentKind,
        n: u8,
        exactly: bool,
    },
    /// "if it wasn't cast or no mana was spent to cast it": no mana was
    /// paid to cast the source (CR 601.2h; cast without paying its mana
    /// cost, plotted, or not cast at all); in a trigger with a triggering
    /// object, that object. In a batched trigger ("if none of them were
    /// cast or no mana was spent to cast them", Satoru, the Infiltrator)
    /// it must hold for every object of the batch (`detect_triggers`
    /// drops the batch's trigger once one fails).
    NoManaSpent,
    /// "Whenever a player casts a spell, if no mana was spent to cast it"
    /// (Vexing Bauble), "if no colored mana was spent to cast it" (Void
    /// Mirror, `colored`): the triggering spell had no (colored) mana
    /// spent on it (CR 601.2h). `that` is wording only ("to cast that
    /// spell"). While a card with it is in the game, every cast records
    /// what was spent.
    ThatNoneSpent {
        colored: bool,
        that: bool,
    },
    /// "If X is 10 or more", "if X is 2 or less" (`at_least` false): X of
    /// the resolving spell or ability (CR 107.3), as its other X effects
    /// read it; elsewhere (a permanent's "enters tapped" replacement), X
    /// of the source as it was cast (CR 107.3m; 0 if it wasn't).
    XIs {
        n: u32,
        at_least: bool,
    },
    /// "If the gift wasn't promised" (CR 702.174; a promised gift is the
    /// kicker flag): the source wasn't kicked.
    NotKicked,
    /// Two kickers (CR 702.33f, `CardDef::kicker2`): "if it was kicked
    /// with its {R} kicker" (0 the first, 1 the second), "if it was kicked
    /// twice" (2, both).
    KickedWith(u8),
    /// "Whenever you cast a spell, if that spell was kicked" (CR
    /// 702.33d): the spell that triggered the ability was kicked.
    ThatKicked,
    /// "If this spell's sneak cost was paid", "if its sneak cost was
    /// paid" (CR 702.190): the source was cast for its sneak cost (kept by
    /// the permanent). The number is wording only: the pronoun for a
    /// permanent (0 "its", 1 "his", 2 "her").
    SneakPaid(u8),
    /// "If her sneak cost was paid this turn" (Karai, Future of the
    /// Foot): the source was cast for its sneak cost and entered this
    /// turn (a permanent cast with sneak enters as it resolves, and one
    /// that left and returned is a new object, CR 400.7). The pronoun as
    /// for `SneakPaid`.
    SneakPaidThisTurn(u8),
    /// "If this spell's mayhem cost was paid": the source was cast from
    /// the graveyard for its mayhem cost.
    MayhemPaid,
    /// "if its prowl cost was paid", "if this spell's prowl cost was paid"
    /// (CR 702.76a).
    ProwlPaid,
    /// "if its surge cost was paid", "If this spell's madness cost was
    /// paid", "If the {1}{B} cost was paid", "If this spell was foretold"
    /// (CR 118.9, 702.35, 702.117, 702.137, 702.143, 702.173): the
    /// source was cast for that cost (kept by the permanent). `this` is
    /// wording only: "this creature's spectacle cost".
    AltPaid {
        kind: PaidCost,
        this: bool,
    },
    /// "If death gets more votes" (CR 701.38): the resolution's vote gave
    /// its `index`th choice more votes than any other; with `ties`, "or
    /// the vote is tied", at least as many. Judged only by an
    /// `Effect::IfCondition` after the vote; elsewhere false.
    MoreVotes {
        index: u8,
        ties: bool,
    },
    /// Prowl's condition (CR 702.76a): "if you dealt combat damage to a
    /// player this turn with a [creature of one of these types]".
    ProwlDamage(Vec<Subtype>),
    /// "If it was cast using web-slinging" (CR 702.188): the source was
    /// cast for its web-slinging cost (kept by the permanent). The number
    /// is wording only: 0 "it was", 1 "he was", 2 "she was", 3 "they
    /// were".
    WebSlung(u8),
    /// "As long as this permanent's impending cost was paid and it has a
    /// time counter on it" (CR 702.176a): impending's static ability and
    /// end step trigger.
    Impending,
    /// Both hold ("if there is an Elf card in your graveyard and this
    /// creature has a -1/-1 counter on it").
    And(Box<StaticCondition>, Box<StaticCondition>),
    /// "an opponent controls more lands than you".
    OpponentMoreLands,
    /// "an opponent controls more creatures than you", "an opponent has
    /// more life than you", "an opponent has more cards in hand than you".
    OpponentHasMore(MoreWhat),
    /// "if you control more creatures than that spell's controller"
    /// (Unified Will, `you_more`), "if that player or that planeswalker's
    /// controller has more life than you" (Pulse of the Forge): compared
    /// with "that player", in a resolving spell its targeted player or else
    /// the controller of its first object target (as it last existed).
    ThatCompared {
        what: MoreWhat,
        you_more: bool,
    },
    /// "If they control fewer lands than you" (Waking the Trolls, after
    /// "Choose target opponent."): "that player" controls fewer lands than
    /// the controller.
    ThatFewerLands,
    /// "If the player is your opponent" (Fevered Visions, in an "each
    /// player's end step" trigger): "that player" isn't the controller.
    ThatIsOpponent,
    /// "if you control each creature on the battlefield with the greatest
    /// power" (Might Makes Right): every creature whose power is the
    /// greatest is the controller's (a tie with another player's creature
    /// fails).
    EachGreatestPowerYours,
    /// "if that opponent controls no other creatures" (Skulking Killer):
    /// the controller of the resolving ability's first object target
    /// controls no creature but it.
    TargetControllerNoOtherCreatures,
    /// "Whenever a creature dies, if an Aura you controlled was attached to
    /// it" (Dawn Evangel): an Aura the controller controlled was attached
    /// to the triggering object as it left, judged from the Auras still
    /// on the battlefield or as they last existed.
    TriggerHadYourAura,
    /// "if that player has two or fewer cards in hand" (Lavaborn Muse, at
    /// the beginning of each opponent's upkeep), "if defending player has
    /// two or fewer cards in hand" (Reaper of Night): another player's
    /// hand size, at most `n` (`at_most`) or at least `n`. Which player is
    /// `who`; see `HandPlayer`.
    PlayerHand {
        who: HandPlayer,
        n: u32,
        at_most: bool,
    },
    /// "if that player has more cards in hand than you" (Pulse of the
    /// Dross).
    PlayerMoreHand(HandPlayer),
    /// "if your library has no cards in it" (Stillness in Motion).
    LibraryEmpty,
    /// "it isn't your main phase" (CR 505.1).
    NotYourMainPhase,
    /// "this spell was cast from anywhere other than your hand": the
    /// source was cast (CR 601.2a), from another zone than this one.
    NotCastFrom(crate::state::Zone),
    /// "if you cast it" (CR 601.2a): the source was cast, from any zone;
    /// a permanent remembers it from its spell. In a triggered ability
    /// with a triggering object, "it" is that object ("Whenever a creature
    /// you control enters, if you cast it", `GameState::condition_for`);
    /// so for `CastFrom`.
    WasCast,
    /// "If this spell is the first spell you've cast this game" (First
    /// Contact): the source is the first spell its controller cast this
    /// game (`PlayerState::first_spell`; a copy wasn't cast).
    FirstSpellThisGame,
    /// "if that creature entered from a graveyard or you cast it from a
    /// graveyard" (0), "if they entered or were cast from a graveyard"
    /// (1), "if one or more of them entered from exile or was cast from
    /// exile" (2): the triggering object (else the source) was put onto
    /// the battlefield from `zone` or cast from it (CR 400.7: remembered
    /// by the permanent, `CastInfo::entered_from`). The number is wording
    /// only; in a batched trigger each object is judged as it enters, so
    /// one that qualifies is enough. Wording 3, "if it entered from your
    /// graveyard or you cast it from your graveyard" (Prized Amalgam),
    /// also asks that the object's owner be you: a card in a graveyard is
    /// in its owner's (CR 404.2).
    CameFrom {
        zone: crate::state::Zone,
        wording: u8,
    },
    /// "creatures you control have total toughness 10 or greater".
    TotalToughness(u32),
    /// "you gained life this turn", "an opponent lost life this turn",
    /// "you've gained 3 or more life this turn": the turn's count of a kind
    /// of event compared with `n` (CR 611.3a; `GameState::turn_count`).
    Happened {
        count: TurnCount,
        cmp: Cmp,
        n: u32,
    },
    /// "As long as the top card of your library is a Goblin card", "is
    /// black": the top card of the controller's library matches, by its
    /// printed characteristics. A static ability with it bumps the
    /// characteristics cache as that card changes (`DefFlags::TOP_STATIC`).
    TopCard(ObjFilter),
    /// "as long as you have six or more unspent mana" (Ozai, the Phoenix
    /// King; CR 106.4): the mana in the controller's pool, restricted
    /// mana included. A static ability with it keys the characteristics
    /// cache on the mana pools too (`DefFlags::TOP_STATIC`,
    /// `GameState::top_key`).
    UnspentMana(u32),
    /// What the source did or had done to it (`SourceHistory`).
    SourceHistory(SourceHistory),
    /// "only if this card is exiled" (Q, Stacking the Deck's granted
    /// ability): the source is a card in exile.
    SourceExiled,
    /// "as long as this card is in your graveyard" (Wonder, Valor; CR
    /// 113.6b): the source is a card in a graveyard. A static ability
    /// with it works there (`CardDef::graveyard_statics`).
    SourceInGraveyard,
    /// "if this creature is on the battlefield" (Myr Servitor's
    /// intervening "if", CR 603.4): the source is a permanent.
    ThisOnBattlefield,
    /// "if this card is suspended" (CR 702.62b; Greater Gargadon's
    /// "Activate only if this card is suspended."): the source is a card in
    /// exile with suspend (its own or gained) and a time counter on it.
    SourceSuspended,
    /// "it's your first, second, or third turn of the game": it's your
    /// turn, and one of your first `n` (`PlayerState::turns_begun`).
    EarlyTurn(u32),
    /// "an opponent was dealt noncombat damage last turn"
    /// (`GameState::noncombat_last_turn`).
    OpponentNoncombatLastTurn,
    /// "if you lost life last turn" (`TurnWho::You`), "if an opponent lost
    /// life last turn" (`TurnWho::Opponent`): during the previous turn
    /// (`GameState::lost_life_last_turn`).
    LostLifeLastTurn(TurnWho),
    /// "if you had another creature enter the battlefield under your
    /// control last turn" (Ephara, God of the Polis): one did during the
    /// previous turn (`GameState::creature_entered_last_turn`). The source
    /// itself entering as a creature counts too.
    CreatureEnteredLastTurn,
    /// A count is at least `n`: "there are five colors among permanents
    /// you control", "four or more permanent types among cards in your
    /// graveyard", "the number of other Caves you control plus the number
    /// of Cave cards in your graveyard is three or greater". Only counts a
    /// static ability can read (`CountExpr::in_static`).
    CountAtLeast(Box<CountExpr>, u32),
    /// "If X is greater than or equal to the number of cards in your
    /// library" (Thassa's Oracle): the count against the controller's
    /// library size, as it is judged.
    CountAtLeastLibrary(Box<CountExpr>),
}

impl StaticCondition {
    /// Whether the condition asks that the source be in a graveyard,
    /// alone or as a side of "and" (`SourceInGraveyard`).
    #[must_use]
    pub fn asks_graveyard(&self) -> bool {
        match self {
            StaticCondition::SourceInGraveyard => true,
            StaticCondition::And(a, b) => a.asks_graveyard() || b.asks_graveyard(),
            _ => false,
        }
    }

    /// Whether the condition reads a life total or poison count, alone or
    /// inside "and", "or" or "not" ("as long as you have 30 or more life
    /// and an opponent has 10 or less life", Blood Baron of Vizkopa): a
    /// life change must then invalidate the characteristics cache
    /// (`DefFlags::LIFE_CDA`).
    #[must_use]
    pub fn reads_life(&self) -> bool {
        match self {
            StaticCondition::OpponentLifeAtMost(_)
            | StaticCondition::YourLife { .. }
            | StaticCondition::YourLifeExactly(_)
            | StaticCondition::LifeVsStarting { .. }
            | StaticCondition::LifeAtMostHalfStarting
            | StaticCondition::MoreLifeThanOpponent
            | StaticCondition::AnyPlayerLifeAtMost(_)
            | StaticCondition::EachPlayerLifeAtMost(_)
            | StaticCondition::OpponentPoison(_) => true,
            StaticCondition::And(a, b) | StaticCondition::Or(a, b) => {
                a.reads_life() || b.reads_life()
            }
            StaticCondition::Not(a) | StaticCondition::AsCast(a) => a.reads_life(),
            _ => false,
        }
    }

    /// Whether the condition reads cards in exile, alone or inside "and",
    /// "or" or "not": a card entering or leaving exile must then
    /// invalidate the characteristics cache (`DefFlags::EXILE_STATIC`).
    #[must_use]
    pub fn reads_exile(&self) -> bool {
        match self {
            StaticCondition::OwnCardInExile
            | StaticCondition::OpponentOwnsCardInExile
            | StaticCondition::OwnInExile(_)
            | StaticCondition::ExiledWith(_)
            | StaticCondition::TypesExiledWith(_)
            | StaticCondition::ExiledWithShareType => true,
            StaticCondition::CountAtLeast(c, _) => c.reads_exile(),
            StaticCondition::And(a, b) | StaticCondition::Or(a, b) => {
                a.reads_exile() || b.reads_exile()
            }
            StaticCondition::Not(a) | StaticCondition::AsCast(a) => a.reads_exile(),
            _ => false,
        }
    }

    /// Whether the condition reads the number of cards in a library ("as
    /// long as a library has twenty or fewer cards in it", Isleback
    /// Spawn), alone or inside "and", "or" or "not": a card entering or
    /// leaving a library must then invalidate the characteristics cache
    /// (`DefFlags::LIBRARY_STATIC`).
    #[must_use]
    pub fn reads_library(&self) -> bool {
        match self {
            StaticCondition::LibraryAtMost(_)
            | StaticCondition::YourLibraryAtLeast(_)
            | StaticCondition::LibraryEmpty => true,
            StaticCondition::And(a, b) | StaticCondition::Or(a, b) => {
                a.reads_library() || b.reads_library()
            }
            StaticCondition::Not(a) | StaticCondition::AsCast(a) => a.reads_library(),
            _ => false,
        }
    }

    /// "One or more events of this kind this turn".
    #[must_use]
    pub const fn happened(kind: TurnEvent, who: TurnWho) -> Self {
        StaticCondition::Happened {
            count: TurnCount::of(kind, who),
            cmp: Cmp::AtLeast,
            n: 1,
        }
    }

    /// Whether a static ability with this condition must be refreshed as
    /// the turn log counts an event (`CardDef::history_static`).
    #[must_use]
    pub fn refreshes_with_turn_log(&self) -> bool {
        match self {
            StaticCondition::Happened { count, .. } => count.kind.refreshes(),
            StaticCondition::And(a, b) | StaticCondition::Or(a, b) => {
                a.refreshes_with_turn_log() || b.refreshes_with_turn_log()
            }
            _ => false,
        }
    }
}

/// The cost a `StaticCondition::AltPaid` asks about. The first five are
/// the card's alternative cost (`CardDef::alt_cost`, CR 118.9), named
/// as its keyword or its mana; the others their own ways of casting.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum PaidCost {
    Surge,
    Spectacle,
    Freerunning,
    /// "If the {1}{B} cost was paid" (the Masteries).
    Mana,
    /// "If the alternative cost was paid".
    Alternative,
    Madness,
    /// "If this spell was foretold" (cast for its foretell cost).
    Foretold,
    /// "if it escaped" (CR 702.138c).
    Escaped,
}

/// What a "mana spent to cast" condition or count looks at (CR 601.2h).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum SpentKind {
    /// Mana of this color.
    Color(Color),
    /// Mana a Treasure made (CR 111.10a): its mana ability was activated
    /// while the spell was being paid for.
    Treasure,
    /// Any mana.
    Total,
    /// Mana a snow permanent made ("If {S} was spent to cast this
    /// spell", CR 107.4h): its mana ability was activated while the spell
    /// was being paid for.
    Snow,
    /// Colors of mana: "unless two or more colors of mana were spent to
    /// cast it" (Steel Exemplar), the count of `SpentMana::colors`.
    Colors,
    /// Colorless mana ("if {C} was spent to cast it", CR 106.1b).
    Colorless,
    /// Mana of any one color: the most of one color spent ("if at least
    /// three mana of the same color was spent", adamant on an artifact).
    SameColor,
    /// Mana creatures made ("if three or more mana from creatures was
    /// spent to cast it", Inga and Esika): their mana abilities were
    /// activated while the spell was being paid for.
    Creature,
    /// Mana a snow permanent made of one of the spell's own colors ("if
    /// {S} of any of that spell's colors was spent to cast it", Boreal
    /// Outrider; with `that` only).
    SnowOfItsColors,
}

/// What a definition's own text asks about the mana spent to cast it
/// (filled in by `CardPool::add`): whether casting it records what was
/// spent, and what the canonical payment then prefers to spend, so the
/// rider happens when the player can afford it. All zero for ordinary
/// cards, whose casts record nothing.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // one per kind of rider
pub struct SpentUse {
    /// Mana of each color (`Color as usize`) a condition wants.
    pub colors: [u8; 5],
    /// Treasures to spend first: 0, 1 ("if mana from a Treasure was
    /// spent"), or `u8::MAX` ("for each mana from a Treasure spent").
    pub treasure: u8,
    /// Converge: as many colors as the payment can include.
    pub converge: bool,
    /// "For each mana from a Cave spent": Caves first.
    pub cave: bool,
    /// "If {S} was spent", "the amount of {S} spent": snow permanents
    /// first.
    pub snow: bool,
    /// Anything is read, so the cast records what was spent.
    pub record: bool,
}

/// The player whose hand a `StaticCondition::PlayerHand` reads.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum HandPlayer {
    /// "that player": the player the ability triggered for ("At the
    /// beginning of each opponent's upkeep"), else the resolving spell's
    /// first targeted player ("Target player reveals ... Then if that
    /// player has more cards in hand than you").
    That,
    /// "defending player" (CR 506.2): the player the source is attacking,
    /// or the controller of the planeswalker (the protector of the battle)
    /// it is attacking.
    Defending,
    /// "an opponent has no cards in hand" (Rekindled Flame): any one
    /// opponent.
    Opponent,
    /// "a player has no cards in hand" (Lupine Prototype): any one player.
    Anyone,
}

/// What `StaticCondition::OpponentHasMore` compares.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum MoreWhat {
    Creatures,
    Life,
    CardsInHand,
}

/// A part of the turn an activation restriction names (CR 602.5b).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum TurnTime {
    /// "during your upkeep".
    YourUpkeep,
    /// "during an opponent's upkeep".
    OpponentUpkeep,
    /// "during combat" (CR 506.1: the combat phase's steps).
    Combat,
    /// "before attackers are declared": before the declare attackers step
    /// (of the turn's first combat).
    BeforeAttackers,
    /// "during your turn, before attackers are declared".
    YourTurnBeforeAttackers,
    /// "during the declare blockers step".
    DeclareBlockers,
    /// "during the end of combat step".
    EndOfCombat,
    /// "during your main phase" (CR 505.1).
    YourMain,
    /// "during your end step" (CR 513.1).
    YourEnd,
    /// "during the declare attackers step".
    DeclareAttackers,
    /// "during combat before blockers are declared".
    BeforeBlockers,
    /// "during combat after blockers are declared".
    AfterBlockers,
    /// "during the declare attackers step and only if you've been attacked
    /// this step": a creature attacks you (judged by the game state).
    AttackedThisStep,
}

impl TurnTime {
    /// Whether it is that part of the turn, for `you`.
    pub fn now(
        self,
        step: crate::turn::Step,
        active: crate::ids::PlayerId,
        you: crate::ids::PlayerId,
    ) -> bool {
        use crate::turn::Step;
        let before = matches!(
            step,
            Step::Untap | Step::Upkeep | Step::Draw | Step::PrecombatMain | Step::BeginningOfCombat
        );
        match self {
            TurnTime::YourUpkeep => step == Step::Upkeep && active == you,
            TurnTime::YourMain => step.is_main() && active == you,
            TurnTime::YourEnd => step == Step::End && active == you,
            TurnTime::OpponentUpkeep => step == Step::Upkeep && active != you,
            TurnTime::Combat => matches!(
                step,
                Step::BeginningOfCombat
                    | Step::DeclareAttackers
                    | Step::DeclareBlockers
                    | Step::FirstStrikeDamage
                    | Step::CombatDamage
                    | Step::EndOfCombat
            ),
            TurnTime::BeforeAttackers => before,
            TurnTime::YourTurnBeforeAttackers => before && active == you,
            TurnTime::DeclareBlockers => step == Step::DeclareBlockers,
            TurnTime::EndOfCombat => step == Step::EndOfCombat,
            TurnTime::DeclareAttackers | TurnTime::AttackedThisStep => {
                step == Step::DeclareAttackers
            }
            TurnTime::BeforeBlockers => {
                matches!(step, Step::BeginningOfCombat | Step::DeclareAttackers)
            }
            TurnTime::AfterBlockers => matches!(
                step,
                Step::DeclareBlockers
                    | Step::FirstStrikeDamage
                    | Step::CombatDamage
                    | Step::EndOfCombat
            ),
        }
    }
}

/// Kinds of counters (CR 122).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum CounterKind {
    PlusOnePlusOne,
    MinusOneMinusOne,
    /// Loyalty counters on a planeswalker (CR 306.5).
    Loyalty,
    /// Defense counters on a battle (CR 310.4b).
    Defense,
    /// CR 122.1d: as the permanent would untap, a stun counter is removed
    /// instead.
    Stun,
    /// Named counters with no rules of their own (CR 122.1): what cards
    /// count and remove.
    Charge,
    Oil,
    Spore,
    Depletion,
    Quest,
    Ki,
    Time,
    Tide,
    Shield,
    Age,
    Fade,
    Ice,
    Level,
    Lore,
    Page,
    Arrowhead,
    Javelin,
    Polyp,
    Healing,
    Mining,
    Scream,
    Credit,
    Brick,
    Currency,
    Sleep,
    Net,
    Flood,
    Glyph,
    Crystal,
    Unlock,
    Loot,
    Supply,
    Film,
    Possession,
    Wish,
    /// A named counter with no rules of its own (Drake Hatcher).
    Incubation,
    /// CR 122.1h: if a permanent with a finality counter on it would be
    /// put into a graveyard from the battlefield, it is exiled instead.
    Finality,
    /// Power/toughness counters other than +1/+1 and -1/-1 (CR 122.1a):
    /// each modifies power and toughness in layer 7c, and none annihilates
    /// with another (CR 704.5q is about +1/+1 and -1/-1 only).
    PlusOnePlusZero,
    PlusZeroPlusOne,
    PlusZeroPlusTwo,
    PlusOnePlusTwo,
    PlusTwoPlusTwo,
    MinusZeroMinusOne,
    MinusZeroMinusTwo,
    MinusOneMinusZero,
    MinusTwoMinusOne,
    MinusTwoMinusTwo,
    /// Keyword counters (CR 122.1b): the permanent has the keyword.
    Flying,
    FirstStrike,
    Trample,
    Lifelink,
    Deathtouch,
    Reach,
    Menace,
    Vigilance,
    Hexproof,
    Indestructible,
    DoubleStrike,
    /// A named counter with no rules of its own (Myojin of Night's Reach).
    Divinity,
    /// Plan counters on a Plan enchantment (no rules of their own).
    Plan,
    /// Named counters with no rules of their own (CR 122.1), added for
    /// the seventh wave's cards.
    Storage,
    Verse,
    Soul,
    Blood,
    Slime,
    Stash,
    Ingenuity,
    Blaze,
    Aim,
    Void,
    Omen,
    Memory,
    Luck,
    Hour,
    Hone,
    Growth,
    Fire,
    Fate,
    Devotion,
    Collection,
    Point,
    Carrion,
    Landmark,
    Nest,
    Bloodstain,
    Invasion,
    Skewer,
    Revival,
    Rev,
    Impostor,
    Fellowship,
    Dream,
    Dread,
    Coin,
    Chorus,
    Blight,
    Bait,
    Incarnation,
    /// Keyword counter (CR 122.1b): the permanent has decayed (Rot-Curse
    /// Rakshasa).
    Decayed,
    /// Zhao, the Moon Slayer.
    Conqueror,
    /// Brass's Tunnel-Grinder.
    Bore,
    /// Beckett Mariner, Impetuous Ensign.
    Promotion,
    /// Peace in Our Time.
    Peace,
    /// A haste counter (CR 122.1b): the permanent has haste.
    Haste,
    /// An exalted counter (CR 122.1b): the permanent has exalted (Emissary
    /// of Soulfire).
    Exalted,
    /// Named counters with no rules of their own (CR 122.1), added for
    /// the twenty-seventh wave's cards.
    Muster,
    Feather,
    Filibuster,
    Gem,
    Unity,
    Bounty,
    Acorn,
    Velocity,
    Egg,
    Hope,
    Gold,
    Bloodline,
    Study,
    Bribery,
    Ritual,
    Task,
    Tower,
    Pressure,
    Hoofprint,
    Doom,
    Harmony,
    Corpse,
    Eyeball,
    Ghostform,
    Awakening,
    Hatchling,
    Eon,
    Mannequin,
    Foreshadow,
    Influence,
    Palliation,
    Phylactery,
    Plague,
    Isolation,
    Night,
    Training,
    Book,
    Prey,
    Enlightened,
    Knowledge,
    Rejection,
    Phyresis,
    Invitation,
    Petrification,
    Ember,
    /// Faithbound Judge // Sinner's Judgment.
    Judgment,
    /// Investigator's Journal.
    Suspect,
    /// Not a kind: "remove a counter from this creature" (a cost), counters
    /// of every kind. `GameObject::counters` totals them; removing them
    /// takes -1/-1 counters first, then kinds that don't change power or
    /// toughness, then the rest (the engine chooses for the player).
    Any,
}

impl Keyword {
    /// Keywords that add payment helpers while casting (convoke,
    /// improvise, delve).
    pub fn helps_pay(set: KeywordSet) -> bool {
        set.contains(Keyword::Convoke)
            || set.contains(Keyword::Improvise)
            || set.contains(Keyword::Delve)
    }
}

/// What an attack or block tax applies to (`AbilityDef::CombatTax`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TaxScope {
    /// Creatures attacking the ability's controller ("Creatures can't
    /// attack you"), and with `planeswalkers` those attacking planeswalkers
    /// they control ("you or planeswalkers you control"). `those` is
    /// wording only: "for each of those creatures" rather than "for each
    /// creature they control that's attacking you".
    AttackingYou { planeswalkers: bool, those: bool },
    /// The creature this Aura enchants, attacking and/or blocking; its
    /// controller pays.
    Enchanted { attack: bool, block: bool },
    /// Each creature blocking the creature this Aura enchants ("can't be
    /// blocked unless defending player pays {3} for each creature they
    /// control that's blocking it").
    EnchantedBlocked,
    /// Every creature blocking, whoever controls it ("creatures can't
    /// block unless their controller pays {1} for each of those
    /// creatures", Archangel of Tithes): each blocker's controller pays.
    Blocking,
    /// The creature with the ability itself, attacking and/or blocking
    /// ("This creature can't attack or block unless you pay {2}.", Qal
    /// Sisma Behemoth): its controller pays.
    This { attack: bool, block: bool },
}

/// An attack or block tax (CR 508.1d, 509.1d): `generic` mana for each
/// creature in its scope, times `per` if any ("{1} for each card in your
/// hand", counted for the ability's controller as the declaration is
/// made), while `condition` (a pool condition) holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CombatTax {
    pub scope: TaxScope,
    pub generic: u32,
    pub per: Option<Num>,
    pub condition: Option<u16>,
}

impl CounterKind {
    /// +1/+1, the serde default of `Effect::SpellEntersWith::kind`.
    pub const fn plus_one() -> CounterKind {
        CounterKind::PlusOnePlusOne
    }

    /// Named kinds by their Oracle word ("stun", "first strike").
    pub const NAMED: [(&'static str, CounterKind); 143] = [
        ("stun", CounterKind::Stun),
        ("charge", CounterKind::Charge),
        ("oil", CounterKind::Oil),
        ("spore", CounterKind::Spore),
        ("depletion", CounterKind::Depletion),
        ("quest", CounterKind::Quest),
        ("ki", CounterKind::Ki),
        ("time", CounterKind::Time),
        ("tide", CounterKind::Tide),
        ("shield", CounterKind::Shield),
        ("age", CounterKind::Age),
        ("fade", CounterKind::Fade),
        ("ice", CounterKind::Ice),
        ("level", CounterKind::Level),
        ("lore", CounterKind::Lore),
        ("page", CounterKind::Page),
        ("arrowhead", CounterKind::Arrowhead),
        ("javelin", CounterKind::Javelin),
        ("polyp", CounterKind::Polyp),
        ("healing", CounterKind::Healing),
        ("mining", CounterKind::Mining),
        ("scream", CounterKind::Scream),
        ("credit", CounterKind::Credit),
        ("brick", CounterKind::Brick),
        ("currency", CounterKind::Currency),
        ("sleep", CounterKind::Sleep),
        ("net", CounterKind::Net),
        ("flood", CounterKind::Flood),
        ("glyph", CounterKind::Glyph),
        ("crystal", CounterKind::Crystal),
        ("unlock", CounterKind::Unlock),
        ("loot", CounterKind::Loot),
        ("supply", CounterKind::Supply),
        ("film", CounterKind::Film),
        ("possession", CounterKind::Possession),
        ("wish", CounterKind::Wish),
        ("incubation", CounterKind::Incubation),
        ("finality", CounterKind::Finality),
        ("flying", CounterKind::Flying),
        ("first strike", CounterKind::FirstStrike),
        ("trample", CounterKind::Trample),
        ("lifelink", CounterKind::Lifelink),
        ("deathtouch", CounterKind::Deathtouch),
        ("reach", CounterKind::Reach),
        ("menace", CounterKind::Menace),
        ("vigilance", CounterKind::Vigilance),
        ("hexproof", CounterKind::Hexproof),
        ("indestructible", CounterKind::Indestructible),
        ("double strike", CounterKind::DoubleStrike),
        ("divinity", CounterKind::Divinity),
        ("plan", CounterKind::Plan),
        ("storage", CounterKind::Storage),
        ("verse", CounterKind::Verse),
        ("soul", CounterKind::Soul),
        ("blood", CounterKind::Blood),
        ("slime", CounterKind::Slime),
        ("stash", CounterKind::Stash),
        ("ingenuity", CounterKind::Ingenuity),
        ("blaze", CounterKind::Blaze),
        ("aim", CounterKind::Aim),
        ("void", CounterKind::Void),
        ("omen", CounterKind::Omen),
        ("memory", CounterKind::Memory),
        ("luck", CounterKind::Luck),
        ("hour", CounterKind::Hour),
        ("hone", CounterKind::Hone),
        ("growth", CounterKind::Growth),
        ("fire", CounterKind::Fire),
        ("fate", CounterKind::Fate),
        ("devotion", CounterKind::Devotion),
        ("collection", CounterKind::Collection),
        ("point", CounterKind::Point),
        ("carrion", CounterKind::Carrion),
        ("landmark", CounterKind::Landmark),
        ("nest", CounterKind::Nest),
        ("bloodstain", CounterKind::Bloodstain),
        ("invasion", CounterKind::Invasion),
        ("skewer", CounterKind::Skewer),
        ("revival", CounterKind::Revival),
        ("rev", CounterKind::Rev),
        ("impostor", CounterKind::Impostor),
        ("fellowship", CounterKind::Fellowship),
        ("dream", CounterKind::Dream),
        ("dread", CounterKind::Dread),
        ("coin", CounterKind::Coin),
        ("chorus", CounterKind::Chorus),
        ("blight", CounterKind::Blight),
        ("bait", CounterKind::Bait),
        ("incarnation", CounterKind::Incarnation),
        ("decayed", CounterKind::Decayed),
        ("conqueror", CounterKind::Conqueror),
        ("bore", CounterKind::Bore),
        ("promotion", CounterKind::Promotion),
        ("peace", CounterKind::Peace),
        ("haste", CounterKind::Haste),
        ("muster", CounterKind::Muster),
        ("feather", CounterKind::Feather),
        ("filibuster", CounterKind::Filibuster),
        ("gem", CounterKind::Gem),
        ("unity", CounterKind::Unity),
        ("bounty", CounterKind::Bounty),
        ("acorn", CounterKind::Acorn),
        ("velocity", CounterKind::Velocity),
        ("egg", CounterKind::Egg),
        ("hope", CounterKind::Hope),
        ("gold", CounterKind::Gold),
        ("bloodline", CounterKind::Bloodline),
        ("exalted", CounterKind::Exalted),
        ("study", CounterKind::Study),
        ("bribery", CounterKind::Bribery),
        ("ritual", CounterKind::Ritual),
        ("task", CounterKind::Task),
        ("tower", CounterKind::Tower),
        ("pressure", CounterKind::Pressure),
        ("hoofprint", CounterKind::Hoofprint),
        ("doom", CounterKind::Doom),
        ("harmony", CounterKind::Harmony),
        ("corpse", CounterKind::Corpse),
        ("eyeball", CounterKind::Eyeball),
        ("ghostform", CounterKind::Ghostform),
        ("awakening", CounterKind::Awakening),
        ("hatchling", CounterKind::Hatchling),
        ("eon", CounterKind::Eon),
        ("mannequin", CounterKind::Mannequin),
        ("foreshadow", CounterKind::Foreshadow),
        ("influence", CounterKind::Influence),
        ("palliation", CounterKind::Palliation),
        ("phylactery", CounterKind::Phylactery),
        ("plague", CounterKind::Plague),
        ("isolation", CounterKind::Isolation),
        ("night", CounterKind::Night),
        ("training", CounterKind::Training),
        ("book", CounterKind::Book),
        ("prey", CounterKind::Prey),
        ("enlightened", CounterKind::Enlightened),
        ("knowledge", CounterKind::Knowledge),
        ("rejection", CounterKind::Rejection),
        ("phyresis", CounterKind::Phyresis),
        ("invitation", CounterKind::Invitation),
        ("petrification", CounterKind::Petrification),
        ("ember", CounterKind::Ember),
        ("judgment", CounterKind::Judgment),
        ("suspect", CounterKind::Suspect),
    ];

    /// Power/toughness counters by their Oracle name, with what each adds
    /// to power and toughness (CR 122.1a). "-0/-1" and "+0/+1" differ in
    /// sign only where the change is not zero, so the pair of numbers
    /// identifies the kind.
    pub const PT: [(&'static str, CounterKind, i32, i32); 12] = [
        ("+1/+1", CounterKind::PlusOnePlusOne, 1, 1),
        ("-1/-1", CounterKind::MinusOneMinusOne, -1, -1),
        ("+1/+0", CounterKind::PlusOnePlusZero, 1, 0),
        ("+0/+1", CounterKind::PlusZeroPlusOne, 0, 1),
        ("+0/+2", CounterKind::PlusZeroPlusTwo, 0, 2),
        ("+1/+2", CounterKind::PlusOnePlusTwo, 1, 2),
        ("+2/+2", CounterKind::PlusTwoPlusTwo, 2, 2),
        ("-0/-1", CounterKind::MinusZeroMinusOne, 0, -1),
        ("-0/-2", CounterKind::MinusZeroMinusTwo, 0, -2),
        ("-1/-0", CounterKind::MinusOneMinusZero, -1, 0),
        ("-2/-1", CounterKind::MinusTwoMinusOne, -2, -1),
        ("-2/-2", CounterKind::MinusTwoMinusTwo, -2, -2),
    ];

    /// The power/toughness counter with this change, if any.
    pub fn from_pt(power: i32, toughness: i32) -> Option<CounterKind> {
        CounterKind::PT
            .iter()
            .find(|(_, _, p, t)| *p == power && *t == toughness)
            .map(|(_, k, _, _)| *k)
    }

    /// What one counter of this kind adds to power and toughness (CR
    /// 613.4c), if it is a power/toughness counter.
    pub const fn pt(self) -> Option<(i32, i32)> {
        Some(match self {
            CounterKind::PlusOnePlusOne => (1, 1),
            CounterKind::MinusOneMinusOne => (-1, -1),
            CounterKind::PlusOnePlusZero => (1, 0),
            CounterKind::PlusZeroPlusOne => (0, 1),
            CounterKind::PlusZeroPlusTwo => (0, 2),
            CounterKind::PlusOnePlusTwo => (1, 2),
            CounterKind::PlusTwoPlusTwo => (2, 2),
            CounterKind::MinusZeroMinusOne => (0, -1),
            CounterKind::MinusZeroMinusTwo => (0, -2),
            CounterKind::MinusOneMinusZero => (-1, 0),
            CounterKind::MinusTwoMinusOne => (-2, -1),
            CounterKind::MinusTwoMinusTwo => (-2, -2),
            _ => return None,
        })
    }

    /// The Oracle word ("+1/+1", "stun").
    pub fn name(self) -> &'static str {
        if self == CounterKind::Loyalty {
            return "loyalty";
        }
        if self == CounterKind::Defense {
            return "defense";
        }
        if let Some((n, ..)) = CounterKind::PT.iter().find(|(_, k, ..)| *k == self) {
            return n;
        }
        CounterKind::NAMED
            .iter()
            .find(|(_, k)| *k == self)
            .map_or("?", |(n, _)| n)
    }

    /// A kind by its Oracle word ("+1/+0", "loyalty", "first strike").
    pub fn by_name(name: &str) -> Option<CounterKind> {
        if name == "loyalty" {
            return Some(CounterKind::Loyalty);
        }
        if name == "defense" {
            return Some(CounterKind::Defense);
        }
        CounterKind::PT
            .iter()
            .find(|(n, ..)| *n == name)
            .map(|(_, k, ..)| *k)
            .or_else(|| {
                CounterKind::NAMED
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, k)| *k)
            })
    }

    /// Whether it is a keyword counter for a triggered keyword (CR
    /// 122.1b: exalted, decayed): `GameState::trigger_counters`.
    pub const fn triggers(self) -> bool {
        matches!(self, CounterKind::Exalted | CounterKind::Decayed)
    }

    /// The keyword a keyword counter grants (CR 122.1b).
    pub const fn keyword(self) -> Option<Keyword> {
        Some(match self {
            CounterKind::Flying => Keyword::Flying,
            CounterKind::FirstStrike => Keyword::FirstStrike,
            CounterKind::Trample => Keyword::Trample,
            CounterKind::Lifelink => Keyword::Lifelink,
            CounterKind::Deathtouch => Keyword::Deathtouch,
            CounterKind::Reach => Keyword::Reach,
            CounterKind::Menace => Keyword::Menace,
            CounterKind::Vigilance => Keyword::Vigilance,
            CounterKind::Hexproof => Keyword::Hexproof,
            CounterKind::Indestructible => Keyword::Indestructible,
            CounterKind::DoubleStrike => Keyword::DoubleStrike,
            CounterKind::Decayed => Keyword::Decayed,
            CounterKind::Haste => Keyword::Haste,
            CounterKind::Exalted => Keyword::Exalted,
            _ => return None,
        })
    }
}

/// What a spell's target must be. One entry per "target" word in the text.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum TargetSpec {
    /// "any target": a creature, player, planeswalker, or battle (CR 115.4).
    Any,
    Creature,
    /// "target player or planeswalker".
    PlayerOrPlaneswalker,
    /// "target creature or planeswalker".
    CreatureOrPlaneswalker,
    /// "target land".
    Land,
    Player,
    /// "target tapped creature".
    TappedCreature,
    /// "target creature you control" (equip, CR 702.6a).
    CreatureYouControl,
    /// "target artifact, creature, or land".
    ArtifactCreatureOrLand,
    /// "target artifact or enchantment".
    ArtifactOrEnchantment,
    /// "target artifact".
    Artifact,
    /// "target enchantment".
    Enchantment,
    /// "target permanent".
    Permanent,
    /// "another target creature": a creature other than the ability's
    /// source.
    OtherCreature,
    /// "another target permanent".
    OtherPermanent,
    /// "target nonlegendary creature you control" (Kiki-Jiki).
    NonlegendaryCreatureYouControl,
    /// "target creature card in your graveyard" (Gravedigger).
    CreatureCardInYourGraveyard,
    /// "target Assembly-Worker creature" (Mishra's Factory): a creature with
    /// this subtype.
    CreatureWithSubtype(Subtype),
    /// "target spell": a spell on the stack (CR 115.1).
    Spell,
    /// "target creature spell".
    CreatureSpell,
    /// "target noncreature spell".
    NoncreatureSpell,
    /// An object on the stack (CR 115.1): "target spell or ability",
    /// "target activated or triggered ability", "target activated ability
    /// from an artifact source" (`source`: the ability's source has that
    /// card type, as it last existed if it has left). Mana abilities never
    /// use the stack, so are never targeted (CR 605.3b). `yours`: "...
    /// you control".
    OnStack {
        spells: bool,
        activated: bool,
        triggered: bool,
        source: Option<CardType>,
        #[serde(default)]
        yours: bool,
        /// "... with a single target" (CR 115.9a): one target was chosen
        /// for it as it was put on the stack.
        #[serde(default)]
        single: bool,
        /// "target instant spell, sorcery spell, activated ability, or
        /// triggered ability": a spell only if it is an instant or sorcery.
        #[serde(default)]
        instant_sorcery: bool,
        /// "target activated ability, triggered ability, or noncreature
        /// spell": a spell only if it isn't a creature spell.
        #[serde(default)]
        noncreature: bool,
        /// Printed as a list: "target spell, activated ability, or
        /// triggered ability" (the same objects as "spell or ability").
        #[serde(default)]
        listed: bool,
        /// More qualities, `STACK_*` bits: "you don't control", a
        /// colorless or legendary spell.
        #[serde(default)]
        quals: u8,
    },
    /// "target opponent".
    Opponent,
    /// "target opponent or planeswalker".
    OpponentOrPlaneswalker,
    /// "target artifact or creature".
    ArtifactOrCreature,
    /// "target player or battle".
    PlayerOrBattle,
    /// "target permanent or player" (Powerful Broker).
    PermanentOrPlayer,
    /// "target attacking or blocking creature".
    AttackingOrBlockingCreature,
    /// "target attacking creature".
    AttackingCreature,
    /// "target blocking creature".
    BlockingCreature,
    /// A battlefield object matching the pool's `n`th interned filter
    /// ("target nonblack creature", "target creature an opponent controls").
    Filtered(u16),
    /// A spell matching the filter ("target instant spell", "target
    /// artifact or enchantment spell"); judged on its characteristics.
    SpellFiltered(u16),
    /// One target that is a spell or a battlefield object matching the
    /// pool's `n`th filter ("target spell or creature", "target spell or
    /// permanent", CR 115.1).
    SpellOr(u16),
    /// A card in a graveyard matching the filter ("target card from a
    /// graveyard", "target instant card from your graveyard"); `who` is
    /// whose graveyard, judged from the caster. Several such targets of
    /// one ability with `who` `Any` come from a single graveyard ("up to
    /// two target cards from a single graveyard") unless `graveyards`
    /// ("up to two target cards from graveyards").
    GraveyardCard {
        filter: u16,
        who: Who,
        graveyards: bool,
    },
    /// A face-up card in exile matching the filter ("target exiled card
    /// with warp", "target card you own in exile that has an Adventure");
    /// `who` is its owner, judged from the caster. `linked`: only one of
    /// the cards the source's abilities exiled ("target creature card
    /// exiled with The Darkness Crystal", CR 607.2a).
    ExileCard {
        filter: u16,
        who: Who,
        linked: bool,
    },
    /// "up to two target creatures" (CR 601.2c, 115.1d): the pool's `n`th
    /// optional spec (`CardPool::up_to`). The caster may stop choosing at
    /// an optional target; the optional targets come last.
    UpTo(u16),
    /// "any target chosen at random", "target creature an opponent
    /// controls chosen at random" (Goblin Test Pilot, Scab-Clan Giant):
    /// the pool's `n`th spec (`CardPool::up_to`, shared with optional
    /// specs), the target picked at random among the legal ones as the
    /// ability is put on the stack (CR 601.2c, 603.3d), not by a player.
    Random(u16),
    /// "X target creatures", "one or two target creatures", "any number of
    /// target cards" (CR 601.2c): the pool's `n`th variable group
    /// (`CardPool::many`). One spec for the whole group, which is an
    /// ability's last; its targets fill the rest of the target list.
    Many(u16),
    /// "any other target": as `Any`, but not the source ("he deals damage
    /// ... to any other target") nor an object or player another of the
    /// ability's "target" words chose (Boulder Dash's "2 damage to any
    /// target and 1 damage to any other target").
    AnyOther,
    /// "any other target" of an Aura's ability in which the enchanted
    /// creature deals the damage ("When this Aura enters, enchanted
    /// creature deals damage equal to its power to any other target",
    /// Pain for All): as `AnyOther`, and not what the source is attached
    /// to either.
    AnyOtherHost,
    /// "any target that was dealt damage this turn" (Needle Drop): as
    /// `Any`, but only a player or permanent dealt damage this turn.
    AnyDamaged,
    /// "target player who lost life this turn" (Rix Maadi Guildmage; CR
    /// 119.3: `TurnEvent::LifeLost`).
    PlayerLostLife,
    /// "target player dealt damage by this creature this turn" (Wicked
    /// Akuba): the ability's source dealt damage to that player this turn
    /// (`GameState::damaged_players_this_turn`).
    PlayerDamagedBySource,
    /// "target player who was dealt combat damage by Hope of Ghirapur
    /// this turn": the ability's source dealt combat damage to that player
    /// this turn (`GameState::combat_damaged_players_this_turn`).
    PlayerCombatDamagedBySource,
    /// "target permanent or suspended card", "target nonland permanent or
    /// suspended card" (CR 702.62b): a permanent matching the pool's
    /// filter, or a card in exile that has suspend and a time counter on
    /// it (any owner's).
    PermanentOrSuspended(u16),
    /// "target creature on the battlefield or creature card in a
    /// graveyard" (Taskmaster, Mercenary Mimic): a permanent matching the
    /// pool's filter, or a card in any graveyard matching it.
    PermanentOrGraveyard(u16),
    /// "target instant or sorcery card from your graveyard or exiled card
    /// with flashback you own" (Sorceress's Schemes): a card in the
    /// caster's graveyard matching the pool's `grave` filter, or a face-up
    /// card the caster owns in exile matching `exile`.
    GraveyardOrExile {
        grave: u16,
        exile: u16,
    },
}

/// `TargetSpec::OnStack::quals`: "target activated or triggered ability
/// you don't control" (one an opponent controls).
pub const STACK_OTHERS: u8 = 1;
/// `TargetSpec::OnStack::quals`: "target triggered ability or colorless
/// spell": a spell only if it is colorless (CR 105.2c).
pub const STACK_COLORLESS: u8 = 1 << 1;
/// `TargetSpec::OnStack::quals`: "target activated ability, triggered
/// ability, or legendary spell": a spell only if it is legendary.
pub const STACK_LEGENDARY: u8 = 1 << 2;
/// `TargetSpec::OnStack::quals`: "target loyalty ability of a
/// planeswalker" (Verdant Command): an activated ability with a loyalty
/// cost (CR 606.3).
pub const STACK_LOYALTY: u8 = 1 << 3;

/// `CardDef::modes_if`: when a modal spell's larger choice is allowed.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct ModesIf {
    /// The pooled condition (`CardPool::condition`).
    pub cond: u16,
    /// "choose both instead": with the condition, only the sets of more
    /// than one mode ("you may choose both instead": any).
    pub must: bool,
}

/// A variable number of targets of one kind (CR 601.2c): at least `min`,
/// at most `max` (any number if `None`); X is the spell's X.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct ManyTargets {
    pub spec: TargetSpec,
    pub min: Num,
    pub max: Option<Num>,
    /// "with total mana value 3 or less": the chosen objects' printed
    /// mana values add up to at most this (CR 601.2c).
    #[serde(default)]
    pub total_mv: Option<Num>,
    /// "with different names" (CR 201.2): no two chosen objects share a
    /// name.
    #[serde(default)]
    pub different_names: bool,
    /// "up to one target nonland card of each card type from your
    /// graveyard" (Uldaros Theorix): one object for each card type, so
    /// the chosen objects must each stand for a different card type they
    /// have (`types_distinct`); `max` is unbounded.
    #[serde(default)]
    pub each_card_type: bool,
    /// "For each color, return up to one target card of that color from
    /// your graveyard" (All Suns' Dawn): one object for each color, so
    /// the chosen objects must each stand for a different color they have
    /// (`colors_distinct`); a colorless object fits none.
    #[serde(default)]
    pub each_color: bool,
}

/// Whether each type set can be given a different card type of its own
/// (a matching, CR 601.2c: "up to one target ... of each card type"; an
/// artifact creature card fills the artifact or the creature place).
pub fn types_distinct(sets: &[TypeSet]) -> bool {
    fn assign(sets: &[TypeSet], used: u16) -> bool {
        let Some((first, rest)) = sets.split_first() else {
            return true;
        };
        first
            .iter()
            .map(|t| 1u16 << (t as u16))
            .any(|bit| used & bit == 0 && assign(rest, used | bit))
    }
    sets.len() <= 9 && assign(sets, 0)
}

/// Whether each color set can be given a different color of its own (a
/// matching: "For each color, ... up to one target card of that color").
pub fn colors_distinct(sets: &[crate::mana::ColorSet]) -> bool {
    fn assign(sets: &[crate::mana::ColorSet], used: u8) -> bool {
        let Some((first, rest)) = sets.split_first() else {
            return true;
        };
        first
            .iter()
            .map(|c| 1u8 << (c as u8))
            .any(|bit| used & bit == 0 && assign(rest, used | bit))
    }
    sets.len() <= 5 && assign(sets, 0)
}

/// The spec the `i`th chosen target answers: a variable group's spec
/// (`TargetSpec::Many`, always last) repeats to the end of the list.
pub fn spec_for(specs: &[TargetSpec], i: usize) -> Option<TargetSpec> {
    specs.get(i).copied().or_else(|| {
        specs
            .last()
            .copied()
            .filter(|s| matches!(s, TargetSpec::Many(_)))
    })
}

impl TargetSpec {
    /// Targets on the stack.
    pub const fn is_spell(self) -> bool {
        matches!(
            self,
            TargetSpec::Spell
                | TargetSpec::CreatureSpell
                | TargetSpec::NoncreatureSpell
                | TargetSpec::SpellFiltered(_)
                | TargetSpec::OnStack { .. }
        )
    }

    /// Targets in graveyards.
    pub const fn is_graveyard(self) -> bool {
        matches!(
            self,
            TargetSpec::CreatureCardInYourGraveyard | TargetSpec::GraveyardCard { .. }
        )
    }

    /// Targets in exile.
    pub const fn is_exile(self) -> bool {
        matches!(self, TargetSpec::ExileCard { .. })
    }
}

/// What a player must pass to be among `Recipient::PlayersWhere`.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum PlayerTest {
    /// "who controls a multicolored creature": a permanent matching the
    /// pool's `n`th interned filter (judged for the source).
    Controls(u16),
    /// "who has three or more poison counters".
    PoisonAtLeast(u8),
    /// "with exactly 13 life".
    LifeExactly(i16),
    /// "who didn't discard a nonland card this way" (Kroxa, Titan of
    /// Death's Hunger): no card matching the pool's `n`th interned filter
    /// went from their hand to their graveyard in this resolution.
    DidntDiscard(u16),
}

/// Who or what an effect acts on.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Recipient {
    /// The controller of the `n`th target ("its controller"), as it last
    /// existed if it has left its zone.
    ControllerOf(usize),
    /// The owner of the `n`th target ("its owner").
    OwnerOf(usize),
    /// The owner of the source, as it last existed if it has left its
    /// zone ("Gandalf's owner shuffles him into their library and draws
    /// three cards").
    SourceOwner,
    /// The `n`th chosen target.
    Target(usize),
    /// Chosen targets `first..first + count` together ("up to two target
    /// creatures each get +1/+0").
    Targets(u8, u8),
    /// One of the still-legal targets `first..first + count`, picked at
    /// random as the effect happens ("Choose three target nonenchantment
    /// permanents. Destroy one of them at random.", Wild Swing; CR 608.2b:
    /// an illegal target isn't among those picked from).
    RandomTarget(u8, u8),
    /// The spell's or ability's controller ("you").
    You,
    /// Every opponent of the controller.
    EachOpponent,
    /// The ability's source ("this creature", "~"); for an ability of an
    /// object that changed zones, the object it became (CR 400.7).
    Source,
    /// The object whose action triggered the ability ("that creature").
    TriggeringObject,
    /// The card the triggering object became by the zone change that
    /// triggered the ability ("When enchanted creature dies, return that
    /// card to its owner's hand"): only that new object, while it exists
    /// (CR 400.7).
    TriggeringCard,
    /// The controller of the triggering object, as it last existed on the
    /// battlefield if it has left ("When enchanted creature dies, its
    /// controller draws a card", "that creature's controller").
    TriggeringController,
    /// The player whose action triggered the ability ("that player", or the
    /// active player for "at the beginning of each player's ..." triggers).
    TriggeringPlayer,
    /// The player the triggering creature is attacking.
    DefendingPlayer,
    /// "the attacking player" (Contested Game Ball, after "Whenever you're
    /// dealt combat damage"): the active player, who declared the
    /// attackers (CR 506.2).
    AttackingPlayer,
    /// Every creature on the battlefield.
    EachCreature,
    /// Every player in the game.
    EachPlayer,
    /// Every creature the controller controls.
    EachCreatureYouControl,
    /// Every permanent the controller controls.
    EachPermanentYouControl,
    /// The object a delayed trigger is about, only if it is still the same
    /// object (CR 400.7): "sacrifice it at the beginning of the next end
    /// step" does nothing once it has changed zones.
    SameObject,
    /// The object the previous effect of the same resolution created or
    /// moved ("that token", "that card").
    CreatedObject,
    /// Every token the most recent token-creating effect of the same
    /// resolution created ("Sacrifice those tokens at the beginning of the
    /// next end step"), those still on the battlefield.
    CreatedTokens,
    /// The permanents this resolution put onto the battlefield, still
    /// there ("Sacrifice those lands at the beginning of your next end
    /// step.", Will Riker, First in the Field; `ThisWay::PutOntoBattlefield`).
    PutOntoBattlefieldThisWay,
    /// "the creature tapped to pay this spell's additional cost" (Swallow
    /// Whole): the permanents the spell's costs tapped (`ThisWay::Tapped`),
    /// still on the battlefield.
    TappedThisWay,
    /// Every battlefield object matching the pool's `n`th interned filter
    /// ("all artifacts", "each creature with flying", "white creatures you
    /// control").
    Group(u16),
    /// `Group(g)` without the `n`th target ("Choose up to one target
    /// creature, then airbend all other creatures.", Avatar's Wrath): every
    /// matching battlefield object but that target, if chosen.
    GroupExceptTarget(u8, u16),
    /// The legal targets from the first index on that match the filter
    /// (as a group on the battlefield): "each of those creatures you
    /// don't control" after "tap X target creatures" (Lost in the Maze).
    TargetsWhere(u8, u16),
    /// One battlefield object matching the pool's `n`th interned filter,
    /// picked at random as the effect happens ("a creature an opponent
    /// controls chosen at random"), from the game's random number
    /// generator.
    RandomOf(u16),
    /// The players who didn't or couldn't do what the resolution's last
    /// per-player act asked ("Zoyowa deals 3 damage to each opponent who
    /// didn't", "Each opponent who can't discards a card";
    /// `ThisWayLog::declined`).
    Declined,
    /// Each player who controls the most permanents matching the pool's
    /// `n`th interned filter, ties included ("Each player who controls the
    /// most creatures investigates.", No Witnesses), judged as the effect
    /// happens.
    MostControl(u16),
    /// The players the resolution's last per-player "may" asked who did
    /// it ("Each player may shuffle their hand and graveyard into their
    /// library. Each player who does draws seven cards."; the asked less
    /// `ThisWayLog::declined`).
    Accepted,
    /// Each opponent who controls no permanent matching the pool's `n`th
    /// interned filter ("each opponent who doesn't control an Elf"),
    /// judged as the effect happens.
    OpponentsWithout(u16),
    /// Each player (`opponents`: each opponent of the controller) who
    /// passes the `test`, judged as the effect happens: "Each player who
    /// controls a multicolored creature draws a card." (Depopulate), "Each
    /// opponent who has three or more poison counters loses 3 life." (Feed
    /// the Infection), "Each player with exactly 13 life loses the game"
    /// (Triskaidekaphobia).
    PlayersWhere { opponents: bool, test: PlayerTest },
    /// Each player who doesn't have max speed (CR 702.179e: speed below
    /// 4; no speed is speed 0), judged as the effect happens: "It deals 2
    /// damage to each player who doesn't have max speed." (Outpace
    /// Oblivion).
    WithoutMaxSpeed,
    /// "the rest" after a choice (`Effect::ChooseFor`, `PlayerChooses`):
    /// the permanents that could have been chosen and weren't
    /// (`ThisWayLog::unchosen`), still on the battlefield ("Destroy the
    /// rest.", "then sacrifices the rest").
    Rest,
    /// Each permanent the resolution has dealt damage to so far ("A
    /// creature dealt damage this way can't be regenerated this turn", CR
    /// 608.2c), still on the battlefield.
    DamagedThisWay,
    /// The creatures the triggering spell targets, still on the
    /// battlefield: "Whenever you cast a spell that targets one or more
    /// creatures, those creatures gain flying until end of turn." (Storm,
    /// Windrider).
    TriggerSpellCreatures,
    /// What the source (an Aura or Equipment) is attached to ("enchanted
    /// creature", "equipped creature").
    Attached,
    /// The controller of what the source is attached to ("enchanted
    /// creature's controller").
    AttachedController,
    /// The owner of what the source is attached to ("enchanted creature
    /// deals 1 damage to its owner", Enslave).
    AttachedOwner,
    /// "the chosen player" (Stuffy Doll): the player the source chose as
    /// it entered (`Chosen::Player`), as it last existed once it has left.
    ChosenPlayer,
    /// "the chosen creature" (Dauntless Bodyguard): the permanent the
    /// source chose as it entered (`ChoiceKind::OtherCreatureYouControl`),
    /// while it is still that object on the battlefield.
    ChosenLinked,
    /// Each creature blocking the triggering object, or else the source
    /// ("each creature blocking it").
    BlockingIt,
    /// "each creature that convoked it" (CR 702.51c): the creatures tapped
    /// to convoke the source's spell, still on the battlefield
    /// (`GameState::convoked`).
    Convoked,
    /// The `n`th target and every other battlefield object matching the
    /// pool's `g`th filter, whose `same` relation is to that target
    /// ("target creature and all other creatures with the same name as
    /// that creature", "target creature and each other creature that
    /// shares a color with it").
    TargetAndGroup(usize, u16),
    /// What the source is attached to and every other battlefield object
    /// matching the pool's `g`th filter that shares a creature type with
    /// it (CR 205.3m): "Enchanted creature and other creatures that share
    /// a creature type with it get +1/+1 until end of turn." (Crown of
    /// Vigor). Judged against the host as it is, or as it last existed.
    AttachedAndSharing(u16),
    /// The controller and every battlefield object matching the pool's
    /// `n`th interned filter: "You and permanents you control gain
    /// hexproof until end of turn." (Dawn's Truce).
    YouAndGroup(u16),
    /// The cards the source's linked ability exiled ("the exiled card",
    /// CR 607.2a: Journey to Nowhere's "When this enchantment leaves the
    /// battlefield, return the exiled card ..."), still in exile; see
    /// `Effect::ExileLinked`.
    ExiledCard,
    /// The owners of the `ExiledCard` cards: "the exiled card's owner
    /// manifests dread" (Unidentified Hovership).
    ExiledCardOwner,
    /// The Aura or Equipment that granted the resolving ability to the
    /// permanent it is attached to, named in the quoted ability ("Equipped
    /// creature has '{1}, {T}: Tap target creature. Return Trusty
    /// Boomerang to its owner's hand.'"). Each grant is its own ability
    /// (CR 113.2c): two Boomerangs give two, each naming its own. Only in
    /// such an ability (`AbilityDef::names_granter`).
    Granter,
    /// The controller of the `Granter` ("{7}: Hold for Ransom's controller
    /// sacrifices it and draws a card"), as it last existed if it has
    /// left the battlefield.
    GranterController,
    /// The source's controller ("This Aura's controller sacrifices it,
    /// then draws two cards.", Soul Ransom, whose ability only an
    /// opponent may activate), as it last existed if it has left the
    /// battlefield (CR 608.2h).
    SourceController,
    /// Every player in the game other than the triggering player
    /// ("Whenever a player casts an instant or sorcery spell, each other
    /// player copies that spell.", Hive Mind).
    OthersThanTriggeringPlayer,
    /// The cards the source's abilities exiled (CR 607.2a), still in
    /// exile, that match the pool's `n`th filter: "Return all cards
    /// exiled with this artifact to their owner's hand", "each creature
    /// card exiled with this land".
    ExiledWith(u16),
    /// The permanents of the batch that triggered a "one or more ...
    /// enter" ability (CR 603.2c), matching the pool's `n`th filter:
    /// "Whenever one or more tokens your opponents control enter, for each
    /// of them, ..." (Kambal, Profiteering Mayor): the first
    /// `trigger_amount` such permanents on the battlefield that entered at
    /// or after the triggering object.
    Batch(u16),
    /// The objects of the batch that triggered a "one or more ..." ability
    /// (CR 603.2c), kept as it triggered (`GameState::stack_batches`),
    /// those still in the zone they were put into: "Whenever one or more
    /// land cards are put into your graveyard from your library, put them
    /// onto the battlefield tapped." (Hedge Shredder).
    BatchKept,
    /// The objects the most recent group of this resolution denoted
    /// (`Group`, `EachCreature`, `EachCreatureYouControl`,
    /// `EachPermanentYouControl`), those still on the battlefield: "Gain
    /// control of all artifacts your opponents control until end of turn.
    /// Untap them.", "Put a +1/+1 counter on each creature token you
    /// control. They gain trample". The same objects even if they no
    /// longer match the group's filter (CR 608.2c).
    ThoseObjects,
    /// "those spells" after "copy that spell" (Spinerock Tyrant: "If you
    /// do, those spells gain wither."): the spells `Effect::CopySpells`
    /// copied and the copies it made (`ThisWayLog::group`), those still on
    /// the stack.
    ThoseSpells,
    /// The cards this resolution exiled, still in exile ("Until end of
    /// turn, you may cast cards exiled this way without paying their mana
    /// costs.", "those cards"; `ThisWay::Exiled`).
    ExiledThisWay,
    /// "the card you own exiled this way and each other card exiled this
    /// way with lesser mana value than it" (Triple Triad): of the cards
    /// this resolution exiled, still in exile, the controller's own (the
    /// first) and those with lesser mana value; none without one of the
    /// controller's own.
    ExiledThisWayYoursAndLesser,
    /// Every spell and ability on the stack an opponent of the effect's
    /// controller controls ("Counter all spells your opponents control
    /// and all abilities your opponents control", Glen Elendra's Answer).
    OpponentsStack,
    /// Every spell on the stack other than the source, whoever controls
    /// it ("Counter all other spells.", Swift Silence); abilities aren't
    /// spells.
    OtherSpells,
    /// Every activated and triggered ability on the stack, whoever
    /// controls it ("counter all abilities", Summary Dismissal).
    StackAbilities,
    /// The source only while it is still the permanent it was (CR 400.7):
    /// "Put this creature and target creature on top of their owners'
    /// libraries" (Void Stalker) moves nothing of a source that has died
    /// since the ability was activated.
    SourcePermanent,
    /// "If an ability of an artifact, creature, or planeswalker is
    /// countered this way, that permanent ..." (Tishana's Tidebinder): the
    /// sources of the abilities this resolution countered
    /// (`ThisWayLog::countered_sources`), still on the battlefield and
    /// matching the pool's `n`th filter as the effect happens.
    CounteredSources(u16),
}

/// How long a "becomes a copy" effect lasts (CR 611.2b).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum CopyUntil {
    #[default]
    Permanent,
    /// "until end of turn" (CR 514.2).
    EndOfTurn,
    /// "until your next turn": the effect's controller's.
    YourNextTurn,
    /// "until this Aura leaves the battlefield" (Secret Invasion): while
    /// the effect's source is on the battlefield (CR 611.2b).
    ThisLeaves,
    /// "for as long as this Equipment remains attached to it" (Assimilation
    /// Aegis): while the source is attached to the copy.
    WhileAttached,
    /// "until the next end step" (Niko, Light of Hope): ends as the next
    /// end step begins.
    NextEndStep,
}

/// What a life total becomes (`Effect::LifeBecomes`, CR 119.5).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum LifeTo {
    /// "becomes 10", "becomes the number of creatures they control".
    Amount(Num),
    /// "becomes equal to your starting life total" (CR 103.4).
    Starting,
    /// "becomes the highest life total among all players".
    Highest,
    /// "becomes the lowest life total among all players".
    Lowest,
    /// "becomes half their starting life total, rounded down" (Torgaar,
    /// Famine Incarnate; CR 103.4, 107.1a).
    HalfStartingDown,
}

/// A number in an effect's text: a constant, or X as chosen when the spell
/// was cast (CR 107.3).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Num {
    N(u32),
    X,
    /// "X plus 1": X and then some (Meteor Shower).
    XPlus(u32),
    /// "twice X": X times this (Torch the Witness).
    XTimes(u32),
    /// "three minus X": this less X, never below 0 (Slumbering Trudge,
    /// CR 107.1b).
    NMinusX(u32),
    /// The `i`th of the source card's `CardDef::counts` ("the number of
    /// creatures you control"), evaluated as the effect happens
    /// (`GameState::eval_num`).
    Count(u8),
    /// "that much": the triggering event's amount (damage dealt).
    ThatMuch,
    /// "twice that many": the triggering event's amount times this ("mill
    /// twice that many cards", Angel of Suffering).
    ThatMuchTimes(u32),
}

impl Num {
    /// One (a serde default).
    pub const fn one() -> Num {
        Num::N(1)
    }

    /// The value without game state: a count is 0 here (see
    /// `GameState::eval_num`).
    pub const fn eval(self, x: u32) -> u32 {
        match self {
            Num::N(n) => n,
            Num::X => x,
            Num::XPlus(n) => x.saturating_add(n),
            Num::XTimes(n) => x.saturating_mul(n),
            Num::NMinusX(n) => n.saturating_sub(x),
            Num::Count(_) | Num::ThatMuch | Num::ThatMuchTimes(_) => 0,
        }
    }

    /// A value for heuristics that have no X in hand.
    pub const fn hint(self) -> u32 {
        match self {
            Num::N(n) => n,
            Num::X | Num::Count(_) | Num::ThatMuch => 3,
            Num::XPlus(n) => 3 + n,
            Num::XTimes(n) | Num::ThatMuchTimes(n) => 3 * n,
            Num::NMinusX(n) => n.saturating_sub(3),
        }
    }
}

impl From<u32> for Num {
    fn from(n: u32) -> Self {
        Num::N(n)
    }
}

/// Effects of spells and abilities.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // filters are held inline, as in `AbilityDef`
pub enum Effect {
    DealDamage {
        amount: Num,
        to: Recipient,
    },
    /// +N/+N until end of turn (CR 611.2a; layer 7c).
    Pump {
        power: i32,
        toughness: i32,
        to: Recipient,
    },
    /// "+1/+1 for each creature you control", "+X/+0": `power` and
    /// `toughness` times `times`, until end of turn.
    PumpVar {
        power: i32,
        toughness: i32,
        times: Num,
        to: Recipient,
    },
    Destroy {
        to: Recipient,
    },
    GainLife {
        amount: Num,
        who: Recipient,
    },
    LoseLife {
        amount: Num,
        who: Recipient,
    },
    /// "loses half their life, rounded up" (CR 107.1a): each recipient
    /// player loses half their life total, rounded up (none at 0 or less).
    LoseHalfLife {
        who: Recipient,
    },
    /// "You lose the game." (CR 104.3e): each recipient player loses,
    /// unless they can't lose the game.
    LoseGame {
        who: Recipient,
    },
    DrawCards {
        count: Num,
        who: Recipient,
    },
    /// Put counters on a permanent (CR 122.6).
    AddCounters {
        kind: CounterKind,
        count: Num,
        to: Recipient,
    },
    /// "Put a stun counter on one of them." (Aerith Rescue Mission): the
    /// controller chooses one of `of`'s objects still on the battlefield
    /// as it resolves (CR 608.2d) and puts the counters on it alone.
    AddCountersOneOf {
        kind: CounterKind,
        count: Num,
        of: Recipient,
    },
    /// "For each color, put a +1/+1 counter on a Dragon you control of
    /// that color. If you put +1/+1 counters on five Dragons this way, you
    /// win the game." (Call the Spirit Dragons): for white, blue, black,
    /// red, and green in turn, the controller chooses one of their
    /// permanents matching `filter` of that color as it resolves (CR
    /// 608.2d; the same one may be chosen for several colors) and puts the
    /// counters on it; with `win_at` above zero, the controller wins (CR
    /// 104.2b) if counters were put on that many different permanents.
    CountersEachColor {
        kind: CounterKind,
        count: Num,
        filter: ObjFilter,
        win_at: u8,
    },
    /// "Put up to X +1/+0 counters on this creature. This ability can't
    /// cause the total number of +1/+0 counters on this creature to be
    /// greater than four." (the Clockwork creatures): `count` counters, but
    /// none past `cap` in all (`u32::MAX`: no cap, "If it's a Saga, put up
    /// to three lore counters on it.", Esper Terra). "Up to": the
    /// controller chooses how many as it resolves, as many as it may
    /// first.
    AddCountersCapped {
        kind: CounterKind,
        count: Num,
        to: Recipient,
        cap: u32,
    },
    /// "deals 3 damage divided as you choose among one, two, or three
    /// targets" (CR 601.2d): `to` is a variable target group
    /// (`Recipient::Targets`); each target is dealt what the caster
    /// assigned it when casting.
    DealDamageDivided {
        amount: Num,
        to: Recipient,
    },
    /// "deals X damage divided evenly, rounded down, among any number of
    /// targets" (Fireball): as it resolves, each recipient still legal is
    /// dealt `amount` divided by how many of them there are, rounded down
    /// (nothing is chosen, so nothing is announced on casting).
    DealDamageEvenly {
        amount: Num,
        to: Recipient,
    },
    /// "Distribute two +1/+1 counters among one or two target creatures"
    /// (CR 601.2d), divided like `DealDamageDivided`.
    DistributeCounters {
        kind: CounterKind,
        count: Num,
        to: Recipient,
    },
    /// Return a card to its owner's hand (from the battlefield or a
    /// graveyard).
    ReturnToHand {
        what: Recipient,
    },
    /// Remove counters from a permanent.
    RemoveCounters {
        kind: CounterKind,
        count: Num,
        to: Recipient,
    },
    /// Remove all counters from the recipient (Vampire Hexmage).
    RemoveAllCounters {
        to: Recipient,
    },
    /// "If that creature has haste and Super-Adaptoid doesn't, put a haste
    /// counter on Super-Adaptoid. Do the same for flying, ...": for each
    /// keyword counter kind in turn, one on the source if `from` has that
    /// keyword and the source doesn't (CR 122.1b).
    KeywordCountersFrom {
        from: Recipient,
        kinds: Vec<CounterKind>,
    },
    /// "Remove a counter from target permanent": one counter of a kind
    /// the controller chooses among those on it. With `up_to` N, "remove
    /// up to three counters from target creature": up to N counters, one
    /// at a time, each of a kind chosen (or stop).
    RemoveCounterChosen {
        to: Recipient,
        #[serde(default)]
        up_to: u8,
        /// "Remove up to X counters from target permanent" (Hex
        /// Parasite): the limit is the resolution's X (`up_to` unused),
        /// and X becomes the number removed ("for each counter removed
        /// this way").
        #[serde(default)]
        up_to_x: bool,
        /// "Remove up to four charge counters from target noncreature
        /// artifact" (Gremlin Mine): only counters of this kind, the
        /// controller choosing how many.
        #[serde(default)]
        kind: Option<CounterKind>,
    },
    /// "Choose a counter on target enchantment you control. Put another
    /// counter of that kind on it." (Dathon, His Heart Open): one counter
    /// of a kind the controller chooses among those on it (none if it has
    /// none).
    AddCounterChosen {
        to: Recipient,
    },
    /// "For each kind of counter on target permanent, put another counter
    /// of that kind on it or remove one from it." (Quarry Hauler): a
    /// choice for each kind on it as it resolves.
    AddOrRemoveEachKind {
        to: Recipient,
    },
    /// "choose a kind of counter at random that this creature doesn't
    /// have on it from among flying, ..., and +1/+1. Put a counter of
    /// that kind on this creature." (Crystalline Giant): one of `kinds`
    /// the recipient has none of, at random (none if it has them all).
    RandomCounterKind {
        kinds: Vec<CounterKind>,
        to: Recipient,
    },
    /// "Put your choice of a reach counter, a vigilance counter, or a
    /// trample counter on it" (Invoke the Ancients, Vivien, Monsters'
    /// Advocate): for each recipient in turn, a counter of one of `kinds`,
    /// the controller choosing which (CR 122.1b).
    ChosenCounterKind {
        kinds: Vec<CounterKind>,
        to: Recipient,
    },
    /// "For as long as Lwaxana Troi remains tapped, if a triggered ability
    /// of that creature triggers, that ability triggers an additional
    /// time." (CR 603.2d): from now until the source untaps or leaves the
    /// battlefield (`GameState::trigger_again_links`); nothing if it is
    /// untapped as this resolves (the card's ruling).
    TriggerAgainWhileTapped {
        to: Recipient,
    },
    /// Give the recipient a regeneration shield until end of turn (CR
    /// 701.15).
    Regenerate {
        to: Recipient,
    },
    /// Destroy; "it can't be regenerated" (CR 701.7c).
    DestroyNoRegen {
        to: Recipient,
    },
    /// The recipient player puts the top `count` cards of their library into
    /// their graveyard (CR 701.13).
    Mill {
        count: Num,
        who: Recipient,
    },
    /// The recipient player exiles the top card of their library (ingest,
    /// CR 702.115a), or the top `count` cards ("Exile the top three cards
    /// of your library.", "Each opponent exiles the top card of their
    /// library.").
    ExileTop {
        who: Recipient,
        #[serde(default = "Num::one")]
        count: Num,
        /// "... face down" (CR 406.3): `Down` nobody may look at them
        /// (Bomat Courier), `Look` the controller may ("Exile the top card
        /// of your library face down and look at it").
        #[serde(default)]
        face: ExileFace,
    },
    /// The controller gets an emblem (CR 114) with this definition's
    /// abilities, in the command zone; with `who`, each player it names
    /// does ("Target opponent gets an emblem with ...", Garruk, Apex
    /// Predator: that player owns and controls it, CR 114.2).
    CreateEmblem {
        emblem: CardRef,
        #[serde(default)]
        who: Option<Recipient>,
    },
    /// Counter a spell or ability (CR 701.5): a spell goes to its owner's
    /// graveyard, or where `dest` says ("If that spell is countered this
    /// way, exile it instead of putting it into its owner's graveyard"); an
    /// ability just leaves the stack (CR 701.5a).
    Counter {
        to: Recipient,
        dest: CounteredTo,
    },
    /// "Change the target of target spell or ability with a single
    /// target" (CR 115.7a): the effect's controller changes that object's
    /// target to another one legal for it, if there is one; otherwise it
    /// is unchanged.
    ChangeTarget {
        what: Recipient,
    },
    /// "Change a target of target spell or ability to this creature."
    /// (Spellskite, CR 115.7b): one target of the recipient that this
    /// effect's source could be a legal new target for becomes it (the
    /// effect's controller choosing which, with several); with none, nothing
    /// changes. `a`: "a target" (rendering only; "the target" otherwise).
    ChangeTargetToThis {
        what: Recipient,
        a: bool,
    },
    /// "change the target to enchanted creature if able" (Captured by the
    /// Consulate, CR 115.7): as `ChangeTargetToThis`, the new target the
    /// first object of `to` (on the battlefield) instead of the source;
    /// unchanged if it couldn't be a legal target.
    ChangeTargetTo {
        what: Recipient,
        to: Recipient,
    },
    /// "You may choose new targets for that spell" (CR 115.7d): the
    /// effect's controller may change any of the recipient spell's or
    /// ability's targets to others legal for it. `how` 1 is "you may
    /// change any targets of" (CR 115.7c, each target kept or changed to
    /// another legal one: the same choices); 2 is "you may change the
    /// targets of" (CR 115.7a: unless every target is changed to another
    /// legal target, none is).
    NewTargets {
        what: Recipient,
        #[serde(default)]
        how: u8,
    },
    /// "Counter target spell unless its controller pays {N}" (CR 701.5?):
    /// the controller may pay; if they do not, it is countered. An {X} in
    /// `mana` is `x` as the effect resolves ("unless its controller pays
    /// {1} for each card in your hand", "{X}, where X is its mana value").
    CounterUnlessPays {
        to: Recipient,
        mana: ManaCost,
        x: Num,
        dest: CounteredTo,
        /// "unless its controller discards a card" (Reality Smasher): the
        /// payment is that many cards of the controller's choice instead
        /// (`mana` empty); `u8::MAX`, "discards their hand" (Perplex),
        /// payable with any hand.
        #[serde(default)]
        discard: u8,
    },
    /// Scry N (CR 701.18): the controller puts any of the top N cards of
    /// their library on the bottom, the rest back on top.
    Scry {
        count: Num,
        /// Who scries: the controller, or each player or opponent in turn
        /// order ("each player may scry 1", CR 101.4), each looking at
        /// their own library.
        who: Recipient,
    },
    /// "It becomes night." (`Some(true)`), "It becomes day.", "If it's
    /// night, it becomes day. Otherwise, it becomes night." (`None`; CR
    /// 731.1).
    BecomeDayNight {
        night: Option<bool>,
    },
    /// "Redistribute any number of players' life totals." (Reverse the
    /// Sands): the controller assigns the players' life totals among
    /// them, each getting one back; each gains or loses the life to reach
    /// it (as CR 701.12c's exchange). Players whose life total can't
    /// change keep theirs.
    RedistributeLife,
    /// "Exchange your hand and graveyard." (Harness Infinity; CR
    /// 701.12a): the controller's hand cards go to their graveyard and
    /// their graveyard cards to their hand, at once.
    ExchangeHandGraveyard,
    /// Fateseal N (CR 701.29a): the controller looks at the top N cards
    /// of an opponent's library and puts any of them on the bottom, the
    /// rest back on top.
    Fateseal {
        count: Num,
    },
    /// Surveil N (CR 701.42): like scry, into the graveyard instead.
    Surveil {
        count: Num,
    },
    /// "Search your library for a basic land card, reveal it, put it into
    /// your hand, then shuffle" (CR 701.19): up to `count` cards matching
    /// `filter` (judged on their printed characteristics); the searcher
    /// may fail to find (CR 701.19b). `who` searches their own library
    /// ("Its controller may search their library ...": with `may`, they
    /// may decline before finding anything, and then don't shuffle);
    /// `reveal`: what is found is revealed ("reveal it"), so a card put
    /// into a hand is known to every player until it moves.
    Search {
        filter: ObjFilter,
        count: Num,
        to: SearchTo,
        who: Recipient,
        may: bool,
        reveal: bool,
        /// "search your library and/or graveyard": the graveyard's cards
        /// may be found too; the library is shuffled only if a card was
        /// found there or none was found at all.
        #[serde(default)]
        graveyard: bool,
        /// "a card named Ajani, Valiant Protector": only cards with this
        /// name (another card's, so by name rather than definition); "a
        /// card named X or Y" joins the names with `|`.
        #[serde(default)]
        name: Option<Box<str>>,
        /// Several differently-filtered cards, more zones, "with
        /// different names", a destination by the found card.
        #[serde(default)]
        more: Option<Box<SearchMore>>,
    },
    /// "Put target creature on top of its owner's library", "on the
    /// bottom", "second from the top", "Its owner puts it on their choice
    /// of the top or bottom of their library", "shuffles it into their
    /// library" (the owner makes any choice).
    PutInLibrary {
        what: Recipient,
        place: LibraryPlace,
    },
    /// "Put target creature card with mana value X exiled with this
    /// creature into its owner's graveyard", "Put each card exiled with
    /// this artifact into its owner's graveyard" (CR 400.3): the
    /// recipients still in exile.
    PutInGraveyard {
        what: Recipient,
    },
    /// "Each opponent sacrifices a creature of their choice" (an edict):
    /// each player chooses `count` permanents matching the filter.
    SacrificeChosen {
        who: Recipient,
        filter: ObjFilter,
        count: Num,
    },
    /// "Return a land you control to its owner's hand": the recipient
    /// player chooses `count` of their permanents matching the filter.
    ReturnChosen {
        who: Recipient,
        filter: ObjFilter,
        count: Num,
    },
    /// "Target opponent exiles a creature they control": the recipient
    /// player chooses `count` of their permanents matching the filter and
    /// exiles them.
    ExileChosen {
        who: Recipient,
        filter: ObjFilter,
        count: Num,
    },
    /// "Target opponent exiles two cards from their hand" (with
    /// `graveyard`, "a card from their graveyard"): each recipient player
    /// chooses `count` cards there and exiles them.
    ExileFromHand {
        count: Num,
        who: Recipient,
        graveyard: bool,
        /// "... from your hand face down" (CR 406.3): linked to the
        /// source (CR 607.2a), for "cards exiled with this creature" and
        /// "those cards".
        #[serde(default)]
        face: ExileFace,
        /// "Exile all cards from your hand face down.": every card, no
        /// choice (`count` is unused).
        #[serde(default)]
        all: bool,
        /// "then they exile a nonland card from their graveyard": only
        /// cards matching this, judged as cards.
        #[serde(default)]
        filter: Option<ObjFilter>,
    },
    /// "Exile all cards from your library face down." (Inverter of
    /// Truth), "each player exiles all but the bottom six cards of their
    /// library face down" (Doomsday Excruciator): each recipient player
    /// exiles their library from the top down, leaving the bottom `keep`
    /// cards (none with as many or fewer).
    ExileLibrary {
        who: Recipient,
        keep: u32,
        face: ExileFace,
    },
    /// "Draw two cards, then discard one of them.": the controller draws
    /// `draw` cards, then discards `discard` of the cards drawn this way.
    DrawDiscardDrawn {
        draw: Num,
        discard: Num,
    },
    /// "Target opponent reveals their hand. You choose a nonland card from
    /// that player's graveyard or hand and exile it.": the recipient
    /// reveals their hand, then the controller picks one card matching
    /// `filter` among the recipient's graveyard and hand.
    ExileFromGraveyardOrHand {
        who: Recipient,
        filter: ObjFilter,
        /// "You choose a nonland card from it or a card from their
        /// graveyard." (Agonizing Remorse): `filter` judges the hand's
        /// cards only; any graveyard card may be chosen.
        #[serde(default)]
        hand_only: bool,
    },
    /// "Target creature loses flying until end of turn".
    Strip {
        keywords: KeywordSet,
        to: Recipient,
    },
    /// "Target player reveals their hand" / "Look at target player's
    /// hand": information only.
    RevealHand {
        who: Recipient,
    },
    /// "reveals a card at random from their hand": one card of each
    /// player's hand, picked at random, is revealed.
    RevealRandom {
        who: Recipient,
    },
    /// "discards a card at random".
    DiscardRandom {
        count: Num,
        who: Recipient,
    },
    /// "Roll a d20." (CR 706): the controller rolls a `sides`-sided die,
    /// then the row of the results table whose range holds the result
    /// happens (CR 706.3a), if any. The roll draws on the game's random
    /// number generator like a shuffle, so a game replays from its seed.
    RollDie {
        sides: u8,
        rows: Vec<DieRow>,
    },
    /// "Starting with you, each player votes for sprout or harvest." (CR
    /// 701.38a): each player in turn order from the controller votes for
    /// one of `options` choices, words with no rules meaning (CR
    /// 701.38b). The tally is the resolution's (`CountExpr::Votes`: "for
    /// each sprout vote").
    Vote {
        options: u8,
        /// The words voted for, in printed order ("sprout", "harvest"),
        /// to name the choices.
        #[serde(default)]
        words: Vec<String>,
    },
    /// "Starting with you, each player votes for an artifact, creature, or
    /// enchantment card in your graveyard. Return each card with the most
    /// votes or tied for most votes to your hand." (CR 701.38): the votes
    /// are for cards in the controller's graveyard matching `filter`.
    VoteReturn {
        filter: ObjFilter,
    },
    /// "Flip a coin. If you win the flip, ..." (CR 705): the controller
    /// calls it and wins half the time (CR 705.2), drawing on the game's
    /// random number generator; `won` happens if they win.
    FlipCoin {
        won: Vec<Effect>,
        /// "When you lose the flip, ..." (Breeches, the Blastmaker): what
        /// losing it does. Either branch's effects run with the
        /// resolution's `did` set, so a reflexive ability there (CR
        /// 603.12) triggers; afterwards `did` is whether the flip was won.
        lost: Vec<Effect>,
        /// "Flip a coin. If it comes up heads, ... If it comes up tails,
        /// ..." (Odds // Ends): no call is made, so nobody wins or loses
        /// the flip ("whenever you win a coin flip" doesn't trigger);
        /// `won` is what heads does, `lost` what tails does.
        #[serde(default)]
        no_call: bool,
    },
    /// "Flip five coins." (CR 705): flips `n` coins, no call made; the
    /// heads are counted for `CountExpr::CoinsHeads`.
    FlipCoins(u8),
    /// "Flip a coin until you lose a flip." (Mirror March; CR 705): the
    /// controller calls each flip; the flips won are counted for
    /// `CountExpr::CoinsHeads` ("for each flip you won").
    FlipUntilLose,
    /// "Flip a coin until you lose a flip or choose to stop flipping. If
    /// you lose a flip, Fiery Gambit has no effect. If you win one or more
    /// flips, ... If you win two or more flips, ..." (Fiery Gambit; CR
    /// 705): after each flip won the controller chooses whether to flip
    /// again; a flip lost ends it with nothing else happening; otherwise
    /// tier `i` happens if `i + 1` or more flips were won.
    FlipUntilLoseOrStop {
        tiers: Vec<Vec<Effect>>,
    },
    /// "flip a coin for each creature that isn't a Demon, Devil, or Imp.
    /// Destroy each creature whose coin comes up tails." (Rakdos, the
    /// Showstopper; CR 705): a coin, no call made, for each object `to`
    /// names; those whose coin came up tails are destroyed together.
    DestroyOnTails {
        to: Recipient,
    },
    /// "For each nonland permanent, choose a player at random. Then each
    /// player gains control of each permanent for which they were chosen.
    /// Untap those permanents." (Scrambleverse; CR 613.1b): a player
    /// picked at random for each object `of` names gains control of it
    /// indefinitely; then each of them untaps.
    ScrambleControl {
        of: Recipient,
    },
    /// "choose a card at random in your graveyard. If it's a creature
    /// card, put it onto the battlefield. Otherwise, put it into your
    /// hand." (Deadbridge Chant): the card is "it" afterwards.
    RandomGraveyardCard,
    /// "that player reveals a card at random from their hand. If it's a
    /// land card, the player puts it onto the battlefield. Otherwise, the
    /// player casts it without paying its mana cost if able." (Wild
    /// Evocation): the cast is made as the resolution finishes.
    RevealRandomLandOrCast {
        who: Recipient,
    },
    /// "then reorder your graveyard as you choose" (Fossil Find): the
    /// controller picks the cards from the top down.
    ReorderGraveyard,
    /// "Search your library for three creature cards and reveal them. If
    /// you reveal three cards with different names, choose one of them at
    /// random and put that card into your hand. Shuffle the rest into your
    /// library." (Signal the Clans; CR 701.23): up to `n` cards matching
    /// `filter`, then one at random into the hand only if `n` were found
    /// with different names.
    SearchRandomOfDifferent {
        filter: ObjFilter,
        n: u8,
    },
    /// "If any of those results was 10 or higher, draw a card." (Farideh,
    /// Devil's Chosen): after "Whenever you roll one or more dice", the
    /// effects happen if the roll's result (the trigger's amount, before
    /// any modifier) is at least `n`.
    IfRolledAtLeast(u32, Vec<Effect>),
    /// "target opponent chooses a permanent they control at random and
    /// sacrifices it. If a nonland permanent is sacrificed this way,
    /// repeat this process." (Tyrant of Discord): each player `who` names
    /// sacrifices permanents picked at random until a land is sacrificed
    /// or none is left.
    SacrificeRandomUntilLand {
        who: Recipient,
    },
    /// "You and target opponent each flip a coin. Mana Clash deals 1
    /// damage to each player whose coin comes up tails. Repeat this
    /// process until both players' coins come up heads on the same flip."
    /// (Mana Clash; CR 705, no call made): the controller and the first
    /// player `with` names.
    FlipDamageUntilHeads {
        with: Recipient,
    },
    /// "Look at the top eight cards of your library. Exile four of them at
    /// random, then put the rest on top of your library in any order."
    /// (Orcish Librarian): the controller orders the rest, the card chosen
    /// last on top.
    LookExileRandom {
        look: u8,
        exile: u8,
    },
    /// "Target player reveals two cards at random from their hand, then
    /// discards each nonland card revealed this way." (Fall).
    RevealRandomDiscardNonland {
        who: Recipient,
        count: u8,
    },
    /// "Clash with an opponent. If you win, ..." (CR 701.23): the
    /// controller and an opponent each reveal the top card of their
    /// library and put it on the top or bottom; the controller wins if
    /// their card's mana value is greater, and then `won` happens.
    Clash {
        won: Vec<Effect>,
    },
    /// "You choose a nonland card from it. That player discards that
    /// card.": the effect's controller picks from the player's hand.
    DiscardChosen {
        who: Recipient,
        filter: Option<ObjFilter>,
        /// "You may choose a nonland card from it": the controller may
        /// choose none.
        optional: bool,
        /// "You choose a nonland card from it and exile that card": the
        /// chosen card is exiled rather than discarded.
        #[serde(default)]
        exile: bool,
        /// "Exile that card until this creature leaves the battlefield"
        /// (CR 610.3): exiled linked to the source, returning to its
        /// owner's hand when the source leaves; nothing is exiled if the
        /// source has already left (CR 610.3a).
        #[serde(default)]
        until: bool,
        /// "Put that card on top of that player's library." (Painful
        /// Memories): the chosen card goes there instead.
        #[serde(default)]
        top: bool,
        /// "That player shuffles that card into their library." (Perish
        /// the Thought), "That player puts that card into their library
        /// third from the top." (Lost Hours): the chosen card goes into
        /// its owner's library there instead.
        #[serde(default)]
        place: Option<LibraryPlace>,
        /// "You may put a creature card from it onto the battlefield under
        /// your control." (Treacherous Urge): the chosen card enters under
        /// the controller's control, and is "that creature" after it.
        #[serde(default)]
        battlefield: bool,
        /// "choose two cards from it. Put them on top of that player's
        /// library in any order." (Agonizing Memories): with `top`, this
        /// many cards are chosen (0 is one), the last chosen ending on
        /// top.
        #[serde(default)]
        picks: u8,
        /// "Target player reveals three cards from their hand and you
        /// choose one of them" (Blackmail): the player reveals that many
        /// cards of their choice (all of them with no more in hand), and
        /// the controller chooses the second number of them from those.
        #[serde(default)]
        reveal: Option<(Num, u8)>,
    },
    /// "Transform this creature" (CR 701.27): a double-faced permanent
    /// turns to its other face; it stays the same object.
    Transform {
        what: Recipient,
    },
    /// "If you both own and control this creature and a creature named
    /// `partner`, exile them, then meld them into `into`." (CR 701.42a):
    /// both exiled, then, if both are cards of the pair, put onto the
    /// battlefield as one permanent with `into`'s characteristics
    /// (`GameState::melded`); otherwise they stay exiled (CR 701.42c).
    Meld {
        partner: Box<str>,
        into: Box<str>,
    },
    /// "Flip this creature" (CR 710): an unflipped flip card on the
    /// battlefield gets its flipped half's characteristics, for as long as
    /// it stays there (CR 710.4).
    Flip {
        what: Recipient,
    },
    /// "Add {B}{B}" (CR 106.4): mana into the controller's pool; `Any` is
    /// one mana of a color the controller chooses. An activated ability
    /// whose only effects add mana and that has no targets is a mana
    /// ability (CR 605.1a) and resolves on activation.
    AddMana(Vec<crate::mana::Mana>),
    /// "Add {R} or {W}", "Add {B}, {G}, or {U}": one of these, chosen.
    AddManaOneOf(Vec<crate::mana::Mana>),
    /// "Add {G} for each Elf you control": `count` of this mana (`Any`:
    /// of one color, chosen once).
    AddManaTimes {
        mana: crate::mana::Mana,
        count: Num,
    },
    /// "Add two mana in any combination of colors", "Add three mana in any
    /// combination of {R} and/or {G}" (each mana one of `colors`, chosen
    /// one at a time), "Add two mana of different colors" (`different`:
    /// no color twice).
    AddManaCombination {
        count: Num,
        colors: ColorSet,
        different: bool,
    },
    /// "Add X {G} or X {W}, where X is ...": `count` mana of one of
    /// `colors`, chosen once.
    AddManaOneOfTimes {
        colors: crate::mana::ColorSet,
        count: Num,
    },
    /// "Add two mana of any one color and two mana of any other color":
    /// `.0` mana of a color chosen, then `.0` of another color chosen.
    AddManaTwoColors(u8),
    /// "Add one mana of any color that a land an opponent controls could
    /// produce" (CR 106.7): one mana of a kind the mana abilities of
    /// `whose` lands (`basic`: basic lands only) could make, judged as it
    /// resolves, ignoring costs and whether they could be activated.
    /// None, no mana.
    AddManaLandCould {
        whose: Who,
        basic: bool,
        /// "one mana of any type": colorless too, when no color is
        /// possible (Reflecting Pool, Naga Vitalist).
        #[serde(default)]
        any_type: bool,
        /// "that a Gate you control could produce" (Plaza of Harmony):
        /// Gates only.
        #[serde(default)]
        gate: bool,
        /// "add three mana of that type instead" (Incubation Druid): this
        /// many of the one kind chosen (0 is one).
        #[serde(default)]
        times: u8,
    },
    /// "Add one mana of any color in your commander's color identity."
    /// The game has no commanders, so it adds no mana (CR 903.4f). `rider`
    /// is wording only, a rider about spending that mana (which never
    /// exists): 1, Opal Palace's "If you spend this mana to cast your
    /// commander, ..."; 2, Path of Ancestry's "When that mana is spent to
    /// cast a creature spell that shares a creature type with your
    /// commander, scry 1."
    AddManaCommander {
        rider: u8,
    },
    /// "That player adds one mana of any type that land produced" (Mana
    /// Flare, CR 106.12): in a triggered mana ability
    /// (`AbilityDef::ManaTrigger`), one mana of a kind the tapped
    /// permanent just made (`GameState::tapped_produced`); of several
    /// kinds, the one it made most of (the engine picks).
    AddManaProduced,
    /// "Add one mana of any of the exiled cards' colors." (Pit of
    /// Offerings, CR 607.2a): one mana of a color among the cards its
    /// source exiled that are still in exile (its controller chooses);
    /// none without a colored one.
    AddManaExiledColors,
    /// "For each color among the exiled cards used to craft this
    /// creature, add one mana of that color." (Sunbird Effigy, CR
    /// 702.167c): one mana of each color among the face-up cards exiled
    /// with the source that are still in exile.
    AddManaEachExiledColor,
    /// "For each color among permanents you control, add one mana of that
    /// color" (vivid): one mana of each color among the controller's
    /// permanents matching the filter.
    AddManaColorsAmong(ObjFilter),
    /// "Add one mana of any color among legendary creatures and
    /// planeswalkers you control." (Mox Amber), "... among legendary
    /// creature cards in your graveyard" (`graveyard`, The Grey Havens):
    /// one mana of a color its controller chooses among the colors of
    /// the controller's permanents (or graveyard cards) matching the
    /// filter, judged as it resolves; none when they have no color.
    AddManaColorAmong {
        filter: ObjFilter,
        graveyard: bool,
    },
    /// "Add one mana of any of this creature's colors." (Katilda,
    /// Dawnhart Prime's granted ability): one mana of a color of the
    /// source, its controller's choice; none for a colorless source.
    AddManaSourceColor,
    /// "Double the amount of each type of unspent mana you have."
    /// (Doubling Cube; CR 106.4): the controller's pool, restricted mana
    /// included, each unit with its restriction. A mana ability (it adds
    /// mana), though payment doesn't use it.
    DoublePool,
    /// The recipient player discards N cards of their choice (CR 701.8).
    Discard {
        count: Num,
        who: Recipient,
    },
    /// "Target player chooses a card in their hand and discards the rest."
    /// (Monomania): each recipient player discards all but one card of
    /// their hand, of their choice (CR 701.9).
    DiscardAllButOne(Recipient),
    /// "Put a card from your hand on the bottom of your library", "target
    /// opponent puts a card from their hand on top of their library",
    /// "put two cards from your hand on top of your library in any
    /// order": each recipient player chooses `count` cards from their hand
    /// one at a time, each put on top of (or under) the ones before, so
    /// the order is theirs (CR 401.4). With `shuffle`, the library is
    /// shuffled afterwards ("shuffle a card from your hand into your
    /// library", CR 701.24).
    HandToLibrary {
        count: Num,
        who: Recipient,
        bottom: bool,
        shuffle: bool,
    },
    /// "Shuffle your graveyard into your library", "Target player shuffles
    /// their graveyard into their library", "Shuffle all creature cards
    /// from target player's graveyard into that player's library",
    /// "shuffle the cards from your hand into your library": each
    /// recipient player's cards in that zone (from the hand with `hand`,
    /// else the graveyard), all or those matching `filter`, go into their
    /// library, which is then shuffled (CR 701.24), even with no card
    /// moved. "Shuffled this way" counts them (`ThisWay::Shuffled`).
    ShuffleIntoLibrary {
        who: Recipient,
        hand: bool,
        /// "their hand and graveyard": both zones (`hand` is then true).
        #[serde(default)]
        both: bool,
        filter: Option<ObjFilter>,
        /// "their hand, graveyard, and all permanents they own" (Sway of
        /// the Stars): the permanents each recipient owns too, all of
        /// every recipient's leaving the battlefield at once.
        #[serde(default)]
        permanents: bool,
    },
    /// `a` fights `b` (CR 701.12): each deals damage equal to its power to
    /// the other.
    Fight {
        a: Recipient,
        b: Recipient,
    },
    /// "Each of those creatures deals damage equal to its toughness to the
    /// other." (Grim Contest): `a` and `b` each deal damage equal to its
    /// toughness, both read first, to the other; nothing if either is gone
    /// or no longer a legal target. Not a fight (CR 701.14).
    ToughnessEachOther {
        a: Recipient,
        b: Recipient,
    },
    /// `source` deals damage equal to its power to `to` ("Target creature
    /// you control deals damage equal to its power to target creature you
    /// don't control"; with `to == source`, "deals damage to itself equal
    /// to its power"). The creature is the damage's source (CR 120.3), so
    /// its deathtouch, lifelink, infect, and wither apply. One-sided,
    /// unlike fight (CR 701.12). With `twice`, "damage equal to twice its
    /// power". Each object of `source` deals its own damage ("Up to two
    /// target creatures you control each deal damage equal to their power
    /// to another target creature").
    Bite {
        source: Recipient,
        to: Recipient,
        twice: bool,
    },
    /// `source` (an object other than the ability's source) deals `amount`
    /// damage to `to` (CR 120.3): "Whenever equipped creature becomes
    /// blocked, it deals 1 damage to defending player."
    DamageFrom {
        source: Recipient,
        amount: Num,
        to: Recipient,
    },
    /// Each object of `source` deals `amount` damage to its own
    /// controller ("Each creature deals 1 damage to its controller",
    /// Rakdos Charm) or, with `attached`, to the permanent it is attached
    /// to ("each Aura attached to a creature deals 2 damage to the
    /// creature it's attached to", Aura Barbs). Each object is the source
    /// of its own damage (CR 120.3).
    DamageFromEachToOwn {
        source: Recipient,
        amount: Num,
        attached: bool,
    },
    /// Exile every card in every graveyard.
    ExileAllGraveyards,
    /// "Exile all creatures and planeswalkers with mana value 3 or less
    /// from the battlefield and all creature and planeswalker cards with
    /// mana value 3 or less from all graveyards." (Shadows' Verdict), and
    /// with `to_hand` "Return all creatures on the battlefield and all
    /// creature cards in graveyards to their owners' hands." (Soulquake):
    /// the permanents in the group (an interned filter) and the cards in
    /// every graveyard matching it, moved together (CR 608.2c).
    BattlefieldAndGraveyards {
        group: u16,
        to_hand: bool,
    },
    /// "exile the spell you cast with four time counters on it. If it
    /// doesn't have suspend, it gains suspend." (Taigam, Master
    /// Opportunist; CR 702.62): the triggering spell, if still on the
    /// stack, is exiled suspended with that many time counters.
    SuspendSpell(u32),
    /// "Exile Festering March with three time counters on it." (CR
    /// 702.62a): the resolving spell itself, a card with suspend, is
    /// exiled with that many time counters, and so is suspended.
    SuspendSelf(u32),
    /// "Exile target creature and put two time counters on it. If it
    /// doesn't have suspend, it gains suspend." (Suspend), "When this
    /// creature dies, exile it with three time counters on it and it gains
    /// suspend." (Epochrasite; CR 702.62): each card (a permanent, or a
    /// card in a graveyard) is exiled with that many time counters and is
    /// suspended. A token ceases to exist.
    SuspendCard {
        what: Recipient,
        n: u32,
    },
    /// Exile every card in the recipient players' graveyards ("Exile target
    /// player's graveyard", "Exile each opponent's graveyard"); with a
    /// filter, those matching it ("Exile all creature cards from target
    /// player's graveyard").
    ExileGraveyard {
        who: Recipient,
        filter: Option<Box<ObjFilter>>,
        /// "Exile all cards from target player's hand and graveyard."
        /// (Identity Crisis): the hand's matching cards too.
        #[serde(default)]
        hand: bool,
    },
    /// Create a replacement or prevention effect that lasts until end of
    /// turn (CR 614.3, 615.3): "Prevent all combat damage that would be
    /// dealt this turn", "Prevent the next 4 damage that would be dealt to
    /// any target this turn" (a shield, CR 615.7).
    CreateReplacement(ReplacementAbility),
    /// "The next time one or more enchantment creatures you control enter
    /// this turn, each enters with two additional +1/+1 counters on it."
    /// (Storyweave; CR 614.1c, 614.3): `CreateReplacement`, used up by
    /// the first event it applies to, together with the others of that
    /// event (gone before the next time a player would receive priority:
    /// `ReplacementEffect::next_batch`).
    CreateReplacementNext(ReplacementAbility),
    /// A "can't" effect that lasts until end of turn (CR 614.17).
    Rule(RuleKind),
    /// "Each player puts a creature card from their graveyard onto the
    /// battlefield": each player `who` names, in turn order, chooses a card
    /// matching `filter` in their own graveyard (CR 101.4); then the
    /// chosen cards enter together under their owners' control.
    EachPutsFromGraveyard {
        who: Recipient,
        filter: ObjFilter,
        /// "Each player returns two land cards from their graveyard to the
        /// battlefield." (Fall of the Thran): each chooses that many (as
        /// many as they have), all put onto the battlefield together.
        #[serde(default = "one_card")]
        count: u32,
    },
    /// "For each opponent who can't, you draw a card": these effects once
    /// for each player who couldn't do what the effect before asked
    /// (`Effect::Discard`: had too few cards to discard).
    ForEachCouldnt(Vec<Effect>),
    /// "Then for each blight counter on it, each opponent loses 4 life
    /// unless ..." (Rottenmouth Viper): these effects `times` times, the
    /// number counted once as this begins (CR 608.2c).
    RepeatEach {
        times: Num,
        effects: Vec<Effect>,
    },
    /// "For each creature exiled this way, its controller creates a 2/2
    /// green Boar creature token." (CR 608.2c): for each object the
    /// resolution moved `verb` this way that matched `filter` as it last
    /// existed, its controller then (CR 608.2h) does these as their own.
    ForEachMovedController {
        verb: ThisWay,
        filter: ObjFilter,
        effects: Vec<Effect>,
    },
    /// "For each of those permanents, its controller creates a 3/3 white
    /// Angel creature token with flying." (Soul of Emancipation): for each
    /// object target still legal as the resolution began (CR 608.2b), its
    /// controller (as it last existed if it has left, CR 608.2h) does these
    /// as their own, whether or not the effects before moved it.
    ForEachTargetController(Vec<Effect>),
    /// A "can't" effect on each player `who` names, until end of turn:
    /// "Target player can't play lands this turn."
    PlayerRule {
        who: Recipient,
        kind: PlayerRuleKind,
    },
    /// "Players can't cast noncreature spells this turn." (Calamity's
    /// Wake), "Each opponent can't cast instant or sorcery spells during
    /// that player's next turn." (Sphinx's Decree; CR 101.2, 611.2b): each
    /// player `who` names may cast no spell matching `spells` (judged by
    /// its printed characteristics, as `PlayerStaticKind::CantCastBy`
    /// judges it) for the duration `until` gives.
    CastBan {
        who: Recipient,
        spells: ObjFilter,
        until: BanUntil,
    },
    /// "You can cast only one more spell this turn." (Irencrag Feat; CR
    /// 101.2): once the controller has cast one more spell this turn than
    /// they had as this resolved, they can't cast spells this turn.
    OneMoreSpell,
    Tap {
        to: Recipient,
    },
    /// "The next spell you cast this turn costs {1} less to cast" (CR
    /// 601.2f): the controller's next spell this turn costs that much less
    /// generic mana; several such effects add up, and that one spell uses
    /// them all up.
    NextSpellLess(u32),
    /// "The next red or green creature spell you cast this turn can be
    /// cast without paying its mana cost." (CR 118.9): the controller's
    /// next spell this turn matching the filter may be cast from their
    /// hand without paying its mana cost (`Choice::CastFree`); the next
    /// such spell uses it up, however it is cast.
    NextSpellFree(ObjFilter),
    /// "Until end of turn, you may cast spells from your hand without
    /// paying their mana costs." (Chandra, Flame's Catalyst; CR 118.9): as
    /// `NextSpellFree`, but not used up until the turn ends.
    SpellsFreeThisTurn(ObjFilter),
    /// "You may play a card you own from outside the game this turn."
    /// (Wish; CR 400.11a): the controller may play one of their sideboard
    /// cards this turn, with its usual timing and costs (a land with a
    /// land play). A card in the pool with it makes the sideboard objects
    /// (`CardPool::outside_play`).
    OutsidePlayThisTurn,
    /// "spells they cast this turn cost {2} more to cast" (Academy
    /// Loremaster; CR 601.2f): each recipient player's spells this turn
    /// cost that much more generic mana (`state::TurnSpellChange::more`).
    /// "Until your next turn, spells your opponents cast cost {1} more to
    /// cast." (Tax Collector): inside an `Effect::Lasting` of
    /// `Lasting::YourNextTurn`, until the controller's next turn begins
    /// instead; `spells` limits it ("Noncreature spells your opponents
    /// cast ...", Elspeth Conquers Death).
    SpellsMoreThisTurn {
        who: Recipient,
        more: u32,
        #[serde(default)]
        spells: ObjFilter,
    },
    /// "The next spell you cast this turn can't be countered" (CR 101.2):
    /// the controller's next spell this turn is uncounterable.
    NextSpellUncounterable,
    /// "That spell gains deathtouch and lifelink" (CR 611.2a): each
    /// recipient spell has these keywords for as long as it is on the
    /// stack (`GameState::spell_gains`).
    SpellGains {
        what: Recipient,
        keywords: KeywordSet,
    },
    /// "Whenever you cast a Vampire creature spell, it gains bloodthirst
    /// 3." (Bloodlord of Vaasgoth, CR 702.54): each recipient spell, if
    /// an opponent was dealt damage this turn as its permanent enters,
    /// enters with N more +1/+1 counters (`GameState::spell_bloodthirst`).
    SpellBloodthirst {
        what: Recipient,
        n: u32,
    },
    /// "Whenever you cast a creature spell, that creature enters with X
    /// additional +1/+1 counters on it" (Wildgrowth Archaic): each
    /// recipient spell on the stack, as the permanent it becomes, enters
    /// with that many more +1/+1 counters (CR 614.1c; the number fixed as
    /// this resolves, `GameState::spell_counters`).
    SpellEntersWith {
        what: Recipient,
        count: Num,
        /// "That planeswalker enters with an additional loyalty counter
        /// on it." (Dark Intimations): counters of another kind.
        #[serde(default = "CounterKind::plus_one")]
        kind: CounterKind,
    },
    /// "If that mana is spent on a creature spell, it gains haste." (Hall
    /// of the Bandit Lord): in a spent-on rider, the spell the mana was
    /// spent on; the permanent it becomes has the keywords from the moment
    /// it enters, for as long as it is that object
    /// (`GameState::spell_grants`).
    SpellGainsForever(KeywordSet),
    /// "If that mana is spent on an instant or sorcery spell, that spell
    /// can't be countered." (Boseiju, Who Shelters All; CR 101.2): the
    /// spell the mana was spent on, as it is cast
    /// (`GameState::uncounterable_spells`).
    SpellUncounterable,
    /// "Target spell can't be countered." (Vexing Shusher): each recipient
    /// spell still on the stack (`GameState::uncounterable_spells`).
    TargetUncounterable(Recipient),
    /// "Artifact spells you cast this turn cost {1} less to cast", "Spells
    /// you cast this turn that are black and/or red cost {X} less to cast,
    /// where X is the amount of life you lost this turn" (X fixed as it
    /// resolves), "The next noncreature spell you cast this turn has
    /// affinity for artifacts" (`next`: the first matching spell the
    /// controller casts uses it up). CR 601.2f, 611.2a;
    /// `state::TurnSpellChange`.
    SpellsThisTurn {
        spells: ObjFilter,
        less: Num,
        grant: Option<Box<SpellGrant>>,
        next: bool,
    },
    /// "You may play an additional land this turn." (CR 305.2): the
    /// controller may play `n` more lands this turn ("up to two additional
    /// lands"); `EXTRA_LANDS_X`: "You may play X additional lands this
    /// turn." (Nahiri's Lithoforming), X of the resolving spell.
    ExtraLandPlays(u32),
    /// "Face-down spells you cast this turn cost {1} less to cast." (CR
    /// 601.2f): the controller's face-down spells (CR 702.37c) this turn.
    FaceDownSpellsLess(u32),
    /// "Turn target face-down creature an opponent controls face up" (CR
    /// 708.8): no cost is paid, so megamorph adds no counter (CR
    /// 702.37b); one whose card is an instant or sorcery is revealed and
    /// stays face down (CR 701.40g).
    TurnFaceUp {
        what: Recipient,
    },
    /// "Turn target creature with a morph ability face down" (CR 708.2a):
    /// a 2/2 face-down creature with no text; a face-down or double-faced
    /// permanent is unaffected (CR 708.2b, 712.16).
    TurnFaceDown {
        what: Recipient,
    },
    /// "Look at target face-down creature" (CR 708.5): the controller
    /// learns what it is; information only.
    LookAtFaceDown {
        what: Recipient,
    },
    /// "Reveal target face-down permanent. If it's a creature card, you
    /// may turn it face up." (Hauntwoods Shrieker; CR 701.20, 708.8): every
    /// player learns the card; the printed card decides (its rulings), and
    /// turning it face up this way pays no cost.
    RevealFaceDown {
        what: Recipient,
    },
    /// "return it to the battlefield face down under its owner's control
    /// if it's a permanent card, then turn it face up" (Yarus, Roar of the
    /// Old Gods; CR 708.8): the card in a graveyard enters face down as a
    /// 2/2, then turns face up, so "turned face up" abilities trigger and
    /// "enters" abilities of the card don't.
    ReturnFaceDownTurnUp {
        what: Recipient,
    },
    /// "return it to the battlefield face down under your control" (Ashcloud
    /// Phoenix), "... under its owner's control" (`yours` false;
    /// Shorecrasher Elemental; CR 708.2): the card, in a graveyard or in
    /// exile, enters face down as a 2/2 creature with no name, text, or
    /// types; it can be turned face up for its morph cost if it has one
    /// (CR 702.37e).
    ReturnFaceDown {
        what: Recipient,
        yours: bool,
        /// "face up or face down" (Deathmist Raptor): its controller
        /// chooses (`Choice::Mode(0)` face up).
        either: bool,
    },
    /// "exile it and up to one creature that saddled it this turn, then
    /// return those cards to the battlefield under their owner's control"
    /// (Fortune, Loyal Steed; CR 400.7): the source, if it is still on the
    /// battlefield, and up to one permanent matching `also` the controller
    /// chooses as it resolves are exiled together, then each card that
    /// reached exile returns under its owner's control.
    FlickerWith {
        also: ObjFilter,
    },
    /// "Look at target player's hand, the top card of that player's
    /// library, and any face-down creatures they control." (CR 708.5):
    /// the controller learns those cards; information only.
    LookAtPlayer {
        who: Recipient,
    },
    /// "Tap or untap target permanent": its controller (the ability's)
    /// chooses as it resolves.
    TapOrUntap {
        to: Recipient,
    },
    /// "Search its controller's graveyard, hand, and library for all
    /// cards with the same name as that spell and exile them. Then that
    /// player shuffles." (Counterbore, Eradicate): the object's controller
    /// and name as it last existed (CR 608.2h); every card of that name
    /// in those zones is exiled (CR 701.19b lets a searcher fail to find
    /// them; the engine finds them all), then that library is shuffled.
    /// `any`: "for any number of cards with the same name as that
    /// permanent" (The End; the engine still finds them all); `draw`:
    /// "That player shuffles, then draws a card for each card exiled from
    /// their hand this way."
    ExileSameName {
        what: Recipient,
        #[serde(default)]
        any: bool,
        #[serde(default)]
        draw: bool,
    },
    /// "Choose a card name. Search target opponent's graveyard, hand, and
    /// library for up to four cards with that name and exile them. Then
    /// that player shuffles." (Ancient Vendetta, Memoricide, Cranial
    /// Extraction): the name chosen earlier in the resolution
    /// (`Effect::Choose` of a `ChoiceKind::CardName`), in `who`'s zones.
    /// The engine finds every card it may (CR 701.19b lets a searcher fail
    /// to find them), up to `limit`: from the hand first, then the
    /// library, then the graveyard. Then that library is shuffled.
    ExileChosenName {
        who: Recipient,
        limit: NameSearch,
        /// "That player shuffles, then draws a card for each card exiled
        /// from their hand this way." (Unmoored Ego), "... creates a 2/2
        /// black Zombie creature token for each ..." (Necromentia).
        #[serde(default)]
        per_hand: Option<PerHandExiled>,
    },
    /// "Until your next turn, your opponents can't cast spells with the
    /// chosen name." (Failure // Comply), "Until your next turn, spells
    /// with the chosen name can't be cast and lands with the chosen name
    /// can't be played." (Conjurer's Ban, CR 201.3, 611.2b): the name
    /// chosen earlier in the resolution; `opponents`, only the
    /// controller's opponents; `lands`, lands too.
    BanChosenName {
        opponents: bool,
        lands: bool,
    },
    /// "That creature's owner can't cast spells with the same name as that
    /// creature until your next turn." (Reflector Mage, CR 611.2b): the
    /// object's name and owner as it last existed (CR 608.2h).
    BanOwnerName {
        what: Recipient,
    },
    Untap {
        to: Recipient,
    },
    /// "Remove it from combat" (CR 506.4): an attacker or blocker stops
    /// being one; an attacker it was blocking stays blocked (CR 509.1h).
    RemoveFromCombat {
        what: Recipient,
    },
    /// "Target unblocked attacking creature becomes blocked" (CR 509.1h,
    /// 506.4): an attacking creature not yet blocked is blocked with no
    /// blocker, so it assigns no combat damage unless it has trample (CR
    /// 702.19e); "becomes blocked" triggers. Works on creatures that can't
    /// be blocked.
    BecomeBlocked {
        what: Recipient,
    },
    /// "gains haste until end of turn" (layer 6).
    Grant {
        keywords: KeywordSet,
        to: Recipient,
    },
    /// "Gain control of target creature until end of turn" (layer 2,
    /// CR 613.1b); with `forever`, indefinitely ("Gain control of target
    /// creature.").
    GainControl {
        of: Recipient,
        forever: bool,
    },
    /// Sacrifice a permanent (CR 701.21): its controller puts it into its
    /// owner's graveyard; indestructible does not help.
    Sacrifice {
        what: Recipient,
    },
    /// "Hold for Ransom's controller sacrifices it": the players `who`
    /// sacrifice those of `what` they control (CR 701.21a: only its
    /// controller can sacrifice a permanent), whoever controls the
    /// resolving ability.
    SacrificeBy {
        who: Recipient,
        what: Recipient,
    },
    /// Create `count` tokens of a token definition under the recipient's
    /// control (CR 111).
    CreateToken {
        token: CardRef,
        count: Num,
        who: Recipient,
        /// "create a tapped Powerstone token": it enters tapped (CR
        /// 111.1, 614.1c).
        tapped: bool,
        /// "Create a Wicked Role token attached to target creature you
        /// control": an Aura token enters attached to the first object
        /// of this recipient, and isn't created if there is none it could
        /// enchant (CR 303.4f).
        attached: Option<Recipient>,
    },
    /// Attach `what` (an Aura or Equipment; `Source` for the ability's
    /// source, as equip does) to the first object of `to` (CR 701.3).
    /// "Attach target Equipment you control to target creature you
    /// control" names another object.
    Attach {
        what: Recipient,
        to: Recipient,
    },
    /// "Unattach all Equipment from target creature" (CR 701.3d): each
    /// object stays on the battlefield, attached to nothing.
    Unattach {
        what: Recipient,
    },
    /// "becomes a 2/2 Assembly-Worker artifact creature until end of turn.
    /// It's still a land" (layers 4, 5, 6 and 7b). The card types it
    /// becomes replace its others (CR 205.1a; Opal Caryatid stops being an
    /// enchantment) except land: every Oracle text animating a land says
    /// "It's still a land" (CR 205.1b). The creature types replace its
    /// others (CR 205.1a): "becomes a Dragon ... (It loses all other
    /// creature types.)".
    Animate {
        to: Recipient,
        types: TypeSet,
        subtypes: SubtypeSet,
        /// Its new base power and toughness; `None` keeps them ("This
        /// Vehicle becomes an artifact creature until end of turn").
        pt: Option<(i32, i32)>,
        /// "becomes a 4/4 green Bear artifact creature": its colors.
        colors: Option<ColorSet>,
        /// "becomes a 2/2 Gargoyle creature with flying" (layer 6).
        keywords: KeywordSet,
        /// No duration: "it becomes a 2/2 Soldier creature" (Opal Caryatid)
        /// lasts indefinitely.
        indefinite: bool,
        /// "loses all abilities and becomes a green Snake" (Snakeform):
        /// layer 6 removes its abilities, before the effect's keywords.
        loses_abilities: bool,
        /// "becomes a black Demon in addition to its other colors and
        /// types": the types, subtypes, and colors are added (layers 4 and
        /// 5) instead of replacing its others.
        in_addition: bool,
        /// "becomes a legendary Spider Hero": a supertype added to its
        /// others (layer 4, CR 205.4).
        #[serde(default)]
        supertype: Option<Supertype>,
        /// "becomes a legendary creature named Mileva, the Stalwart": the
        /// name it has instead of its own (CR 201.1).
        #[serde(default)]
        name: Option<NameId>,
        /// "becomes an X/X Elemental creature ..., where X is the number
        /// of enchantments you control": its base power and toughness
        /// both this amount, fixed as the effect resolves (CR 608.2h), in
        /// place of `pt`.
        #[serde(default)]
        size: Option<Num>,
    },
    /// Assimilate's second half ("It's a Borg artifact creature and loses
    /// all other creature types.", the Star Trek set): the recipient is an
    /// artifact creature in addition to its other card types, and Borg
    /// replaces its creature types (layer 4), for as long as it stays on
    /// the battlefield. The card language puts it after a
    /// `ReturnToBattlefield` with a +1/+1 counter under your control.
    Assimilated {
        to: Recipient,
        borg: Subtype,
    },
    /// "Target nonsnow permanent becomes snow until end of turn" (`add`),
    /// "Target snow permanent isn't snow until end of turn", "... and
    /// isn't an artifact" (Thermal Flux, Neurok Transmuter; layer 4): the
    /// supertype and card types added or removed until end of turn (a
    /// removed card type takes its subtypes with it, CR 205.1a).
    TypeChange {
        to: Recipient,
        add: bool,
        types: TypeSet,
        supertype: Option<Supertype>,
    },
    /// "becomes blue until end of turn", "becomes colorless" (layer 5).
    BecomeColor {
        to: Recipient,
        colors: ColorSet,
        /// No duration ("That creature becomes green. (This effect lasts
        /// indefinitely.)").
        indefinite: bool,
        /// "becomes blue in addition to its other colors until end of
        /// turn" (Indigo Faerie): the colors are added (layer 5, CR
        /// 105.3), not set.
        #[serde(default)]
        in_addition: bool,
    },
    /// "Target land becomes an Island until end of turn" (layer 4);
    /// `indefinite`, with no duration ("Target land becomes a Forest. (This
    /// effect lasts indefinitely.)").
    BecomeLandType {
        to: Recipient,
        land: Color,
        indefinite: bool,
    },
    /// "Choose a creature type." (CR 608.2d): the controller chooses as
    /// the effect resolves, for the rest of the resolution's "of that
    /// type", "of the chosen color" filters and "becomes that type".
    Choose(ChoiceKind),
    /// "When this land enters, choose a land card name." (Petrified
    /// Hamlet): `Choose`, and the choice becomes the source permanent's,
    /// read by its static abilities as an "as this enters" choice is
    /// (CR 607.2a); none if it has left the battlefield.
    ChooseKept(ChoiceKind),
    /// Cards from outside the game (CR 400.11a; in the engine a player's
    /// sideboard, `PlayerState::sideboard`, cards not yet objects): the
    /// controller chooses `reveal` cards they own with different names
    /// (with `library`, from their library and/or outside the game; with
    /// `legendary_creature`, only legendary creature cards), exactly that
    /// many or none; with `keep` fewer, the next opponent chooses `keep`
    /// of them. Those go to the hand; with `library` the rest are
    /// shuffled into the library, otherwise they stay where they were.
    /// North Wind Avatar (1, 1), Extrapolate the Impossible (2, 1),
    /// Turtles Forever (4, 2, legendary creatures, library).
    FromOutside {
        reveal: u8,
        keep: u8,
        legendary_creature: bool,
        library: bool,
    },
    /// "Reveal a multicolored card you own from outside the game and put
    /// it into your hand." (CR 400.11a; Glittering Wish): the controller
    /// chooses one card of their sideboard matching `filter` (any card
    /// without one; "named Legion Angel" read from the source); with
    /// `exile`, "or choose a face-up Eldrazi card you own in exile", one of
    /// those may be chosen instead (Coax from the Blind Eternities); with
    /// `top`, "put a card you own from outside the game on top of your
    /// library" (The Raven's Warning), it goes there instead of the hand.
    /// Nothing happens when no card fits.
    WishCard {
        filter: Option<Box<ObjFilter>>,
        exile: bool,
        top: bool,
    },
    /// "Each land you control becomes that type until end of turn": the
    /// color, creature type, or basic land type chosen earlier in the
    /// resolution (`Choose`).
    BecomeChosen {
        to: Recipient,
        /// "becomes that color" (the color of the mana the ability just
        /// added: "Add one mana of any color. This creature becomes that
        /// color until end of turn."); wording only.
        #[serde(default)]
        color: bool,
        /// No duration: "This artifact becomes the chosen color." (Puca's
        /// Eye).
        #[serde(default)]
        indefinite: bool,
    },
    /// "Creatures you control gain protection from the chosen color until
    /// end of turn": the color chosen earlier in the resolution.
    ProtectionFromChosen {
        to: Recipient,
    },
    /// "Another target creature you control gains protection from the
    /// card type of your choice until end of turn." (Pippin, Guard of the
    /// Citadel): the controller chooses a card type as it resolves (CR
    /// 608.2d), and the recipients gain the `Protection` ability of
    /// `abilities` for that type (indexed by `CardType as usize`) until
    /// end of turn.
    ProtectionFromTypeOfChoice {
        to: Recipient,
        abilities: [AbilityId; 9],
    },
    /// "Target creature gains protection from the color of its
    /// controller's choice until end of turn." (Pale Wayfarer, CR
    /// 608.2d): each recipient's controller chooses as it resolves.
    ProtectionOfControllersChoice {
        to: Recipient,
    },
    /// "Until end of turn, Mondo Gecko becomes the color of your choice and
    /// gains hexproof from that color.": after an `OfChoice` color, the
    /// recipients gain the `HexproofFrom` ability of `abilities` for the
    /// chosen color (white, blue, black, red, green) until end of turn.
    HexproofFromChosen {
        to: Recipient,
        abilities: [AbilityId; 5],
    },
    /// "becomes the color of your choice", "gains protection from the
    /// color of your choice", "becomes the basic land type of your
    /// choice", "becomes the creature type of your choice" until end of
    /// turn: the controller chooses as the effect resolves (CR 608.2d),
    /// once for all recipients. `protection` grants protection from the
    /// chosen color (a `ChoiceKind::Color`) instead of becoming it.
    OfChoice {
        to: Recipient,
        kind: ChoiceKind,
        protection: bool,
        /// "becomes the creature type of your choice in addition to its
        /// other types": the chosen type is added rather than replacing.
        in_addition: bool,
    },
    /// "You may [do these]": the controller decides on resolution.
    YouMay(Vec<Effect>),
    /// "That player may pay {4}", "that player may discard a card at
    /// random": the player `who` names decides on resolution and does
    /// these as their own (CR 608.2d); "If the player does" then sees
    /// whether they did.
    PlayerMay {
        who: Recipient,
        effects: Vec<Effect>,
        /// "Target opponent may have you create two Lander tokens.": the
        /// player decides, and the effect's controller does these.
        #[serde(default)]
        have_you: bool,
    },
    /// "Until your next turn, your opponents can't cast spells from
    /// anywhere other than their hands." (Avatar's Wrath; CR 601.3): until
    /// the controller's next turn begins.
    OpponentsCastFromHandOnly,
    /// "You control target opponent during their next turn." (CR 723): the
    /// effect's controller makes every decision the first player `who`
    /// names makes during that player's next turn (only its combat phase
    /// with `combat_only`: "during their next combat phase", CR 723.2).
    ControlPlayer {
        who: Recipient,
        combat_only: bool,
    },
    /// "They can't attack you or planeswalkers you control this turn."
    /// (Sandswirl Wanderglyph; CR 508.1c): until end of turn, creatures
    /// the players `who` names control can't attack the effect's
    /// controller or planeswalkers they control.
    CantAttackYouThisTurn {
        who: Recipient,
    },
    /// "If they do, they can't attack this turn" (Peace in Our Time; CR
    /// 508.1c): until end of turn, creatures the players `who` names
    /// control can't attack any player or planeswalker (not a battle).
    CantAttackThisTurn {
        who: Recipient,
    },
    /// "Two target players each reveal the top card of their library. They
    /// each lose life equal to the mana value of the card revealed by the
    /// other player. Then they each put the card they revealed into their
    /// hand." (Parker Luck): the two players `who` names; a player with an
    /// empty library reveals nothing, which has mana value 0.
    CrossReveal {
        who: Recipient,
    },
    /// "Its controller amasses Goblins X", "that player discovers X",
    /// "target player discards any number of cards, then draws that many
    /// cards": each player `who` names, in turn order, does these as their
    /// own (CR 608.2d: the instructions are that player's; the effect's
    /// targets and amounts are still the resolving ability's).
    PlayerDoes {
        who: Recipient,
        effects: Vec<Effect>,
    },
    /// "Any player may pay 5 life", "any opponent may sacrifice a creature
    /// of their choice" (CR 608.2d): starting with the active player and in
    /// turn order (CR 101.4), each player (each opponent, with
    /// `opponents`) may do these as their own, until one does; "If a
    /// player does" / "If no one does" then see whether one did.
    AnyPlayerMay {
        opponents: bool,
        effects: Vec<Effect>,
        /// "Any opponent may have you put that card into your hand."
        /// (Distant Memories): the player decides, the effect's
        /// controller acts.
        #[serde(default)]
        have_you: bool,
    },
    /// "pay {2}" / "pay 2 life", inside "you may": it happens only if the
    /// controller can pay; "If you do" then sees whether it did.
    Pay {
        mana: ManaCost,
        life: u32,
        /// "you may pay {1}{G} any number of times" (the Adversaries):
        /// the controller chooses how many times as they pay (CR 601.2b
        /// by analogy: the number is chosen, then `mana` that many times
        /// paid at once); the number is the resolution's X, so the
        /// reflexive ability after ("When you pay this cost one or more
        /// times, ...", only if it was paid at least once) sees it.
        #[serde(default)]
        any_times: bool,
        /// "you may pay life equal to its power" (Madame Null, Power
        /// Broker): the life to pay, counted as it resolves (in place of
        /// `life`); the life paid is the resolution's `trigger_amount`, so
        /// "that many" after "If you do" is it.
        #[serde(default)]
        life_count: Option<Num>,
        /// With `any_times`, "you may pay {1} up to three times"
        /// (Hawkeye, Master Marksman): at most this many times (0: no
        /// limit).
        #[serde(default)]
        max_times: u8,
    },
    /// "If you do, [these]": only if the optional action before happened
    /// (CR 608.2c).
    IfYouDo(Vec<Effect>),
    /// "If you do or if you control a Dragon, [these]" (Dragon's
    /// Disciple): if the optional action before happened, or the pool's
    /// condition holds for the controller.
    IfYouDoOr(u16, Vec<Effect>),
    /// "Otherwise, [these]" (CR 608.2c): only if the conditional sentence
    /// just before ("If you control an Eldrazi Spawn, ...", "If you win,
    /// ...") didn't happen. Those set the resolution's `did` to whether
    /// they did.
    Otherwise(Vec<Effect>),
    /// "When you do, [this]": a reflexive triggered ability (CR 603.12),
    /// registered in the pool (`CardPool::register_ability`, trigger
    /// `TriggerSpec::Reflexive`), that triggers if the optional action
    /// before happened; its targets are chosen as it is put on the stack.
    Reflexive(AbilityId),
    /// "[these] unless [payer] pays {2}": the payer may pay; if they
    /// don't, the effects happen. `discard` cards of the payer's choice
    /// are part of the payment ("unless that player discards a card",
    /// ward's and echo's "—Discard a card.").
    UnlessPays {
        payer: Recipient,
        mana: ManaCost,
        life: u32,
        discard: u32,
        /// "Ward—Waterbend {4}" (CR 701.67a): the payer may tap their
        /// untapped artifacts and creatures for the generic part.
        waterbend: bool,
        /// "Ward—Discard a card at random." (CR 701.9b).
        discard_random: bool,
        /// "Ward—{2}, Pay 2 life.": the mana and the life together;
        /// otherwise mana with life is "{1} or 1 life", either.
        #[serde(default)]
        both: bool,
        effects: Vec<Effect>,
    },
    /// A ward cost of any kind (CR 702.21a: "counter it unless that player
    /// pays [cost]"): "Ward—Sacrifice three permanents.", "Ward—Pay life
    /// equal to this creature's power.", "Ward—Get five poison counters.",
    /// "Ward—Collect evidence 4.", "Ward—Discard a card or pay {2}.". The
    /// payer may pay one of the alternatives in full, chosen as it
    /// resolves (a cost can't be paid in part, CR 118.3); if they don't,
    /// the effects happen.
    UnlessPaysCost {
        payer: Recipient,
        alts: Vec<UnlessCost>,
        effects: Vec<Effect>,
    },
    /// "... unless they sacrifice a nonland permanent of their choice or
    /// discard a card" (a punisher, CR 608.2d): the payer may sacrifice a
    /// permanent matching `filter` (or, with `or_discard`, discard a
    /// card) to stop `effects`.
    UnlessSacrifices {
        payer: Recipient,
        filter: ObjFilter,
        or_discard: bool,
        /// "... unless target opponent sacrifices a creature of their
        /// choice or pays 3 life" (Indulgent Tormentor): paying this much
        /// life stops it too (CR 119.4: with at least that much). 0: no.
        #[serde(default)]
        or_life: u32,
        effects: Vec<Effect>,
    },
    /// "Each opponent may discard a card or sacrifice a permanent of their
    /// choice.", "Each player may discard a card." (CR 608.2d): each
    /// recipient player in turn may sacrifice one of their permanents
    /// matching `sacrifice` or (with `discard`) discard a card; those who
    /// do neither are `Recipient::Declined` for what follows ("...
    /// deals 3 damage to each opponent who didn't").
    MayOr {
        who: Recipient,
        sacrifice: Option<ObjFilter>,
        discard: bool,
    },
    /// "Sacrifice it unless you discard a card at random", "... unless you
    /// return two Forests you control to their owner's hand": the
    /// controller may do `act` (CR 608.2d, chosen as it resolves); unless
    /// they do (and can do it all), `effects` happen.
    UnlessYou {
        act: Vec<Effect>,
        effects: Vec<Effect>,
    },
    /// "If this spell was kicked, [do these]" (CR 702.33c).
    IfKicked(Vec<Effect>),
    /// "If that creature was a Human, [do these]": the `n`th target,
    /// judged as it last existed if it has left (CR 608.2h). `n` of
    /// `IF_TRIGGER_OBJ` is the triggering object instead ("Whenever
    /// another creature you control enters, ... If it's a Spider, ...").
    /// With `negated`, `then` happens if it doesn't match ("If it wasn't
    /// attacking", "If that creature wasn't dealt damage this turn").
    IfTarget {
        n: u8,
        filter: Box<ObjFilter>,
        then: Vec<Effect>,
        #[serde(default)]
        negated: bool,
        /// "If that creature had a +1/+1 counter on it" (Rite of the
        /// Serpent): a counter qualifier judged as the target last existed
        /// on the battlefield once it has left (CR 608.2h), not only while
        /// it is there.
        #[serde(default)]
        last_known: bool,
    },
    /// "If you control a Treefolk, [these]": the pool's `n`th static
    /// condition, judged for the controller as the effect resolves.
    IfCondition(u16, Vec<Effect>),
    /// "[base]. If this spell was kicked, [alt] instead." (CR 608.2c:
    /// later text modifies the earlier instruction; not a replacement
    /// effect). Exactly one list happens, chosen as it resolves.
    Instead {
        cond: EffectCond,
        base: Vec<Effect>,
        alt: Vec<Effect>,
    },
    /// "has base power and toughness N/N until end of turn" (layer 7b).
    SetBasePt {
        to: Recipient,
        power: i32,
        toughness: i32,
    },
    /// "have base power and toughness X/X until end of turn" (layer 7b):
    /// both `n`, evaluated as the effect resolves (Biomass Mutation).
    SetBasePtVar {
        to: Recipient,
        n: Num,
    },
    /// "has base power 4 until end of turn", "this creature's base power
    /// becomes equal to the number of Towns you control" (layer 7b, CR
    /// 613.4b): the power only, `n` fixed as the effect resolves (CR
    /// 608.2h).
    SetBasePower {
        to: Recipient,
        n: Num,
    },
    /// "has base toughness 1 until end of turn" (Vhati il-Dal; layer 7b):
    /// the toughness only, `n` fixed as the effect resolves.
    SetBaseToughness {
        to: Recipient,
        n: Num,
    },
    /// "becomes a 4/4 Spirit artifact creature that's no longer an
    /// Equipment" (Haunted Plate Mail): after the `Animate`, the subtype
    /// removed until end of turn (layer 4).
    LoseSubtype {
        to: Recipient,
        subtype: Subtype,
    },
    /// `n` fixed as the effect resolves and read as `Num::ThatMuch` by
    /// `then` ("add an amount of {C} equal to the amount of mana spent to
    /// cast that spell at the beginning of your next main phase", Mana
    /// Sculpt): a delayed trigger created inside keeps it as its amount
    /// (CR 608.2h).
    FixAmount {
        n: Num,
        then: Vec<Effect>,
    },
    /// "sacrifice this creature unless you pay {1} for each other
    /// creature you control", "draw a card unless that player pays {X},
    /// where X is this creature's power" (Fettergeist, Esper Sentinel):
    /// `n` fixed as the effect resolves and read as X by `then` (an
    /// `Effect::UnlessPays` with {X}).
    WithX {
        n: Num,
        then: Vec<Effect>,
    },
    /// Create a delayed triggered ability (CR 603.7) about the recipient:
    /// `ability` is a registered triggered ability (see
    /// `CardPool::register_ability`) whose effects see the recipient as
    /// `Recipient::SameObject`. A delayed trigger on an event rather than
    /// a step ("When that creature dies this turn, ...") watches for the
    /// recipient leaving the battlefield and, if `this_turn`, ends with the
    /// turn (CR 603.7b, 603.7c).
    Delayed {
        ability: AbilityId,
        about: Recipient,
        this_turn: bool,
        /// Its `TriggerSpec::Leaves(TriggerObj::This)` event is the
        /// source leaving the battlefield, not the object it is about
        /// ("When this artifact leaves the battlefield this turn, destroy
        /// that creature.", War Barge; "Exile those tokens when Mysterio
        /// leaves the battlefield."). The object it is about leaving first
        /// ends it.
        #[serde(default)]
        watch_source: bool,
    },
    /// Haunt (CR 702.55a): "exile it haunting target creature": the
    /// source card, from its owner's graveyard, is exiled and haunts the
    /// target: its `CardDef::haunted` ability becomes a delayed trigger
    /// about that creature (702.55b-c).
    ExileHaunting,
    /// Champion (CR 702.72a): "sacrifice it unless you exile another
    /// [object] you control": the controller may choose another permanent
    /// they control matching the filter; it is exiled, linked to the
    /// source (its "When this leaves the battlefield, return the exiled
    /// card" returns it, 702.72b), or else the source is sacrificed.
    Champion(ObjFilter),
    /// Exile a permanent.
    Exile {
        what: Recipient,
    },
    /// Exile a permanent, remembering it as exiled by the source (CR
    /// 607.2a): for its other ability's "the exiled card"
    /// (`Recipient::ExiledCard`, Journey to Nowhere), the compiler turns
    /// the card's `Exile`s into these. With `until`, "exile target
    /// creature until this enchantment leaves the battlefield" (CR 610.3):
    /// nothing is exiled if the source has already left (610.3a), and the
    /// card returns under its owner's control (610.3c) as soon as the
    /// source leaves.
    ExileLinked {
        what: Recipient,
        until: bool,
    },
    /// "Exile target creature or enchantment you don't control until
    /// target enchantment you control leaves the battlefield." (Calix,
    /// Destiny's Hand; CR 610.3): `what` is exiled linked to the `host`
    /// permanent and returns as soon as it leaves; nothing is exiled if
    /// the host isn't on the battlefield (610.3a).
    ExileUntilHost {
        what: Recipient,
        host: Recipient,
    },
    /// Return a card from exile or a graveyard to the battlefield under its
    /// owner's control (or, `under_you`, the ability's controller's:
    /// "return that card to the battlefield under your control"),
    /// optionally tapped or with counters on it. An Aura with `attached`
    /// enters attached to that permanent ("return this card from your
    /// graveyard to the battlefield attached to that creature", CR
    /// 303.4f), or stays put if it can't enchant it (CR 303.4g).
    ReturnToBattlefield {
        what: Recipient,
        counters: Option<(CounterKind, u32)>,
        tapped: bool,
        under_you: bool,
        /// "return him to the battlefield under an opponent's control"
        /// (Zuko, Conflicted): an opponent of the ability's controller
        /// (the next in turn order) controls it.
        #[serde(default)]
        under_opponent: bool,
        #[serde(default)]
        attached: Option<Recipient>,
        /// "with a hexproof counter and an indestructible counter on it":
        /// counters of a second kind.
        #[serde(default)]
        more: Option<(CounterKind, u32)>,
        /// "If it enters as a creature, it enters with an additional +1/+1
        /// counter on it." (Teferi's Time Twist): the counters only on a
        /// card that will be a creature (judged by its card).
        #[serde(default)]
        if_creature: bool,
        /// "Return it to the battlefield transformed under your control"
        /// (CR 712.14a): a transforming double-faced card enters with its
        /// back face up; any other card stays where it is.
        #[serde(default)]
        transformed: bool,
    },
    /// The ability's source becomes a copy of the recipient (CR 707),
    /// keeping its own definition's `copy_except` if `except`. With `who`,
    /// those objects become copies instead ("target artifact becomes a
    /// copy of ...", "each other creature becomes a copy of ..."); `until`
    /// ends the copy effect ("until end of turn", "until your next turn").
    BecomeCopy {
        of: Recipient,
        except: bool,
        #[serde(default)]
        who: Option<Recipient>,
        #[serde(default)]
        until: CopyUntil,
    },
    /// Create a token that is a copy of the recipient (CR 707.2, 111.4),
    /// with the source definition's `copy_except` if `except`.
    CreateTokenCopy {
        of: Recipient,
        except: bool,
        /// "create two tokens that are copies of it": how many for each
        /// object (CR 111.4).
        count: Num,
        /// "create a tapped token that's a copy of ...": it enters tapped
        /// (CR 614.1c). "Tapped and attacking" is this and a following
        /// `CreatedAttack` (CR 508.4).
        #[serde(default)]
        tapped: bool,
        /// "Target player creates a token that's a copy of ..."
        /// (Echocasting Symposium): that player creates and controls it;
        /// `None` is the effect's controller.
        #[serde(default)]
        who: Option<Recipient>,
        /// The definition whose `copy_except` applies instead of the
        /// source's (Ember Island Production: each mode its own
        /// exceptions, a definition the card language derives).
        #[serde(default)]
        except_from: Option<CardRef>,
    },
    /// "Each opponent gets a poison counter" (CR 122.1f).
    AddPoison {
        count: Num,
        who: Recipient,
    },
    /// "You get {E}{E}" (CR 107.14).
    AddEnergy {
        count: Num,
        who: Recipient,
    },
    /// "Pay {E}{E}", inside "you may": like `Pay`. `PAY_ANY_ENERGY`: "you
    /// may pay any amount of {E}", the amount chosen as it resolves; later
    /// "X" and "that much" in the resolution are the amount paid.
    PayEnergy(u32),
    /// "Level 2" (a Class's level ability, CR 716.2a: the stage is the
    /// level less one) or "it becomes solved" (a Case's to-solve ability,
    /// CR 719.3a: stage 1): the source becomes that stage of its card
    /// (`CardDef::stages`) if it is at an earlier one, gaining the
    /// abilities the stage adds (CR 716.2b, 719.3b).
    BecomeStage(u8),
    /// "You become the monarch" (CR 725): `You`, or for the monarch's own
    /// combat-damage trigger `TriggeringController` (CR 725.2).
    BecomeMonarch {
        who: Recipient,
    },
    /// "You take the initiative" (CR 726): `You`, or for the initiative's
    /// combat-damage trigger `TriggeringPlayer`. Taking it triggers a
    /// venture into Undercity (CR 726.2), even for its holder (726.5).
    TakeInitiative {
        who: Recipient,
    },
    /// Venture into the dungeon (CR 701.49); `undercity`: venture into
    /// Undercity (CR 701.49d, the initiative's).
    Venture {
        undercity: bool,
    },
    /// The Ring tempts you (CR 701.54).
    RingTempts,
    /// The speed trigger's effect (CR 702.179d): speed increases by 1, to
    /// at most 4. Built-in only.
    IncreaseSpeed,
    /// Ascend on an instant or sorcery (CR 702.131a): the city's blessing
    /// if the controller controls ten or more permanents.
    Ascend,
    /// "Target creature gets -4/-0 until your next turn", "can't attack
    /// until your next turn", goad (CR 701.15): an effect on the recipient
    /// that ends as the controller's next turn begins (CR 611.2b).
    UntilYourNextTurn {
        to: Recipient,
        parts: Vec<Modification>,
    },
    /// "<effects> until your next turn", "... for as long as this creature
    /// remains on the battlefield" (CR 611.2b): the effects, each
    /// continuous effect they would create until end of turn lasting
    /// `lasting` instead. One whose duration is linked to the source does
    /// nothing if the source has already left (CR 611.2b).
    Lasting {
        lasting: Lasting,
        effects: Vec<Effect>,
    },
    /// "Then repeat this process X more times." (Another Round): the
    /// effects, then `extra` more times, each pass with a fresh this-way
    /// log (what that pass exiled and chose, CR 608.2c).
    Repeat {
        extra: Num,
        effects: Vec<Effect>,
        /// The effects `extra` times in all, not `extra` more times (none
        /// for 0): "distribute that many +1/+1 counters among any number
        /// of creatures you control", a counter at a time (Feast of the
        /// Victorious Dead).
        #[serde(default)]
        exact: bool,
    },
    /// "If the exiled card is a land card, repeat this process." (Sin,
    /// Spira's Punishment), "Then if an opponent controls more lands than
    /// you, repeat this process once." (Claim Jumper): the effects, done
    /// again each time an `Effect::RepeatProcessAgain` among them (inside
    /// a condition) is reached, each pass with a fresh this-way log (CR
    /// 608.2c) that keeps whether the library was searched.
    RepeatProcessWhile(Vec<Effect>),
    /// "repeat this process" (`once`: "repeat this process once", at most
    /// one more pass): asks the enclosing `Effect::RepeatProcessWhile`
    /// for another pass.
    RepeatProcessAgain {
        once: bool,
    },
    /// Copy the source spell (CR 707.10), as it is on the stack or as it
    /// last existed there; its controller may choose new targets for the
    /// copy (CR 707.10c). Conspire's trigger (`Builtin::Conspire`).
    CopySpell,
    /// "Copy target instant or sorcery spell you control", "copy that
    /// spell", "copy it X times" (CR 707.10): `times` copies of each
    /// recipient spell (as it is on the stack, or as it last existed
    /// there), controlled by the ability's controller. With `new_targets`
    /// ("You may choose new targets for the copy"), the copy's controller
    /// may change its targets (CR 707.10c); with `except`, the source
    /// definition's `copy_except` applies to the copy ("except the copy
    /// isn't legendary", CR 707.9b). A copy of a permanent spell becomes a
    /// token as it resolves (CR 608.3f).
    CopySpells {
        what: Recipient,
        times: Num,
        new_targets: bool,
        except: bool,
    },
    /// "copy that spell for each other creature you control that the
    /// spell could target. Each copy targets a different one of those
    /// creatures." (Zada, Hedron Grinder; Mirrorwing Dragon and Precursor
    /// Golem inside `PlayerDoes`, CR 707.10): for each object of `among`
    /// that the triggering spell's single target could be changed to
    /// (legal for the copy's controller, not its present target), a copy
    /// of the spell controlled by the ability's controller with that
    /// object as its target. With `one`, the controller chooses one of
    /// those objects and makes one copy targeting it ("choose one of those
    /// creatures. Copy that spell. The copy targets the chosen creature.",
    /// Beamsplitter Mage).
    CopyForEachTarget {
        among: Recipient,
        #[serde(default)]
        one: bool,
    },
    /// Goad (CR 701.15): until the controller's next turn, each recipient
    /// creature attacks each combat if able and attacks a player other
    /// than the controller if able.
    Goad {
        what: Recipient,
    },
    /// "If it would leave the battlefield, exile it instead of putting it
    /// anywhere else" (unearth, CR 702.84a): each recipient on the
    /// battlefield is marked (`OBJ_EXILE_ON_LEAVE`) and exiled instead
    /// whenever it would leave for another zone.
    ExileOnLeave {
        what: Recipient,
    },
    /// "Each player loses 2 life unless they discard a card" (`unless`
    /// `None`) / "... unless they sacrifice a creature, artifact, or land
    /// of their choice": each player in turn order chooses (CR 101.4).
    PunishEach {
        life: u32,
        unless: Option<ObjFilter>,
    },
    /// "Draw three cards and reveal them. You may cast one of them without
    /// paying its mana cost." (Mad Wizard's Lair).
    DrawCastOne {
        count: u32,
    },
    /// Casting from among the cards this resolution just exiled or
    /// revealed, as the effect finishes (CR 608.2g: timing ignored): "You
    /// may cast that card.", "You may cast it without paying its mana cost
    /// if that spell's mana value is 8 or less.", "You may cast up to two
    /// spells from among the exiled cards without paying their mana
    /// costs.", "... any number of instant and/or sorcery spells from
    /// among them ...". With `exiled`, the cards the resolution exiled
    /// (`ThisWay::Exiled`) still in exile, `count` of them at most (`None`:
    /// any number), each matching `filter`; without, the resolution's card
    /// ("that card": `EffectCtx::created`) wherever it is (exile, or the
    /// top of a library after "look at the top card"). `mv` bounds the
    /// spell's mana value (at most, or with `below` less than). Sets "if
    /// you do" to whether one will be cast. With `discarded`, the card
    /// the resolution discarded (`ThisWay::Discarded`), still in the
    /// graveyard ("you may cast the discarded card without paying its mana
    /// cost", Malcolm, Alluring Scoundrel).
    CastAmong {
        exiled: bool,
        #[serde(default)]
        discarded: bool,
        /// With `exiled`, the controller's graveyard cards instead of the
        /// cards the resolution exiled ("Cast any number of red instant
        /// and/or sorcery cards from your graveyard ...", Chandra Ablaze).
        #[serde(default)]
        graveyard: bool,
        count: Option<u8>,
        filter: Option<ObjFilter>,
        mv: Option<Num>,
        below: bool,
        cost: AmongCost,
    },
    /// "Exile cards from the top of your library until you exile cards
    /// with total mana value 4 or greater." ("Each opponent exiles cards
    /// from the top of their library until they have exiled cards with
    /// total mana value 5 or greater this way."): each recipient player
    /// exiles from the top until the mana values of the cards they
    /// exiled add up to `total`, or the library runs out. The last card
    /// is the resolution's card.
    ExileUntilTotal {
        who: Recipient,
        total: Num,
    },
    /// "You may cast a spell from your hand with mana value less than or
    /// equal to that damage without paying its mana cost", "you may cast
    /// target instant or sorcery card from your graveyard without paying
    /// its mana cost" (CR 608.2g: cast as the effect finishes, timing
    /// ignored). `what` names the card (a target); without it, the
    /// controller chooses a card in their hand matching `filter` with mana
    /// value at most `max_mv`. With `exile`, "If that spell would be put
    /// into your graveyard, exile it instead."
    CastFree {
        what: Option<Recipient>,
        filter: Option<ObjFilter>,
        max_mv: Option<Num>,
        exile: bool,
        /// "you may play the exiled card without paying its mana cost"
        /// (hideaway, CR 702.75): a land among the cards may be played
        /// (CR 305.1: on the controller's own turn, with a land play
        /// left; timing is otherwise ignored).
        #[serde(default)]
        play: bool,
        /// Paid rather than free, where the card comes from, and what
        /// the cast adds (`CastFreeMore`).
        #[serde(default)]
        more: CastFreeMore,
    },
    /// Hideaway N (CR 702.75a): "look at the top N cards of your library,
    /// exile one face down, then put the rest on the bottom in a random
    /// order." The exiled card is linked to the source
    /// (`LinkedExile::face_down`, CR 607.2a) for its "the exiled card".
    Hideaway {
        count: u32,
    },
    /// "Reveal the top ten cards of your library. Put a creature card from
    /// among them onto the battlefield with three +1/+1 counters on it.
    /// ... Then shuffle." (Throne of the Dead Three): the creature is
    /// `Recipient::CreatedObject` afterwards.
    RevealPutCreature {
        count: u32,
        counters: u32,
    },
    /// Proliferate (CR 701.27): the controller adds one of each kind of
    /// counter already there to the permanents and players they choose;
    /// the engine chooses their own permanents' and players' beneficial
    /// counters and opponents' harmful ones (+1/+1 and loyalty on yours,
    /// -1/-1 on theirs, poison on opponents). "Proliferate X times":
    /// `times` separate proliferates, each its own event (CR 701.27).
    Proliferate {
        times: Num,
    },
    /// The recipient creature explores (CR 701.44): its controller reveals
    /// the top card of their library; a land goes to their hand, otherwise
    /// the creature gets a +1/+1 counter and the card may go to the
    /// graveyard. It explores `times` times ("it explores X times"),
    /// each a separate explore (CR 701.44).
    Explore {
        what: Recipient,
        times: Num,
    },
    /// The recipient permanent endures `count` (CR 701.63): its
    /// controller puts that many +1/+1 counters on it or creates a
    /// `count`/`count` white Spirit creature token (`token`; for a count
    /// not known until it resolves, a 0/0 Spirit given that base power
    /// and toughness). Endure 0 does nothing (CR 701.63b).
    Endure {
        what: Recipient,
        count: Num,
        token: CardRef,
    },
    /// "Target creature phases out" (CR 702.26b): it phases in before its
    /// controller untaps during their next untap step.
    PhaseOut {
        what: Recipient,
    },
    /// "Until the end of your next turn, they can't phase in." (Teferi,
    /// Timeless Voyager), "It can't phase in for as long as you control
    /// this Saga." (The Phasing of Zhalfir): inside an `Effect::Lasting`
    /// (`EndOfYourNextTurn` or `YouControlSource`), the permanents the
    /// last `PhaseOut` phased out stay phased out for that long (CR
    /// 702.26a, 611.2b).
    NoPhaseIn,
    /// "Put a +1/+1 counter or a loyalty counter on it." (Elspeth
    /// Conquers Death, after returning a creature or planeswalker card;
    /// CR 122.1): each recipient permanent gets one `creature` counter if
    /// it's a creature, else one `other` counter if it's a planeswalker.
    AddCounterByType {
        to: Recipient,
        creature: CounterKind,
        other: CounterKind,
    },
    /// Amass N (CR 701.47): put N +1/+1 counters on an Army the
    /// controller controls, creating `token` (a 0/0 Army) first if they
    /// control none.
    Amass {
        count: Num,
        token: CardRef,
    },
    /// Empower Jace N: put N loyalty counters on a Jace planeswalker
    /// token the controller controls, creating `token` (the blue Jace
    /// with 0 loyalty, "[−1]: Surveil 1" and "[−3]: Draw a card.") first
    /// if they control none. A nontoken Jace doesn't count.
    EmpowerJace {
        count: Num,
        token: CardRef,
    },
    /// The source's echo has been dealt with (CR 702.30a).
    ClearEcho,
    /// "You may cast this card for as long as it remains exiled" (CR
    /// 601.3): the source's card, in exile (exiled as the ability's cost),
    /// may be cast by the ability's controller while it stays there.
    MayCastThisFromExile,
    /// Warp's delayed trigger (CR 702.185a, `Builtin::WarpExile`): exile
    /// the permanent; its owner may cast it from exile on a later turn.
    WarpExile,
    /// Ripple's trigger (CR 702.60a, `Builtin::Ripple`), N from the
    /// source's card.
    Ripple,
    /// "Look at the top four cards of your library. You may reveal a
    /// creature card from among them and put it into your hand. Put the
    /// rest on the bottom of your library in any order." `filter` None is
    /// any card ("Put one of them into your hand"); `all` takes every
    /// match ("Put all creature cards revealed this way into your hand");
    /// the rest go to the bottom or, with `rest_graveyard`, the graveyard.
    /// `take` is how many may be taken (`u32::MAX`: any number: "You may
    /// reveal any number of creature cards"); `also` takes one more
    /// matching it ("a creature card and/or a land card"); `random` puts
    /// the rest on the bottom in a random order. With `top` the card taken
    /// stays on top of the library instead of going to the hand ("You may
    /// put one of those cards back on top of your library. Put the rest
    /// into your graveyard."). With `onto` the cards taken go onto the
    /// battlefield under the controller's control instead, tapped with
    /// `Some(true)` ("You may put a creature card from among them onto the
    /// battlefield", "Put up to two land cards ... onto the battlefield
    /// tapped"). With `shuffle` the cards not taken stay in the library
    /// and it is shuffled ("Then shuffle.", CR 701.24; `rest_graveyard` and
    /// `random` unused); with `at_random` the cards taken are picked at
    /// random among those matching ("Put a random creature card from among
    /// them onto the battlefield."). With `split`, the cards taken that
    /// match it go onto the battlefield tapped and the others into the
    /// hand ("Put all land cards revealed this way onto the battlefield
    /// tapped and put all creature cards revealed this way into your
    /// hand.").
    Dig {
        count: Num,
        filter: Option<ObjFilter>,
        optional: bool,
        all: bool,
        rest_graveyard: bool,
        take: u32,
        /// "Put X cards from among them into your hand" (Stargaze): the
        /// take as a number expression, in place of `take`.
        #[serde(default)]
        take_num: Option<Num>,
        /// "Put up to two creature cards with total mana value 6 or less
        /// from among them": the printed mana values of the cards taken add
        /// up to at most this (X the spell's).
        #[serde(default)]
        total_mv: Option<Num>,
        also: Option<ObjFilter>,
        /// "an Angel card, a Demon card, and/or a Dragon card" (Kaalia,
        /// Zenith Seeker): one card more matching this, after `also`.
        #[serde(default)]
        also2: Option<ObjFilter>,
        random: bool,
        top: bool,
        #[serde(default)]
        onto: Option<bool>,
        #[serde(default)]
        shuffle: bool,
        #[serde(default)]
        at_random: bool,
        #[serde(default)]
        split: Option<ObjFilter>,
        /// "Reveal cards from the top of your library until you reveal two
        /// land cards." (CR 701.20): the cards looked at are those from the
        /// top down to the `count`th matching `filter` (or the whole
        /// library), revealed.
        #[serde(default)]
        until: bool,
        /// "You may put it onto the battlefield if it's your turn. If you
        /// don't put it onto the battlefield, put it into your hand.": each
        /// card taken may go onto the battlefield instead of the hand.
        #[serde(default)]
        field: Option<DigField>,
        /// "Then put any number of land cards from among them onto the
        /// battlefield tapped and the rest into your graveyard.": after the
        /// take, any number of the cards left matching this go onto the
        /// battlefield under the controller's control (tapped with `true`).
        #[serde(default)]
        second: Option<Box<(ObjFilter, bool)>>,
        /// "You may exile a nonland card from among them. If you do, it
        /// becomes plotted. Put the rest into your hand." (Make Your Own
        /// Luck): the cards taken are exiled and plotted (CR 702.170), and
        /// with `rest_hand` the rest go into the hand.
        #[serde(default)]
        exile_plot: bool,
        #[serde(default)]
        rest_hand: bool,
        /// "You may put one of those cards back on top of your library.
        /// Exile the rest." (Devourer of Destiny): the rest are exiled.
        #[serde(default)]
        rest_exile: bool,
        /// "If that card has mana value 3 or less, it enters with three
        /// additional +1/+1 counters on it." (Turntimber Symbiosis): a card
        /// taken onto the battlefield with mana value at most `.0` enters
        /// with `.1` +1/+1 counters (CR 122.6).
        #[serde(default)]
        onto_counters: Option<(u8, u32)>,
        /// "You may put a land card from among them onto the battlefield
        /// tapped. If you don't, put a card from among them into your
        /// hand." (Planar Genesis): with nothing taken, one card of any
        /// kind goes into the hand.
        #[serde(default)]
        else_hand: bool,
        /// "You may exile a creature card from among them." (Feral
        /// Encounter, The Key to the Vault): the cards taken are exiled,
        /// the last the resolution's card ("the exiled card").
        #[serde(default)]
        exile: bool,
        /// "You may cast a spell from among them with mana value less than
        /// or equal to ... without paying its mana cost. Put the rest on
        /// the bottom of your library in a random order." (Cosmic Cube; CR
        /// 608.2g): the card taken, castable without paying its mana cost,
        /// stays in the library and is cast from there as the effect
        /// finishes; the rest go as usual.
        #[serde(default)]
        cast: bool,
        /// "Look at the top five cards of your library, cloak two of them,
        /// and put the rest on the bottom of your library in a random
        /// order." (Hide in Plain Sight): the cards taken are cloaked (CR
        /// 701.58a).
        #[serde(default)]
        cloak: bool,
        /// "Put all creature cards revealed this way into your graveyard,
        /// then put the rest on the bottom of your library in a random
        /// order." (Old Stickfingers): the cards taken go to the graveyard.
        #[serde(default)]
        graveyard: bool,
        /// "For each card type, you may exile a card of that type from
        /// among them.": the take is one card for each card type (or
        /// color) at most, in place of `take` (`DigPer`); with `until`,
        /// `filter` is only the cards counted.
        #[serde(default)]
        per: Option<DigPer>,
    },
    /// "Look at the top three cards of your library. Put one of those cards
    /// into your hand, one on top of your library, and one on the bottom of
    /// your library." (Telling Time), "Look at the top two cards of target
    /// opponent's library, then exile one of them.", "Reveal the top three
    /// cards of your library. An opponent chooses one of them. Put that
    /// card into your graveyard and the rest into your hand.": the top
    /// `count` cards of `of`'s library (revealed with `reveal`); for each
    /// of `piles` in turn the chooser (the controller, or with `opponent`
    /// an opponent) picks one card still among them and it goes there; the
    /// cards left go to `rest`, or stay where they are with none. A card
    /// put on top stays on top once the others have gone.
    DigSplit {
        count: Num,
        of: Recipient,
        reveal: bool,
        opponent: bool,
        piles: Vec<SplitDest>,
        rest: Option<SplitDest>,
        /// "Then choose an opponent. They put one on the bottom of your
        /// library. Then you put one into your hand. ...": the controller
        /// and a chosen opponent pick in turn, the controller first.
        #[serde(default)]
        alternate: bool,
    },
    /// "Reveal the top five cards of your library and separate them into
    /// two piles. An opponent chooses one of those piles. Put that pile
    /// into your hand and the other into your graveyard." (Steam Augury),
    /// "An opponent separates those cards into two piles. Put one pile
    /// into your hand ..." (Fact or Fiction), "... into a face-down pile
    /// and a face-up pile" (Riddles in the Dark) (CR 700.3): the top
    /// `count` cards of the controller's library, revealed with `reveal`
    /// (else looked at by the separator). `separator` (the controller
    /// with none) puts each card in one of two piles (CR 700.3a: a pile
    /// may be empty); with `face_down`, the cards of the first pile stay
    /// unknown to the other players and the second pile's are revealed.
    /// Then the chooser (an opponent with `opponent_chooses`, else the
    /// controller) picks a pile: it goes to the controller's hand, the
    /// other to their graveyard.
    Piles {
        count: Num,
        reveal: bool,
        face_down: bool,
        separator: Option<Recipient>,
        opponent_chooses: bool,
        /// Where the cards come from and where the piles go.
        #[serde(default)]
        form: PileForm,
    },
    /// "Exile the top two cards of your library. Until the end of your next
    /// turn, you may play those cards." (impulse draw): the controller may
    /// play the exiled cards, paying their costs and following the usual
    /// timing rules and land-play allowance (CR 305.2, 601.3), for as long
    /// as `until` says.
    /// With `choose`, "Choose one of them.": only the card the
    /// controller chooses may be played. With `from`, the cards come from
    /// that player's library ("Target opponent exiles the top card of
    /// their library. You may play that card this turn.").
    /// With `face_down`, "Exile the top two cards of target opponent's
    /// library face down. You may look at and play those cards ...": the
    /// cards are exiled face down (CR 406.3), known to the controller only.
    /// With `cond`, "you may play it if you control a Kavu": the pool's
    /// static condition, judged whenever the controller could play it.
    ExilePlayable {
        count: Num,
        until: PlayUntil,
        #[serde(default)]
        choose: bool,
        #[serde(default)]
        from: Option<Recipient>,
        #[serde(default)]
        face_down: bool,
        #[serde(default)]
        cond: Option<u16>,
        /// "..., and mana of any type can be spent to cast them".
        #[serde(default)]
        rider: CastRider,
        /// "Its controller looks at the top card of that opponent's library
        /// and exiles it face down. They may play that card ...": this
        /// player exiles (from their own library unless `from`) and holds
        /// the permission, not the controller.
        #[serde(default)]
        by: Option<Recipient>,
        /// "you may cast spells from among those cards": spells only.
        #[serde(default)]
        cast_only: bool,
        /// "look at the top nine cards of target opponent's library, exile
        /// two of them face down, then put the rest on the bottom of their
        /// library in a random order" (Black Cat, Cunning Thief): with a
        /// nonzero `dig`, the top `dig` cards are looked at and `count` of
        /// them, chosen by the player, are exiled face down (known to
        /// them, CR 406.3); the rest go to the bottom at random.
        #[serde(default)]
        dig: u8,
        /// "..., then put the rest into their graveyard" (Thief of
        /// Sanity): with `dig`, the rest go to their owner's graveyard.
        #[serde(default)]
        dig_graveyard: bool,
    },
    /// "Look at the top three cards of your library, then put them back in
    /// any order" (the engine keeps the order). `who` owns the library
    /// ("target player's library") and `looker` looks ("That player looks
    /// at the top three cards of your library"): the looker knows those
    /// cards where they are (`GameObject::revealed`).
    LookAtTop {
        count: Num,
        who: Recipient,
        looker: Recipient,
    },
    /// "Reveal the top card of your library" (CR 701.20) or, with `look`,
    /// "look at the top card of your library": the card stays where it is
    /// and becomes the resolution's card ("it", "that card":
    /// `Recipient::CreatedObject`), for the `IfCard` and `PutCard` effects
    /// after it. Each recipient player's library is looked at in turn; the
    /// last one is the card. Every player knows a revealed card, only the
    /// controller a looked-at one, until it moves or its library is
    /// shuffled (`GameObject::revealed`).
    RevealTop {
        who: Recipient,
        look: bool,
    },
    /// "Exile cards from the top of your library until you exile a
    /// nonland card" ("Target opponent exiles cards from the top of their
    /// library until they exile a nonland card"): the recipient player
    /// exiles from the top until a card matching `filter` is exiled or the
    /// library runs out. The cards stay exiled; the matching card is the
    /// resolution's card ("that card").
    ExileUntilCard {
        who: Recipient,
        filter: ObjFilter,
    },
    /// "You may cast that card this turn.", "Until the end of your next
    /// turn, you may play that card.", "Until end of turn, you may cast
    /// that card without paying its mana cost.": the resolution's card, in
    /// exile, may be played by the controller for as long as `until`
    /// says, paying its costs with the usual timing (CR 601.3); with
    /// `cast`, only cast (not played as a land); with `free`, without
    /// paying its mana cost (CR 118.9).
    MayPlayCard {
        until: PlayUntil,
        cast: bool,
        free: bool,
        /// "You may cast target Zombie creature card from your graveyard
        /// this turn.": the targeted cards instead, where they are (a
        /// graveyard or exile).
        #[serde(default)]
        what: Option<Recipient>,
        /// "you may cast it from your graveyard as an Adventure" (CR
        /// 715.3): only its Adventure half.
        #[serde(default)]
        adventure: bool,
        /// "..., and mana of any type can be spent to cast that spell",
        /// "A spell cast this way costs {2} more to cast."
        #[serde(default)]
        rider: CastRider,
        /// "its owner may play it": the permission is each card's owner's,
        /// not the controller's. With `more_opponents`, the rider's cost
        /// increase applies only to an owner who is an opponent of the
        /// controller ("A spell cast by an opponent this way costs {2}
        /// more to cast.").
        #[serde(default)]
        owner: bool,
        #[serde(default)]
        more_opponents: bool,
        /// "You may cast red spells from among them this turn" (Chandra,
        /// Dressed to Kill): only the cards matching it, judged by their
        /// printed characteristics as the effect resolves, get the
        /// permission.
        #[serde(default)]
        spells: Option<Box<ObjFilter>>,
        /// "Until the end of your next turn, you may play one of those
        /// cards." (Flameskull): playing one of them ends the permission
        /// for the others (`PlayableExile::one_of`).
        #[serde(default)]
        one: bool,
    },
    /// "Reveal cards from the top of your library until you reveal a land
    /// card" (CR 701.20): the recipient player reveals from the top until a
    /// card matching `filter` is revealed or the library runs out. The
    /// revealed cards stay in the library, known to every player, and are
    /// the resolution's revealed cards (`PutCard` with `CardSet::Revealed`);
    /// the matching card, if any, is the resolution's card ("that card").
    RevealUntil {
        who: Recipient,
        filter: ObjFilter,
        /// "until they reveal four land cards" (Mind Funeral): until this
        /// many matching cards are revealed (one with `None`).
        #[serde(default)]
        count: Option<Num>,
    },
    /// Move counters from one permanent onto others (CR 122.5): "Move all
    /// counters from target creature onto another target creature", "Move
    /// a +1/+1 counter from this artifact onto target creature" (`kind`
    /// None is every kind, `count` None every counter). With the source
    /// gone from the battlefield, "put its counters on target creature you
    /// control" puts the counters it had as it last existed (CR 608.2h).
    /// Nothing moves if there is nowhere to put them.
    MoveCounters {
        from: Recipient,
        to: Recipient,
        kind: Option<CounterKind>,
        /// `None`: all of them; `Some(MOVE_X)`: the resolution's X;
        /// `Some(MOVE_ANY_NUMBER)`: "any number of",
        /// chosen as it resolves.
        count: Option<u32>,
    },
    /// "Then that player shuffles" (CR 701.24): each recipient player
    /// shuffles their library.
    ShuffleLibrary {
        who: Recipient,
    },
    /// "If it's a land card, [these]" / "If it isn't ...": whether the
    /// resolution's card (`RevealTop`, `RevealUntil`, or what the
    /// previous effect moved) matches `filter`, judged where it is; no
    /// card matches nothing either way. Sets the resolution's `did`, for
    /// an "Otherwise" after it.
    IfCard {
        filter: ObjFilter,
        negated: bool,
        /// Kinship's "If it shares a creature type with this creature"
        /// (CR 205.3m, changeling's every type included), as well as
        /// matching `filter`.
        #[serde(default)]
        shares_type: bool,
        /// "If a creature card is revealed this way, ...": the card must
        /// also be revealed to every player where it is (an optional
        /// "You may reveal that card." declined leaves it unrevealed).
        #[serde(default)]
        revealed: bool,
        then: Vec<Effect>,
    },
    /// "you may reveal it": every player knows the resolution's card
    /// where it is (CR 701.20).
    RevealCard,
    /// "Draw a card and reveal it": the card drawn is revealed, and is the
    /// resolution's card ("it") after.
    DrawReveal,
    /// "put it onto the battlefield", "put all cards revealed this way into
    /// your hand", "put them on the bottom of your library in any order":
    /// moves the resolution's card or revealed cards still in the library
    /// they were revealed from (CR 400.7: one that has moved is a new
    /// object). A card put into a hand keeps what players knew of it.
    /// With `random`, cards put on the bottom of a library go in a
    /// random order ("and the rest on the bottom of your library in a
    /// random order").
    PutCard {
        what: CardSet,
        to: CardDest,
        #[serde(default)]
        random: bool,
    },
    /// Adapt N (CR 701.46): if the source has no +1/+1 counters, it gets
    /// N.
    Adapt(u32),
    /// Bolster N (CR 701.39a): the controller chooses a creature they
    /// control with the least toughness among creatures they control and
    /// puts N +1/+1 counters on it.
    Bolster(Num),
    /// "Double target creature's power [and toughness] until end of turn"
    /// (CR 701.10a-c): it gets +X/+0 (+X/+Y), X its power (Y its
    /// toughness) as this resolves; a negative value gets more negative.
    DoublePt {
        to: Recipient,
        toughness: bool,
        /// "Triple ..." (CR 701.10): +2X/+0 (+2X/+2Y).
        #[serde(default)]
        triple: bool,
    },
    /// "Double the number of +1/+1 counters on ..." (`kind`), "... of each
    /// kind of counter on ..." (`None`) (CR 701.10e): each recipient gets
    /// as many of those counters as it already has. `Some(CounterKind::Any)`
    /// is "For each kind of counter on target permanent or player, give
    /// that permanent or player another counter of that kind" (Powerful
    /// Broker): one more of each kind, a player's poison and energy
    /// included.
    DoubleCounters {
        kind: Option<CounterKind>,
        to: Recipient,
    },
    /// "Double your life total" (CR 701.10d): each recipient player gains
    /// (or, below zero, loses) life equal to their life total.
    DoubleLife {
        who: Recipient,
    },
    /// "Your life total becomes half your starting life total, rounded
    /// up" (The Endstone; CR 119.5: each recipient player gains or loses
    /// the life needed to reach it).
    LifeBecomesHalfStarting {
        who: Recipient,
    },
    /// "Your life total becomes 26", "each player's life total becomes
    /// the number of creatures they control", "... becomes the lowest
    /// life total among all players" (CR 119.5): each recipient player
    /// gains or loses the life needed to reach it, so replacement effects
    /// and life triggers see a gain or a loss. A count is read for each
    /// player in turn (`ThatPlayer::Acting`); the highest and lowest are
    /// read once, before any total changes.
    LifeBecomes {
        who: Recipient,
        to: LifeTo,
    },
    /// "You win the game." (CR 104.2b): each recipient player wins,
    /// unless an opponent can't lose the game.
    WinGame {
        who: Recipient,
    },
    /// "You have no maximum hand size for the rest of the game" (CR
    /// 402.2): each recipient player's maximum hand size is gone; with
    /// `until_next_turn`, "... until your next turn" (Deep Space Scan):
    /// until that player's next turn begins.
    NoMaxHandSize {
        who: Recipient,
        until_next_turn: bool,
    },
    /// "Your maximum hand size is reduced by three for the rest of the
    /// game." (Inspired Idea, CR 402.2): the controller's maximum hand
    /// size, lowered for good (none stays none).
    ReduceMaxHandSize {
        by: u8,
    },
    /// "For each opponent, choose a land card that player owns exiled this
    /// way. You may play the chosen cards for as long as they remain
    /// exiled." (Ensign Pavel Chekov): of the cards this resolution
    /// exiled, still in exile and matching the filter, the controller
    /// chooses one each opponent owns, and may play it while it stays
    /// exiled (CR 608.2d: chosen as it resolves, not targeted).
    ChooseExiledPlay {
        filter: ObjFilter,
    },
    /// Firebending's effect (CR 702.189a): "add N {R}. Until end of
    /// combat, you don't lose this mana as steps and phases end."
    Firebend(Num),
    /// "[add mana]. Until end of turn, you don't lose this mana as steps
    /// and phases end." (CR 106.4, 500.4): the mana these effects add to
    /// the controller's pool stays as steps end, until the cleanup step
    /// ends.
    KeepMana(Vec<Effect>),
    /// "Until end of turn, you don't lose unspent red mana as steps and
    /// phases end." (CR 500.4): the controller's red mana stays in their
    /// pool as each step ends this turn, until the cleanup step.
    KeepRedManaThisTurn,
    /// "[add mana]. Spend this mana only to cast creature spells." (CR
    /// 106.6): the mana these effects add goes into the controller's pool
    /// as restricted mana (`GameState::restricted_pool`), each unit
    /// spendable only as the restriction allows.
    SpendOnly {
        effects: Vec<Effect>,
        restriction: Box<ManaRestriction>,
    },
    /// "[add mana]. When you spend this mana to cast a Dragon creature
    /// spell, you gain 2 life.": the mana these effects add goes into the
    /// pool (`GameState::restricted_pool`, spendable on any spell or
    /// ability) carrying the rider; spent to cast a spell matching
    /// `spells`, it triggers `ability` (a `TriggerSpec::Reflexive`
    /// triggered ability; "it" is that spell).
    SpendRider {
        effects: Vec<Effect>,
        spells: Box<ObjFilter>,
        ability: AbilityId,
    },
    /// "unless you waterbend {2}" (CR 701.67a): pay this generic mana,
    /// each {1} by mana or by tapping an untapped artifact or creature the
    /// controller controls; inside "you may" or "unless", like `Pay`.
    Waterbend(ManaCost),
    /// Earthbend N (CR 701.66a): the target land the controller controls
    /// becomes a 0/0 creature with haste in addition to its other types
    /// (indefinitely), gets N +1/+1 counters, and a delayed trigger
    /// (`Builtin::EarthbendReturn`) returns it to the battlefield tapped
    /// under the controller's control when it dies or is put into exile.
    Earthbend {
        count: Num,
        to: Recipient,
    },
    /// "Return all creature cards from your graveyard to the battlefield":
    /// every card in the controller's graveyard matching `filter` enters
    /// under its owner's control.
    GraveyardToBattlefield {
        filter: ObjFilter,
        /// "... to the battlefield tapped" (Splendid Reclamation).
        #[serde(default)]
        tapped: bool,
        /// "Put all creature cards from all graveyards onto the
        /// battlefield under your control": every graveyard's matching
        /// cards, under the controller's control.
        #[serde(default)]
        all_graveyards: bool,
        /// "Then each player returns all creature cards from their
        /// graveyard that weren't put there this way to the battlefield."
        /// (Bringer of the Last Gift): every graveyard's matching cards,
        /// under their owners' control, except those the resolution put
        /// into a graveyard (CR 608.2c).
        #[serde(default)]
        each_player_not_this_way: bool,
        /// "each player returns all cards with the same name as that spell
        /// from their graveyard to the battlefield" (Bloodbond March):
        /// every graveyard's matching cards, under their owners' control.
        #[serde(default)]
        each_player: bool,
        /// "... to the battlefield with an additional -1/-1 counter on it"
        /// (Pyrrhic Revival): each enters with these (CR 614.1c).
        #[serde(default)]
        counters: Option<(CounterKind, u32)>,
    },
    /// "Return all instant and sorcery cards from your graveyard to your
    /// hand." (Wisdom of Ages): every card in the controller's graveyard
    /// matching `filter` is put into its owner's hand, together.
    GraveyardToHand {
        filter: ObjFilter,
        /// "Each player returns all creature cards from their graveyard to
        /// their hand." (Empty the Catacombs): every player's graveyard,
        /// not only the controller's.
        each_player: bool,
    },
    /// Cloak (CR 701.58a): the top card of `of`'s library is put onto the
    /// battlefield face down under the controller's control as a 2/2
    /// creature with ward {2}; it may be turned face up for its mana cost
    /// if it's a creature card (CR 701.58b).
    CloakTop {
        of: Recipient,
    },
    /// Cloak (CR 701.58a) other cards: "Cloak a card from your hand."
    /// (Vannifar), "Exile any number of face-up creatures you control with
    /// disguise in a face-down pile, shuffle that pile, then cloak them."
    /// (Expose the Culprit). Each enters face down under the controller's
    /// control as a 2/2 creature with ward {2}.
    Cloak {
        from: CloakFrom,
    },
    /// "Exile all creature cards from target player's graveyard in a
    /// face-down pile, shuffle that pile, then manifest those cards."
    /// (Ghastly Conscription), "exile it and the top card of your library
    /// in a face-down pile, ... then manifest those cards" (Jeskai
    /// Infiltrator), "Exile target nontoken creature you own and the top
    /// two cards of your library in a face-down pile, shuffle that pile,
    /// then cloak those cards. They enter tapped." (Become Anonymous):
    /// `what`'s permanents, the cards matching `filter` in the graveyards
    /// of `graveyard_of`'s players, and the top `top` cards of the
    /// controller's library are exiled; each card that reached exile is
    /// manifested (CR 701.34a) or, with `cloak`, cloaked (CR 701.58a)
    /// under the controller's control, `tapped` or not.
    /// "Look at the top two cards of your library. Manifest one of those
    /// cards, then put the other on the top or bottom of your library."
    /// (Write into Being; CR 701.34a): the controller chooses which to
    /// manifest, then whether the other goes on top or on the bottom.
    ManifestOneOfTopTwo,
    ExilePile {
        what: Option<Recipient>,
        graveyard_of: Option<Recipient>,
        filter: Option<ObjFilter>,
        top: u8,
        cloak: bool,
        tapped: bool,
    },
    /// Paradigm's delayed trigger (CR 702.192a): a copy of the paradigm
    /// card (`GameState::paradigms`, by the trigger's source) is made in
    /// exile, and its controller may cast it without paying its mana cost;
    /// not cast, it ceases to exist.
    CastParadigmCopy,
    /// Epic's delayed trigger (CR 702.50a): a copy of the epic spell
    /// (`GameState::epics`, by the trigger's source) is put on the stack,
    /// its controller choosing new targets for it if they like; the copy
    /// has no epic.
    EpicCopy,
    /// Airbend (CR 701.65a): exile the permanent or spell; a card exiled
    /// this way may be cast by its owner for {2} rather than its mana cost
    /// for as long as it remains exiled.
    Airbend {
        what: Recipient,
    },
    /// "Create an X/X green Elemental creature token, where X is ...":
    /// fixes X as the effect resolves, before the token exists (CR
    /// 608.2h); the next `CreateToken`'s tokens of its own definition get
    /// base power and toughness X/X (CR 111.3: the values the creating
    /// effect defines; a layer-7b effect from their creation on).
    TokenPtX(Num),
    /// "Create a black Zombie creature token. Its power is equal to that
    /// card's power and its toughness is equal to that card's toughness."
    /// (Ritual of the Returned): the tokens the `CreateToken` before it
    /// created get base power `power` and toughness `toughness`, fixed as
    /// this resolves (CR 608.2h), a layer-7b effect lasting
    /// indefinitely (not a copiable value: a copy of the token is 0/0).
    CreatedPt {
        power: Num,
        toughness: Num,
    },
    /// Exchange control of two permanents (CR 701.12a-b): `a` and `b`, or
    /// the two objects `a` names when `b` is `None` ("two target
    /// creatures"). Nothing happens unless both are still on the
    /// battlefield under different controllers; then each controller
    /// gains control of the other's permanent indefinitely.
    ExchangeControl {
        a: Recipient,
        b: Option<Recipient>,
    },
    /// "Target opponent gains control of target permanent you control."
    /// (CR 613.1b): the first player `to` names gains control of each
    /// object `of` names, indefinitely. Sets the "if they do" flag when
    /// any of them changed controller.
    GiveControl {
        of: Recipient,
        to: Recipient,
        /// "Each player gains control of all nontoken permanents they own."
        /// (Brooding Saurian): each object goes to its owner instead, if
        /// that owner is among the players `to` names.
        to_owners: bool,
    },
    /// "Exchange life totals with target opponent" (CR 701.12c): the
    /// controller and the first player `with` names each gain or lose the
    /// life needed to reach the other's former total. Sets the "if you do"
    /// flag when the controller lost life ("If you lost life this way"),
    /// which the resolution's life-lost log then holds.
    ExchangeLife {
        with: Recipient,
    },
    /// "Exchange your life total with Evra's power.", "Exchange target
    /// opponent's life total with this creature's toughness." (CR
    /// 701.12d): the first player `who` names gains or loses the life
    /// needed to reach the first permanent `with` names's power (or
    /// `toughness`), and that permanent's base power (toughness) becomes
    /// the player's former life total for good (layer 7b). Neither happens
    /// if the life total can't change (CR 701.12b).
    ExchangeLifePt {
        who: Recipient,
        with: Recipient,
        toughness: bool,
    },
    /// "Two target players exchange life totals." (CR 701.12c): the first
    /// two players `who` names each gain or lose the life needed to reach
    /// the other's former total.
    ExchangeLifeBetween {
        who: Recipient,
    },
    /// Recruit (CR 701.70a): "Draw a card, then discard a card. If you
    /// discarded a nonland card this way, create a 1/1 white Human Soldier
    /// creature token." (`token`).
    Recruit {
        token: CardRef,
    },
    /// Populate (CR 701.36a): the controller chooses a creature token they
    /// control and creates a token that's a copy of it; with none, nothing
    /// happens (CR 701.36b).
    Populate,
    /// "Harness The Mind Stone": the source permanent becomes harnessed
    /// (`OBJ_HARNESSED`), so its ∞ ability is active.
    Harness,
    /// "End the turn." (CR 724.1): triggered abilities waiting to be put
    /// on the stack cease to exist, every object on the stack (this spell
    /// included) is exiled, and the game skips to the cleanup step.
    EndTurn,
    /// Incubate N (CR 701.53a): create `token` (an Incubator, a
    /// double-faced token, CR 111.10i) entering with N +1/+1 counters.
    /// `times`: "incubate 3 X times" (Progenitor Exarch), that many
    /// separate incubates (`Num::N(1)`: once).
    Incubate {
        count: Num,
        token: CardRef,
        times: Num,
    },
    /// Fabricate N (CR 702.123a): the controller may put N +1/+1 counters
    /// on the source; if they don't (or can't: it has left the
    /// battlefield), they create N `token`s (1/1 Servos).
    Fabricate {
        count: u32,
        token: CardRef,
    },
    /// The source becomes renowned (CR 702.112a, b), if it is still on the
    /// battlefield.
    BecomeRenowned,
    /// "This creature enters with a +1/+1 counter on it" inside an "as
    /// this enters" ability (`Replacement::EnterDoing`; CR 614.1c): the
    /// entering object (the source) enters with `count` more counters of
    /// `kind`. Anywhere else it does nothing.
    EntersWith {
        kind: CounterKind,
        count: Num,
    },
    /// "You may exert this creature as it attacks." (CR 701.43a): the
    /// source won't untap during its controller's next untap step, and
    /// "Whenever you exert a creature" triggers.
    Exert,
    /// "Target Mount you control becomes saddled until end of turn" (CR
    /// 702.171b).
    BecomeSaddledTarget {
        what: Recipient,
    },
    /// The recipient permanent becomes prepared (CR 722.3a): only one with
    /// a prepare spell, and only if it isn't already. Not `on`: "becomes
    /// unprepared", the designation removed.
    BecomePrepared {
        what: Recipient,
        on: bool,
    },
    /// "It becomes plotted." after the recipient card was exiled (CR
    /// 702.170a, c): a card in exile, followed through its zone change,
    /// becomes plotted; its owner may cast it free as a sorcery on a later
    /// turn ("exile target spell. It becomes plotted.", "you may exile a
    /// nonland card ... from your hand. If you do, it becomes plotted.").
    BecomePlotted {
        what: Recipient,
    },
    /// "exile that spell instead of putting it into your graveyard as it
    /// resolves. If you do, it becomes plotted." (Lilah, Undefeated
    /// Slickshot): marks the recipient spell (`OBJ_PLOT_ON_RESOLVE`); as
    /// it resolves it is exiled and plotted instead of going to the
    /// graveyard (CR 608.2n).
    PlotOnResolve {
        what: Recipient,
    },
    /// "exile it from their graveyard with a stash counter on it"
    /// (Tinybones, Bauble Burglar): the recipient card, from a graveyard,
    /// is exiled face up and a counter of `kind` is put on it there. With
    /// `on_resolve`, "exile that card with a dream counter on it instead
    /// of putting it into your graveyard as it resolves" (Goliath
    /// Daydreamer, CR 608.2n): the recipient spell is marked
    /// (`GameState::exile_on_resolve`), and as it resolves it is exiled
    /// with the counter instead of going to its owner's graveyard.
    ExileWithCounter {
        what: Recipient,
        kind: CounterKind,
        on_resolve: bool,
    },
    /// A Room's doors as an effect (CR 709.5): "unlock a locked door of
    /// up to one target Room you control", "unlock a locked door of a Room
    /// you control" (`own`: any Room its controller controls, `what`
    /// unused), "lock or unlock a door of target Room you control"
    /// (`lock`). The controller picks the Room and the door as it
    /// resolves (CR 608.2d); an unlocked door unlocks as by the special
    /// action, without paying its cost (CR 709.5f).
    Door {
        what: Recipient,
        own: bool,
        lock: bool,
    },
    /// Monstrosity N (CR 701.37a): if the source isn't monstrous, N +1/+1
    /// counters on it and it becomes monstrous.
    Monstrosity(Num),
    /// Suspect (CR 701.60a): the recipient permanents become suspected
    /// (`on`), or are no longer suspected (CR 701.60d).
    Suspect {
        what: Recipient,
        on: bool,
    },
    /// "Each opponent blights 1", "target opponent blights 2" (CR
    /// 701.68a): each player of the recipient puts N -1/-1 counters on a
    /// creature they control, chosen as it resolves.
    BlightBy {
        who: Recipient,
        n: u32,
    },
    /// The recipient creature connives (CR 701.50): its controller draws
    /// and discards a card; a nonland discard puts a +1/+1 counter on it.
    Connive {
        what: Recipient,
    },
    /// "connives X, where X is ..." (CR 701.50e): its controller draws X
    /// cards, then discards X cards, and it gets a +1/+1 counter for each
    /// nonland card discarded this way.
    ConniveN {
        what: Recipient,
        n: Num,
    },
    /// The source card, in exile, may be cast (madness, rebound, suspend).
    CastExiled(ExileCast),
    /// Remove a time counter from the suspended source card; as the last
    /// is removed, it may be cast without paying its mana cost.
    SuspendTick,
    /// Cascade from the source spell (CR 702.85a).
    Cascade,
    /// Discover N (CR 701.57): like cascade, mana value N or less; the card
    /// is cast free or put into the hand.
    Discover(Num),
    /// Exploit (CR 702.110): the controller may sacrifice a creature; if
    /// they do, the source's "when this exploits a creature" triggers.
    Exploit,
    /// Modular's dies trigger (CR 702.43a): the source's +1/+1 counters as
    /// it last existed, put on the recipient.
    MoveSourceCounters {
        to: Recipient,
    },
    /// Soulbond's pairing (CR 702.95a): the source and an unpaired
    /// creature its controller controls, chosen (or, with `triggering`,
    /// the creature that entered), become paired if both are unpaired
    /// creatures that player controls (702.95c); a "may".
    Soulbond {
        triggering: bool,
    },
    /// Cumulative upkeep (CR 702.24a): an age counter on the source, then
    /// sacrifice it unless its controller pays the cost once per age
    /// counter.
    CumulativeUpkeep(ManaCost),
    /// "Cumulative upkeep—Sacrifice a creature.", "Cumulative upkeep—
    /// Discard a card." (CR 702.24a): an age counter on the source, then
    /// sacrifice it unless its controller pays this cost once per age
    /// counter (its life, discarded cards and chosen permanents
    /// multiplied, as `Effect::UnlessPaysCost` pays them).
    CumulativeUpkeepCost(Box<Cost>),
    /// "Cumulative upkeep—An opponent gains 1 life." (CR 702.24a): a
    /// cumulative upkeep paid by doing these effects once for each age
    /// counter (always payable), or the permanent is sacrificed.
    CumulativeUpkeepDo(Vec<Effect>),
    /// Manifest (CR 701.34): the top card of the controller's library
    /// onto the battlefield face down as a 2/2 creature.
    Manifest,
    /// "Manifest the top two cards of your library." (CR 701.34c): one at
    /// a time, N times.
    ManifestTop(u8),
    /// "Until end of turn, you may play a card exiled with Raphael." (CR
    /// 607.2a, 601.3): this turn the controller may play one of the cards
    /// exiled with the source (`state::ONE_OF`); playing one ends the
    /// permission for the others.
    PlayOneExiledWith,
    /// "Choose a creature card exiled with Koh." (CR 607.2a): one of the
    /// face-up cards exiled with the source matching the filter, the
    /// controller's choice, becomes its last chosen card
    /// (`LinkedExile::chosen`); with none, nothing happens.
    ChooseLinked(ObjFilter),
    /// "They reveal their hand. You may exile a nonland card from their
    /// hand or the chosen creature until Cloak and Dagger leave the
    /// battlefield." (CR 610.3): `who` reveals their hand; the controller
    /// may exile one card from it matching `filter`, or the permanent
    /// `or` names, until the source leaves the battlefield (a hand card
    /// returns to its owner's hand).
    ExileHandOrTarget {
        who: Recipient,
        filter: Option<ObjFilter>,
        or: Recipient,
    },
    /// Cipher's trigger (CR 702.99a): a copy of the encoded card (the
    /// source, in exile) may be cast without paying its mana cost.
    CastCipherCopy,
    /// "Copy it. You may cast the copy [without paying its mana cost]."
    /// (CR 707.12): for each recipient card (one not on the battlefield or
    /// the stack), a copy is made in exile, and the controller may cast it
    /// as the effect finishes, for its mana cost or free; not cast, it
    /// ceases to exist. "If you do" sees whether one will be cast.
    /// `among` bounds how many of the copies may be cast ("up to three of
    /// the copies", "any number of spells with total mana value 6 or less
    /// from among the copies"). `times` copies are made of each card
    /// ("Copy that card X times", Infinite Diversity), each offered in
    /// turn.
    CastCopy {
        what: Recipient,
        free: bool,
        #[serde(default)]
        among: CopyAmong,
        #[serde(default = "Num::one")]
        times: Num,
    },
    /// Blight N (CR 701.68a): the controller puts N -1/-1 counters on a
    /// creature they control; without one, nothing happens and it isn't
    /// done (701.68b).
    Blight(u32),
    /// Collect evidence N (CR 701.59a): the controller exiles cards with
    /// total mana value N or greater from their graveyard (the engine picks
    /// them); with too little there, nothing is exiled and it isn't done
    /// (701.59b). `COLLECT_EVIDENCE_X`: "collect evidence X" (Incinerator
    /// of the Guilty), X chosen as it happens, at most the total mana value
    /// in the graveyard; X is then the resolution's X.
    CollectEvidence(u32),
    /// "Forage" (CR 701.61a): exile three cards from your graveyard or
    /// sacrifice a Food, as the controller chooses; "If you do" sees
    /// whether they could.
    Forage,
    /// "it becomes an Aura with enchant creature" (Lightform; CR 303.4):
    /// the source, on the battlefield, becomes its card's `aura_face`
    /// until it leaves.
    BecomeAura,
    /// Craft's effect (CR 702.167a): "Return this card transformed under
    /// its owner's control": the source's card, exiled by the cost, onto
    /// the battlefield with its back face up (CR 712.14).
    ReturnTransformed,
    /// Manifest dread (CR 701.62a): look at the top two cards of the
    /// controller's library, manifest one, and put the rest into their
    /// graveyard.
    ManifestDread,
    /// "Its controller manifests dread.", "the exiled card's owner
    /// manifests dread" (CR 701.62a): each recipient player manifests
    /// dread, the manifested creature under their control.
    /// "Manifest dread X times" (Valgavoth's Onslaught): `count` separate
    /// manifest dreads by the controller (CR 701.62), one after another;
    /// the manifested permanents are "those creatures" for the rest of the
    /// resolution (`ThisWayLog::group`, `Recipient::ThoseObjects`).
    ManifestDreadTimes {
        count: Num,
    },
    ManifestDreadBy {
        who: Recipient,
    },
    /// "You may behold a Dragon. If you do, ..." (CR 701.69a): behold as
    /// an effect, its controller choosing a matching permanent they
    /// control or revealing a matching card from their hand; with too
    /// few, nothing happens and "If you do" sees that.
    Behold(Box<Behold>),
    /// "If that opponent's speed is greater than each other player's
    /// speed, reduce that opponent's speed by 1. This effect can't reduce
    /// their speed below 1." (CR 702.179): each recipient player whose
    /// speed is greater than every other player's loses 1 speed, never
    /// below 1.
    ReduceSpeed {
        who: Recipient,
    },
    /// The gift has been given (CR 702.174): after a gift's effects, for
    /// "Whenever you give a gift".
    GaveGift,
    /// "Target creature gains '...' until end of turn": a registered
    /// ability granted until end of turn (layer 6).
    GrantAbility {
        ability: AbilityId,
        to: Recipient,
    },
    /// A modal triggered ability's modes ("When this creature enters,
    /// choose one —"), as its only effect: the mode is chosen as the
    /// ability is put on the stack (CR 700.2, 603.3c), and the ability's
    /// targets are the chosen mode's.
    Modes(Vec<Mode>),
    /// "Switch target creature's power and toughness until end of turn"
    /// (layer 7d).
    SwitchPt {
        to: Recipient,
    },
    /// "Target creature can't be the target of spells or abilities your
    /// opponents control this turn." (Vines of Vastwood): until end of
    /// turn, judged against this effect's controller (CR 611.2).
    CantBeTargeted {
        what: Recipient,
        ban: TargetBan,
    },
    /// "Target opponent chooses a creature they control. Destroy that
    /// creature.": each recipient player chooses a permanent they control
    /// matching the filter (not targeted, CR 608.2d); the chosen one is
    /// the created object for the rest of the resolution
    /// (`Recipient::CreatedObject`).
    PlayerChooses {
        who: Recipient,
        filter: ObjFilter,
    },
    /// Permanents chosen for each player and remembered for the rest of
    /// the resolution, not targeted (CR 608.2d): "Each player chooses an
    /// artifact, a creature, an enchantment, and a planeswalker from among
    /// the nonland permanents they control", "For each player, you choose
    /// a creature that player controls", "Choose up to one creature."
    /// What was chosen is `ThisWayLog::chosen`; the rest of what could
    /// have been, `ThisWayLog::unchosen` (`Recipient::Rest`, "Destroy the
    /// rest."; `StatusQuals::unchosen`, "all other creatures").
    ChooseFor(Box<ChooseFor>),
    /// "Choose two target creatures controlled by the same player. That
    /// player sacrifices one of them of their choice." (Incriminate,
    /// Cannibalize, Trial of Agony): targets `first` and `first + 1`; the
    /// controller of the first (`by_controller`) or the ability's
    /// controller picks one of them (CR 608.2d; only a still-legal one if
    /// the other isn't, CR 608.2b), which becomes target `first` for the
    /// rest of the resolution and the other target `first + 1` ("the
    /// other"); `act` is done to the picked one.
    PickTarget {
        first: u8,
        by_controller: bool,
        act: PickAct,
        wording: PickWording,
    },
    /// "Target instant or sorcery card in your graveyard gains flashback
    /// until end of turn. The flashback cost is equal to its mana cost."
    /// (CR 702.34a): its owner may cast it from the graveyard for its mana
    /// cost this turn, and it is exiled as it leaves the stack. The grant
    /// stays with the card only while it stays in the graveyard (CR
    /// 400.7).
    GrantFlashback {
        to: Recipient,
        /// "... gains harmonize until end of turn. Its harmonize cost is
        /// equal to its mana cost." (CR 702.180a) instead.
        harmonize: bool,
        /// "That card gains flashback {0} until end of turn" (Archmage's
        /// Newt): the flashback cost is {0}, not the mana cost.
        #[serde(default)]
        free: bool,
        /// "Target creature card in your graveyard gains embalm until end
        /// of turn. The embalm cost is equal to its mana cost." (CR
        /// 702.128a; Cursecloth Wrappings) instead: its owner may activate
        /// the pool's embalm ability (`CardPool::embalm_grant`) from the
        /// graveyard this turn.
        #[serde(default)]
        embalm: bool,
    },
    /// "Creature cards in your graveyard gain \"You may cast this card from
    /// your graveyard\" until end of turn." (Case of the Uneaten Feast):
    /// the controller's graveyard cards matching the filter as it resolves
    /// (CR 611.2c) may be cast from there this turn, for their costs, with
    /// their timing; they aren't exiled as they leave the stack. Like
    /// `GrantFlashback`, the grant ends if the card leaves the graveyard.
    GrantGraveyardCast(ObjFilter),
    /// "Each instant and sorcery card in your graveyard gains flashback
    /// until end of turn. The flashback cost is equal to its mana cost."
    /// (Past in Flames; CR 702.34a, 611.2c): `GrantFlashback` for each of
    /// the controller's graveyard cards matching the filter as it
    /// resolves.
    GrantFlashbackAll(ObjFilter),
    /// "Until end of turn, you may cast creature spells from your graveyard
    /// by foraging in addition to paying their other costs. If you cast a
    /// spell this way, that creature enters with a finality counter on
    /// it." (Osteomancer Adept), "you may cast spells from your graveyard
    /// this turn" (Forgotten Cellar): the controller may cast matching
    /// cards from their graveyard for the rest of the turn, cards put
    /// there later included (CR 601.3; `GameState::grave_turn_grants`).
    GraveCastTurn {
        cards: ObjFilter,
        rider: Box<GraveRider>,
    },
    /// "Until end of turn, you may look at the top card of your library any
    /// time, and you may play lands and cast spells from the top of your
    /// library." (The Belligerent, Gwenom): the controller has the
    /// permission `TopPlay` names for the rest of the turn
    /// (`GameState::top_grants`), as a `AbilityDef::PlayFromTop` would give
    /// it (CR 601.3, 305.1).
    TopPermission(Box<TopPlay>),
    /// "Until end of turn, you may activate loyalty abilities of Jace
    /// planeswalkers you control on any player's turn any time you could
    /// cast an instant." (Jace's Machinations; CR 606.3): the controller's
    /// matching planeswalkers' loyalty abilities, still once each turn, for
    /// the rest of the turn (`GameState::loyalty_any_time`).
    LoyaltyAnyTime(Box<ObjFilter>),
    /// "You may activate the loyalty abilities of planeswalkers you
    /// control twice this turn rather than only once." (Urza Assembles the
    /// Titans; CR 606.3): for the controller's matching planeswalkers, the
    /// rest of the turn (`GameState::loyalty_twice`).
    LoyaltyTwice(Box<ObjFilter>),
    /// "For each planeswalker you control, you may activate one of its
    /// loyalty abilities once this turn as though none of its loyalty
    /// abilities have been activated this turn." (The Chain Veil; CR
    /// 606.3): each planeswalker the controller controls as it resolves
    /// may activate one more loyalty ability this turn
    /// (`GameState::loyalty_again`).
    LoyaltyAgain,
    /// "gains all creature types until end of turn" (`all`), "loses all
    /// creature types until end of turn" (layer 4).
    CreatureTypes {
        to: Recipient,
        all: bool,
    },
    /// "it loses all land types" (layer 4, `Modification::NoLandTypes`),
    /// until end of turn or for an `Effect::Lasting`'s duration.
    LoseLandTypes {
        to: Recipient,
    },
    /// "It doesn't untap during its controller's next untap step".
    /// "Target player skips their next draw step", "Target opponent skips
    /// their next combat phase" (CR 500.11), `this_turn`: "... skips their
    /// next combat phase this turn" (only a combat phase of this turn).
    SkipNext {
        who: Recipient,
        what: SkipWhat,
    },
    SkipNextUntap {
        to: Recipient,
    },
    /// "Take an extra turn after this one", "Target player takes two extra
    /// turns after this one" (CR 500.7): each recipient player takes `n`
    /// extra turns directly after this one, the most recently created
    /// first.
    ExtraTurns {
        who: Recipient,
        /// "Take an extra turn after this one for each coin that comes up
        /// heads." (Ral Zarek): a count, judged as it resolves.
        n: Num,
        /// "During that turn, power-up abilities can't be activated."
        /// (Kang the Conqueror).
        #[serde(default)]
        no_powerup: bool,
    },
    /// "After this phase, there is an additional combat phase", "After
    /// this main phase, there is an additional combat phase followed by an
    /// additional main phase", "there are two additional combat phases"
    /// (CR 500.8): `combats` combat phases, then a main phase if `main`,
    /// added directly after the current phase, before phases added
    /// earlier.
    AdditionalPhases {
        combats: u8,
        main: bool,
    },
    /// "There is an additional end step after this step." (CR 500.10),
    /// "you get that many additional upkeep steps after this phase",
    /// "there is an additional beginning phase after this phase" (CR
    /// 500.8): `n` more of `step` directly after the current step, or
    /// (`after_phase`) after the current phase, the most recently added
    /// first. After a phase, `Upkeep` is a beginning phase whose untap and
    /// draw steps are skipped, `Untap` a whole beginning phase.
    ExtraSteps {
        step: crate::turn::Step,
        n: Num,
        after_phase: bool,
    },
    /// "Only land creatures can attack during that combat phase." (Bumi,
    /// Unleashed, CR 508.1c): in the next additional combat phase to
    /// begin, only creatures matching the filter can attack.
    AddedCombatAttackers(ObjFilter),
    /// "That creature can't be regenerated this turn" (CR 701.15): no
    /// regeneration shield replaces its destruction this turn.
    CantBeRegenerated {
        to: Recipient,
    },
    /// "The damage can't be prevented." (Pinpoint Avalanche, CR 615.12):
    /// no damage this resolution deals is prevented. Read before the
    /// spell's effects happen, wherever it is written among them.
    DamageUnpreventable,
    /// "Excess damage is dealt to that creature's controller instead."
    /// (Pigment Storm, CR 120.4a): read before the spell's effects
    /// happen; its damage to a creature beyond lethal goes to that
    /// creature's controller.
    ExcessToController,
    /// "This creature assigns no combat damage this turn" (CR 510.1a):
    /// it assigns none in this turn's combat damage steps.
    AssignsNoCombatDamage {
        to: Recipient,
    },
    /// "Target creature blocks this creature this turn if able" (CR
    /// 509.1c): a blocking requirement on `blocker` for one attacker.
    BlocksIfAble {
        blocker: Recipient,
        attacker: Recipient,
    },
    /// "Target creature can't block this creature this turn" (CR 509.1b):
    /// a blocking restriction on `blocker` for one attacker.
    CantBlockThis {
        blocker: Recipient,
        attacker: Recipient,
    },
    /// "You may put a land card from your hand onto the battlefield": the
    /// controller chooses a matching card from their hand (or none).
    PutFromHand {
        filter: ObjFilter,
        tapped: bool,
    },
    /// "If a creature card was exiled this way, [these]" (CR 608.2c).
    IfThisWay {
        cond: ThisWayCond,
        then: Vec<Effect>,
    },
    /// "If excess damage was dealt this way, [these]" (CR 120.4a): the
    /// resolution has dealt damage beyond lethal so far.
    IfExcessDamage(Vec<Effect>),
    /// "If that creature's power is 2 or less or if you control another
    /// Lizard, [these]", "If you do or if you control another Dinosaur":
    /// any of the checks holds as the effect resolves (CR 608.2c). Sets the
    /// resolution's `did`, for an "Otherwise" after it.
    IfAny {
        conds: Vec<EffectCond>,
        then: Vec<Effect>,
    },
    /// "you may tap two other untapped creatures you control", "return up
    /// to two lands you control to their owner's hand": the controller
    /// chooses `count` objects matching `filter` (up to `count` with
    /// `up_to`) and `act`s on each. Without `up_to` it happens only if
    /// they can choose all of them (CR 101.3 doesn't let a partial cost
    /// count as done); "If you do" then sees whether it happened.
    ChooseAct {
        act: ChooseAct,
        filter: ObjFilter,
        count: Num,
        up_to: bool,
    },
    /// "sacrifice an artifact or discard a card", "create a Food token or
    /// a Treasure token", "gains your choice of lifelink or indestructible":
    /// the controller chooses one of these it can do (CR 608.2d); with
    /// none possible nothing happens and "If you do" sees that.
    OneOf(Vec<Effect>),
    /// "Then that player discards two cards unless they discard a land
    /// card": the player discards one card matching `filter` or else
    /// `count` cards (CR 608.2d: they choose as it resolves).
    DiscardUnless {
        who: Recipient,
        count: Num,
        filter: ObjFilter,
    },
    /// "Discard your hand", "discards all Trap cards": every card in the
    /// player's hand, or every one matching `filter`.
    DiscardAll {
        who: Recipient,
        filter: Option<ObjFilter>,
        /// "That player discards a card with that name." (Brain Pry): one
        /// matching card, the player's hand revealed; "If they can't"
        /// (`Effect::ForEachCouldnt`) counts the players with none.
        #[serde(default)]
        one: bool,
    },
    /// Ninjutsu's effect (CR 702.49a, c): the source card, if still in its
    /// owner's hand, onto the battlefield tapped and attacking the player or
    /// planeswalker the returned creature was attacking.
    EnterAttacking,
    /// Mobilize's tokens (CR 702.181a): the tokens the resolution just
    /// created are attacking ("create two tapped and attacking ...
    /// tokens", CR 508.4: never declared as attackers), what the source
    /// is attacking, or else an opponent.
    CreatedAttack,
    /// "create a ... token that's blocking that creature" (Brimaz, CR
    /// 509.1, 506.3): the tokens the resolution just created block the
    /// attacking creature `what` (never declared as blockers, so no
    /// "blocks" trigger); it becomes blocked.
    CreatedBlock {
        what: Recipient,
    },
    /// "put a creature card from your hand onto the battlefield blocking
    /// that creature" (Aetherplasm): `CreatedBlock` for the permanent the
    /// effect just put onto the battlefield (`created`).
    EnteredBlock {
        what: Recipient,
    },
    /// "for each opponent, create a tapped token that's a copy of ...
    /// attacking that opponent" (Mardu Siegebreaker; CR 508.4): the tokens
    /// the effect before it created enter attacking the opponent (the game
    /// has one), whatever the source attacks.
    CreatedAttackOpponent,
    /// "... onto the battlefield tapped and attacking" (CR 508.4): the
    /// permanent the resolution just put onto the battlefield (from a hand
    /// or a graveyard) is attacking what the source is attacking, or else
    /// an opponent.
    EnteredAttack,
    /// Saddle's effect (CR 702.171a): the source becomes saddled until end
    /// of turn.
    BecomeSaddled,
}

impl Effect {
    /// Whether applying this effect may ask its controller (or another
    /// player) a question in the middle of resolution.
    /// Whether this effect adds mana (CR 106.4), in either branch of an
    /// "instead" ("Add {C}. If you control an Urza's Mine and an Urza's
    /// Power-Plant, add {C}{C} instead.").
    pub fn adds_mana(&self) -> bool {
        match self {
            Effect::AddMana(_)
            | Effect::AddManaOneOf(_)
            | Effect::AddManaTimes { .. }
            | Effect::AddManaTwoColors(_)
            | Effect::AddManaCombination { .. }
            | Effect::AddManaLandCould { .. }
            | Effect::AddManaProduced
            | Effect::AddManaExiledColors
            | Effect::AddManaEachExiledColor
            | Effect::AddManaColorsAmong(_)
            | Effect::AddManaColorAmong { .. }
            | Effect::AddManaSourceColor
            | Effect::DoublePool
            | Effect::AddManaOneOfTimes { .. }
            | Effect::AddManaCommander { .. } => true,
            Effect::Instead { base, alt, .. } => base.iter().chain(alt).any(Effect::adds_mana),
            Effect::SpendOnly { effects, .. } | Effect::SpendRider { effects, .. } => {
                effects.iter().any(Effect::adds_mana)
            }
            _ => false,
        }
    }

    /// Whether this effect acts on or through `Recipient::Granter` (or
    /// its controller).
    pub fn names_granter(&self) -> bool {
        let g = Recipient::Granter;
        match self {
            Effect::DamageFrom { source, to, .. } => *source == g || *to == g,
            Effect::DealDamage { to, .. }
            | Effect::Destroy { to }
            | Effect::AddCounters { to, .. }
            | Effect::RemoveCounters { to, .. } => *to == g,
            Effect::ReturnToHand { what } | Effect::Sacrifice { what } => *what == g,
            Effect::SacrificeBy { who, what } => {
                *what == g && matches!(who, Recipient::GranterController)
            }
            Effect::DrawCards { who, .. } => *who == Recipient::GranterController,
            Effect::ChooseAct { filter, .. } => filter.not_granter,
            _ => false,
        }
    }

    /// Whether this effect names the objects of its batched trigger's
    /// batch (`Recipient::BatchKept`): the trigger then keeps them.
    pub fn names_batch(&self) -> bool {
        let b = Recipient::BatchKept;
        match self {
            // "Whenever you discard one or more cards, exile them from your
            // graveyard." (Toluz, Clever Conductor).
            Effect::ReturnToBattlefield { what, .. }
            | Effect::Exile { what }
            | Effect::ExileLinked { what, .. } => *what == b,
            Effect::ChooseAct {
                act: ChooseAct::FromBatch,
                ..
            } => true,
            _ => false,
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per effect that asks
    pub const fn asks(&self) -> bool {
        // "look at the top nine cards ..., exile two of them face down"
        // (Black Cat, Cunning Thief): the player chooses.
        if let Effect::ExilePlayable { dig, .. } = self
            && *dig > 0
        {
            return true;
        }
        matches!(
            self,
            Effect::YouMay(_)
                | Effect::RevealFaceDown { .. }
                // "If that creature would die this turn, exile it instead"
                // (Obliterating Bolt) may meet another replacement effect
                // as soon as it exists (CR 616.1; Rest in Peace).
                // Some also ask for a source or a permanent of the
                // controller's choice (CR 609.7a).
                | Effect::CreateReplacement(_)
                | Effect::PlayerMay { .. }
                | Effect::PlayerDoes { .. }
                | Effect::AnyPlayerMay { .. }
                | Effect::ForEachCouldnt(_)
                | Effect::Repeat { .. }
                | Effect::RepeatProcessWhile(_)
                | Effect::RepeatEach { .. }
                | Effect::EachPutsFromGraveyard { .. }
                | Effect::IfKicked(_)
                | Effect::IfYouDo(_)
                | Effect::IfYouDoOr(..)
                | Effect::Otherwise(_)
                | Effect::IfCondition(..)
                | Effect::IfTarget { .. }
                | Effect::IfAny { .. }
                | Effect::IfCard { .. }
                // "Choose one of them."
                | Effect::ExilePlayable { choose: true, .. }
                // Orcish Librarian orders the rest; Deadbridge Chant's
                // card may enter the battlefield; Fiery Gambit asks
                // whether to flip again.
                | Effect::LookExileRandom { .. }
                | Effect::FlipUntilLoseOrStop { .. }
                | Effect::ReorderGraveyard
                | Effect::SearchRandomOfDifferent { .. }
                | Effect::RevealRandomLandOrCast { .. }
                | Effect::RandomGraveyardCard
                // A card put onto the battlefield is not known until it
                // resolves: it can meet its namesake or a replacement.
                | Effect::PutCard {
                    to: CardDest::Battlefield { .. },
                    ..
                }
                | Effect::Instead { .. }
                | Effect::UnlessPays { .. }
                | Effect::WithX { .. }
                | Effect::UnlessPaysCost { .. }
                | Effect::UnlessSacrifices { .. }
                | Effect::MayOr { .. }
                | Effect::UnlessYou { .. }
                | Effect::Scry { .. }
                | Effect::Fateseal { .. }
                | Effect::RedistributeLife
                | Effect::Surveil { .. }
                | Effect::RemoveCounterChosen { .. }
                | Effect::AddCounterChosen { .. }
                | Effect::AddOrRemoveEachKind { .. }
                // "Remove X counters from target permanent": each kind
                // chosen (Thornmantle Striker).
                | Effect::RemoveCounters {
                    kind: CounterKind::Any,
                    ..
                }
                // "put your choice of a reach counter, ..." (Invoke the
                // Ancients).
                | Effect::ChosenCounterKind { .. }
                // "Remove two time counters from target permanent or
                // suspended card": the last one off lets its owner cast it
                // (CR 702.62a).
                | Effect::RemoveCounters {
                    kind: CounterKind::Time,
                    ..
                }
                | Effect::CopySpell
                | Effect::CopySpells { .. }
                | Effect::CopyForEachTarget { .. }
                | Effect::ChangeTarget { .. }
                | Effect::ChangeTargetToThis { .. }
                | Effect::ChangeTargetTo { .. }
                | Effect::NewTargets { .. }
                | Effect::Discard { .. }
                | Effect::DiscardAllButOne(_)
                | Effect::HandToLibrary { .. }
                | Effect::ShuffleIntoLibrary { .. }
                | Effect::CounterUnlessPays { .. }
                | Effect::Search { .. }
                | Effect::AddMana(_)
                | Effect::AddManaOneOf(_)
                | Effect::AddManaExiledColors
                | Effect::AddManaColorAmong { .. }
                | Effect::AddManaSourceColor
                | Effect::AddManaTimes { .. }
                | Effect::AddManaTwoColors(_)
                | Effect::AddManaCombination { .. }
                | Effect::AddManaOneOfTimes { .. }
                | Effect::AddManaLandCould { .. }
                | Effect::KeepMana(_)
                | Effect::SpendOnly { .. }
                | Effect::SpendRider { .. }
                | Effect::SacrificeChosen { .. }
                | Effect::ReturnChosen { .. }
                | Effect::ExileChosen { .. }
                | Effect::PlayerChooses { .. }
                | Effect::ChooseFor(_)
                | Effect::PickTarget { .. }
                | Effect::AddCountersOneOf { .. }
                | Effect::CountersEachColor { .. }
                | Effect::AddCountersCapped { .. }
                // "Move any number of +1/+1 counters": how many is asked as
                // it resolves (Bioshift; it panicked outside a "you may").
                | Effect::MoveCounters {
                    count: Some(MOVE_ANY_NUMBER),
                    ..
                }
                // "Move a counter from target creature onto a second
                // target creature": which kind is asked (Leech Bonder).
                | Effect::MoveCounters {
                    kind: None,
                    count: Some(_),
                    ..
                }
                | Effect::ExileFromHand { .. }
                | Effect::ExileFromGraveyardOrHand { .. }
                // "You may exile a nonland card from their hand or the
                // chosen creature" (Cloak and Dagger, Entwined).
                | Effect::ExileHandOrTarget { .. }
                | Effect::DrawDiscardDrawn { .. }
                | Effect::DiscardRandom { .. }
                | Effect::DiscardChosen { .. }
                | Effect::Explore { .. }
                | Effect::Endure { .. }
                | Effect::PutFromHand { .. }
                | Effect::Dig { .. }
                | Effect::DigSplit { .. }
                | Effect::Piles { .. }
                | Effect::ManifestDread
                | Effect::ManifestDreadTimes { .. }
                | Effect::ManifestDreadBy { .. }
                | Effect::Door { .. }
                | Effect::Champion(_)
                | Effect::Blight(_)
                | Effect::BlightBy { .. }
                | Effect::Connive { .. }
                | Effect::ConniveN { .. }
                | Effect::CastExiled(_)
                | Effect::CastCipherCopy
                | Effect::CastCopy { .. }
                | Effect::SuspendTick
                | Effect::Cascade
                | Effect::Ripple
                | Effect::Counter {
                    dest: CounteredTo::LibraryTopOrBottom,
                    ..
                }
                | Effect::PutInLibrary {
                    place:
                        LibraryPlace::TopOrBottom
                        | LibraryPlace::FromTopOrBottom(_)
                        | LibraryPlace::ChosenTopOrBottom,
                    ..
                }
                | Effect::Discover(_)
                | Effect::Exploit
                | Effect::CumulativeUpkeep(_)
                | Effect::CumulativeUpkeepCost(_)
                | Effect::CumulativeUpkeepDo(_)
                | Effect::Soulbond { .. }
                | Effect::TapOrUntap { .. }
                | Effect::OfChoice { .. }
                | Effect::ProtectionOfControllersChoice { .. }
                | Effect::ProtectionFromTypeOfChoice { .. }
                | Effect::Choose(_)
                | Effect::ChooseKept(_)
                | Effect::FromOutside { .. }
                | Effect::WishCard { .. }
                | Effect::IfThisWay { .. }
                | Effect::IfExcessDamage(_)
                | Effect::FixAmount { .. }
                | Effect::ChooseAct { .. }
                | Effect::ChooseExiledPlay { .. }
                | Effect::Forage
                | Effect::OneOf(_)
                | Effect::DiscardUnless { .. }
                | Effect::Vote { .. }
                | Effect::VoteReturn { .. }
                // Each clashing player puts their card on the top or
                // bottom (CR 701.23a).
                | Effect::Clash { .. }
                // A Ring-bearer, a dungeon, or a room to choose.
                | Effect::RingTempts
                | Effect::Venture { .. }
                | Effect::PunishEach { .. }
                | Effect::DrawCastOne { .. }
                | Effect::CastAmong { .. }
                | Effect::CastFree { .. }
                | Effect::Hideaway { .. }
                | Effect::RevealPutCreature { .. }
                // Which creature (tied for least toughness, or token) and
                // whether to take the counters.
                | Effect::Bolster(_)
                | Effect::Populate
                | Effect::Fabricate { .. }
                // The card to discard (CR 701.70a).
                | Effect::Recruit { .. }
                // What enters is not known until it resolves.
                | Effect::GraveyardToBattlefield { .. }
                | Effect::CloakTop { .. }
                | Effect::Cloak { .. }
                | Effect::ExilePile { .. }
                | Effect::ManifestOneOfTopTwo
                | Effect::ReturnFaceDownTurnUp { .. }
                | Effect::ReturnFaceDown { .. }
                | Effect::FlickerWith { .. }
                | Effect::CastParadigmCopy
                | Effect::EpicCopy
        )
    }
}

/// One row of a die roll's results table (CR 706.3a): "1—9 | ...",
/// "20+ | ..." (`hi` is `u8::MAX`).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct DieRow {
    pub lo: u8,
    pub hi: u8,
    pub effects: Vec<Effect>,
}

/// What an `Effect::Instead` checks as it resolves.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum EffectCond {
    /// "If this spell was kicked" (CR 702.33c).
    Kicked,
    /// The pool's `n`th static condition, judged for the controller.
    Static(u16),
    /// "If it's a Human": the `n`th target, or as it last existed if it
    /// has left (CR 608.2h).
    Target { n: u8, filter: Box<ObjFilter> },
    /// "If the sacrificed creature was legendary": what the spell or
    /// ability did, or paid, this way.
    ThisWay(ThisWayCond),
    /// "If you do": the optional action before happened (the
    /// resolution's `did`, CR 608.2c); only in `Effect::IfAny`.
    Did,
}

/// What a resolving spell or ability did to objects "this way" (CR
/// 608.2c): each kind is a zone change the resolution, or the costs paid
/// for it (CR 601.2h, 602.2b), made.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ThisWay {
    /// Put into exile.
    Exiled,
    /// Sacrificed (CR 701.21): left the battlefield. Within one
    /// resolution only the effect that says so moves permanents off it.
    Sacrificed,
    /// Destroyed (CR 701.7): likewise.
    Destroyed,
    /// Discarded (CR 701.9): from a hand.
    Discarded,
    /// Milled (CR 701.13): from a library to a graveyard.
    Milled,
    /// Put into a hand ("returned this way", "If you put an artifact card
    /// into your hand this way").
    PutInHand,
    /// Tapped to pay a cost ("the tapped creature's power", station's,
    /// CR 702.184a): recorded where it stays, on the battlefield.
    Tapped,
    /// Put into a library from another zone ("shuffle the cards from your
    /// hand into your library, then draw that many cards").
    Shuffled,
    /// Revealed from the top of a library without moving (parley, "For
    /// each nonland card revealed this way"): the resolution's revealed
    /// cards, not a zone change, so only a count reads it.
    Revealed,
    /// Put into a graveyard from anywhere else ("for each card put into
    /// your graveyard this way", Intrude on the Mind's pile).
    PutInGraveyard,
    /// Dealt damage ("If a Dragon is dealt damage this way"): a permanent
    /// in `ThisWayLog::damaged`, not a zone change; in a condition only.
    Damaged,
    /// A player dealt damage ("If a player is dealt damage this way"):
    /// `ThisWayLog::damaged_players`; in a condition only, no filter.
    DamagedPlayer,
    /// Put onto the battlefield from another zone ("If you put a Cave onto
    /// the battlefield this way", Spelunking).
    PutOntoBattlefield,
    /// The controller searched their library ("If you search your library
    /// this way", CR 701.19): `ThisWayLog::searched`, not a zone change;
    /// in a condition only, no filter.
    Searched,
    /// Dealt excess damage (CR 120.4a: "When excess damage is dealt to the
    /// creature an opponent controls this way", Rhino's Rampage): a
    /// permanent in `ThisWayLog::excess_to`; in a condition only.
    ExcessDamaged,
    /// A spell or ability countered (CR 701.6: it left the stack): "If
    /// that spell is countered this way" (Fold into Aether);
    /// `ThisWayLog::countered`, not a zone change; in a condition only, no
    /// filter.
    Countered,
    /// Drawn (CR 121.1): from a library to a hand ("You lose life equal
    /// to the number of cards drawn this way", Rise of the Deathbringer).
    Drawn,
    /// Left on top of the library by a scry or surveil ("for each card you
    /// put on top of your library", Starving Revenant, CR 701.22a,
    /// 701.25a): recorded where it stays, in the library.
    PutOnTop,
    /// Became attached to a permanent (CR 701.3: "When one or more
    /// Equipment become attached to that creature this way", Thorin,
    /// Mountain-king): an Aura or Equipment in `ThisWayLog::attached`, not
    /// a zone change; in a condition only.
    Attached,
}

/// "If a creature card was exiled this way", "If you discarded a card this
/// way", "If the discarded card wasn't a land card": some object the
/// resolution moved `verb`'s way matches `filter` (judged as it last
/// existed, CR 608.2h), or with `negated` some such object doesn't; with
/// `by_you`, only cards the controller owned.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent parts of the check
pub struct ThisWayCond {
    pub verb: ThisWay,
    pub filter: Option<Box<ObjFilter>>,
    pub negated: bool,
    pub by_you: bool,
    /// "If you exiled four or more cards this way" (Portent of Calamity):
    /// at least this many objects so (0 or 1: any).
    #[serde(default)]
    pub at_least: u8,
    /// "If two cards that share a card type were milled this way" (The
    /// Tale of Tamiyo): two of the objects moved so share a card type
    /// (CR 205.2a), judged as they are where they went.
    #[serde(default)]
    pub shared_type: bool,
    /// "If two nonland cards that share a color were milled this way"
    /// (Sphinx's Tutelage): two of the objects moved so, each matching
    /// `filter`, share a color, judged as they are where they went.
    #[serde(default)]
    pub shared_color: bool,
}

/// What `Effect::SkipNext` skips (CR 500.11).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum SkipWhat {
    /// "their next draw step".
    DrawStep,
    /// "their next combat phase".
    CombatPhase,
    /// "their next combat phase this turn".
    CombatPhaseThisTurn,
    /// "Creatures don't untap during target player's next untap step."
    /// (Blinding Beam): no creature untaps in that player's next untap
    /// step, whoever controls it.
    CreatureUntap,
    /// "Creatures target player controls don't untap during that player's
    /// next untap step." (Misstep): the same rule as `CreatureUntap` (CR
    /// 502.3: only the active player's permanents untap), worded by the
    /// player's creatures.
    ControlledCreatureUntap,
    /// "Each opponent skips their next untap step." (CR 500.11): the
    /// whole step doesn't happen, so nothing untaps.
    UntapStep,
    /// "You skip your next turn.", "Target opponent skips their next X
    /// turns" (CR 500.11): the player's next turns, extra or not, don't
    /// happen; the turn order goes on as if each had.
    Turns(Num),
}

/// `Effect::MoveCounters::count` for "move any number of +1/+1 counters":
/// the controller chooses how many as it resolves.
pub const MOVE_ANY_NUMBER: u32 = u32::MAX;
/// `ReturnToBattlefield::counters` count for "return it to the battlefield
/// with one fewer revival counter on it" (Nine-Lives Familiar): one less
/// than the source had of that kind as it last existed on the battlefield
/// (none if it had one).
pub const RETURN_ONE_FEWER: u32 = u32::MAX;
/// `ReturnToBattlefield::counters` count for "return target ... card to
/// the battlefield with X additional +1/+1 counters on it" (Abuelo's
/// Awakening): the resolution's X.
pub const RETURN_X: u32 = u32::MAX - 1;
/// `MoveCounters::count` for "move X +1/+1 counters" (Tester of the
/// Tangential): the resolution's X.
pub const MOVE_X: u32 = u32::MAX - 1;

/// `Effect::IfTarget::n` for a check of the triggering object rather than
/// a target ("If that land is a Mountain, add {R}."), judged as it is or
/// as it last existed (CR 608.2h).
pub const IF_TRIGGER_OBJ: u8 = 254;

/// `Effect::ChooseFor`: what is chosen, for whom, and by whom.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct ChooseFor {
    /// The players whose permanents are chosen among ("each player", "each
    /// opponent", "that player"), in turn order from the active player
    /// (as Divine Reckoning's ruling has it: each knows the choices made
    /// before theirs); `None`: one choice among every permanent, by the
    /// controller ("Choose up to one creature.").
    pub who: Option<Recipient>,
    /// "you choose": the controller chooses for each player; otherwise
    /// each player chooses among their own.
    pub by_you: bool,
    /// `count` permanents matching each filter, distinct within a slot;
    /// one permanent may fill several slots (Cataclysmic Gearhulk's
    /// ruling: "an artifact creature may be chosen as the artifact, the
    /// creature, or both").
    pub slots: Vec<ChooseSlot>,
    /// "from among the nonland permanents they control": the permanents
    /// chosen among and of which the unchosen are "the rest"; `None`:
    /// those matching a slot's filter.
    pub among: Option<ObjFilter>,
    /// "up to two creatures": the chooser may choose fewer.
    pub up_to: bool,
    /// "any number of creatures they control with total power 4 or less"
    /// (Destined Confrontation): the powers of what each chooser chooses
    /// add up to at most this (a negative power subtracts, per its
    /// ruling).
    #[serde(default)]
    pub total_power: Option<i32>,
    /// "Starting with you, each player chooses up to one permanent ...
    /// from among permanents your opponents control" (The Legend of
    /// Yangchen): the players in turn order from the controller, each
    /// choosing among every permanent on the battlefield that matches,
    /// the filters judged for the controller ("your opponents").
    #[serde(default)]
    pub starting_with_you: bool,
}

/// One kind of permanent `Effect::ChooseFor` chooses.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct ChooseSlot {
    pub filter: ObjFilter,
    pub count: u8,
}

/// What `Effect::ChooseAct` does to each object its controller chooses.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ChooseAct {
    /// "you may choose a creature card from among them" in a batched
    /// "one or more ..." trigger (Kaya, Spirits' Justice): a card of the
    /// batch (`Recipient::BatchKept`), still where it was put, matching
    /// the filter as printed; it is then "it" (`CreatedObject`). Nothing
    /// else happens to it.
    FromBatch,
    /// "tap another untapped Citizen you control" (permanents you control).
    Tap,
    /// "remove a counter from a creature you control", "remove a +1/+1
    /// counter from each of two creatures you control", "remove a lore
    /// counter from each of any number of Sagas you control": one counter
    /// of the kind (`CounterKind::Any`: of a kind the controller chooses)
    /// from each chosen permanent (anyone's unless the filter names a
    /// controller) that has one. Each counter removed adds one to the
    /// resolution's X, "the number of lore counters removed this way".
    RemoveCounter(CounterKind),
    /// "sacrifice a creature" (permanents you control).
    Sacrifice,
    /// "untap up to two lands" (tapped permanents; anyone's unless the
    /// filter names a controller).
    Untap,
    /// "return up to two lands you control to their owner's hand".
    Bounce,
    /// "discard a creature card" (cards in your hand).
    Discard,
    /// "exile two creature cards from your graveyard".
    ExileFromGraveyard,
    /// "exile a card from a graveyard": a card in any graveyard, not
    /// targeted (Lazav, Familiar Stranger).
    ExileFromAnyGraveyard,
    /// "exile an artifact or creature card from your hand" (Nexus of
    /// Becoming).
    ExileFromHand,
    /// "exile the top creature card of your graveyard" (CR 404.2: the
    /// most recent matching cards; nothing is chosen).
    ExileTopOfGraveyard,
    /// "exile this spell and four cards named Dragon's Approach from your
    /// graveyard": the cards from your graveyard, then the resolving spell
    /// itself, only if all of the cards can be.
    ExileWithThisSpell,
    /// "exile a land you control" (permanents you control). On a card
    /// whose leaves-the-battlefield ability returns "the exiled card", what
    /// it exiles is linked to it (CR 607.2a; Wormfang Newt).
    Exile,
    /// "exile any number of other nontoken creatures you control until it
    /// leaves the battlefield" (Lumbering Battlement; CR 610.3): the chosen
    /// permanents are exiled linked to the source, returning when it
    /// leaves; with the source already gone, nothing is exiled (CR 610.3a).
    /// `it`: the wording "until it leaves", else "until this creature
    /// leaves".
    ExileUntil { it: bool },
    /// "return a creature card from your graveyard to your hand".
    ReturnFromGraveyard,
    /// "return a Zombie card at random from your graveyard to your hand":
    /// the cards are picked at random, not by the controller.
    ReturnRandomFromGraveyard,
    /// "return two creature cards at random from your graveyard to the
    /// battlefield" (Moldgraf Monstrosity): picked at random, each
    /// entering under its owner's control.
    RandomGraveyardToBattlefield,
    /// "return a nonland card of an opponent's choice from your graveyard
    /// to your hand" (Tasigur, the Golden Fang): the controller's
    /// graveyard, an opponent choosing (CR 608.2d; the next opponent in
    /// turn order, the only one with two players).
    ReturnFromGraveyardOpponentChooses,
    /// "exile a card at random from your graveyard" (Tersa Lightshatter):
    /// picked at random; the card exiled is "that card" after it.
    ExileRandomFromGraveyard,
    /// "put a permanent card from among the milled cards into your hand":
    /// cards this resolution milled, still in the graveyard.
    MilledToHand,
    /// "put a creature card from among them onto the battlefield": cards
    /// this resolution milled, still in the graveyard, onto the
    /// battlefield under their owner's control.
    MilledToBattlefield,
    /// "put a creature or land card from among the milled cards on top of
    /// your library": cards this resolution milled, still in the
    /// graveyard, onto the top of their owner's library.
    MilledToTop,
    /// "Put up to one land card discarded this way onto the battlefield
    /// tapped under your control.": cards this resolution discarded, still
    /// in a graveyard, onto the battlefield tapped under the controller's
    /// control (CR 110.2a).
    DiscardedToBattlefield,
    /// "If the discarded card was an artifact card, exile it from your
    /// graveyard." (Leonardo da Vinci): the card this resolution
    /// discarded, still in a graveyard, into exile (the new object is the
    /// effect's `created`, for "a copy of it").
    DiscardedToExile,
    /// "return a land card from your graveyard to the battlefield
    /// [tapped]" (cards in your graveyard); with `counter`, "... with a
    /// finality counter on it" (one such counter, CR 122.6).
    GraveyardToBattlefield {
        tapped: bool,
        #[serde(default)]
        counter: Option<CounterKind>,
        /// "up to two creature cards with total mana value 4 or less"
        /// (Lively Dirge): the chosen cards' printed mana values add up to
        /// at most this.
        #[serde(default)]
        total_mv: Option<u8>,
    },
    /// "put a creature card from a graveyard onto the battlefield under
    /// your control" (Victor, Valgavoth's Seneschal): a card in any
    /// graveyard, not targeted.
    AnyGraveyardToBattlefield,
    /// "you may put a land card from a graveyard onto the battlefield
    /// tapped under your control" (Soul of Windgrace): as
    /// `AnyGraveyardToBattlefield`, the card entering tapped.
    AnyGraveyardToBattlefieldTapped,
    /// "put any number of creature cards from your hand onto the
    /// battlefield", "put a land card from your hand or graveyard onto the
    /// battlefield" (`graveyard`: cards in your graveyard too), "... with
    /// a finality counter on it" (`counter`). Each chosen card enters
    /// under your control.
    HandToBattlefield {
        tapped: bool,
        graveyard: bool,
        counter: Option<CounterKind>,
    },
    /// "return a creature card put into your graveyard this way to the
    /// battlefield under your control" (`any`: "put into a graveyard this
    /// way"): cards this resolution put into a graveyard (CR 608.2c),
    /// still there, onto the battlefield under the controller's control.
    ThisWayToBattlefield { any: bool },
    /// "You may put a creature card exiled this way onto the battlefield"
    /// (Anzrag's Rampage): cards this resolution exiled (CR 608.2c), still
    /// in exile, onto the battlefield under the controller's control.
    ExiledThisWayToBattlefield,
    /// "you may put one of those cards with mana value 4 or less onto
    /// the battlefield instead of putting it into your hand" (Back for
    /// Seconds): cards this resolution put into a hand, still there, onto
    /// the battlefield under the controller's control.
    ThisWayHandToBattlefield,
    /// "you may attach one of them to a Samurai you control" (Gilgamesh,
    /// Master-at-Arms): one of the permanents this resolution (or the
    /// resolution a reflexive ability follows) put onto the battlefield,
    /// attached to a permanent of the group (filter id) chosen as it
    /// happens (CR 701.3).
    AttachThisWayTo(u16),
    /// "you may attach an Equipment you control to it" (permanents you
    /// control): attached to the `n`th target (CR 701.3).
    AttachToTarget(u8),
    /// "Then you may attach an Equipment you control to him" (Winter
    /// Soldier): attached to what the resolution last created or moved
    /// (`Recipient::CreatedObject`), if it is on the battlefield.
    AttachToCreated,
    /// "Destroy up to one Equipment attached to that creature" (Light of
    /// Judgment): permanents of any controller unless the filter names
    /// one, not targeted (CR 701.7).
    Destroy,
    /// "put a card from your hand on the bottom of your library" (cards in
    /// your hand).
    HandToBottom,
    /// "put an instant, sorcery, or battle card from your graveyard on top
    /// of your library" (cards in your graveyard).
    GraveyardToTop,
    /// "put an instant or sorcery card from your graveyard on the bottom
    /// of your library" (Ardent Dustspeaker; cards in your graveyard).
    GraveyardToBottom,
    /// "You shuffle up to four cards from your graveyard into your
    /// library." (Stream of Thought): the cards chosen, then that library
    /// shuffled (CR 701.24).
    GraveyardShuffle,
    /// "put a creature you control on top of its owner's library"
    /// (Nulltread Gargantuan): a permanent, not targeted.
    PermanentToTop,
    /// Enlist (CR 702.154a): tap a nonattacking creature you control that
    /// could pay a {T} cost (CR 302.6); the source gets +X/+0 until end of
    /// turn, X that creature's power.
    Enlist,
    /// "put a card an opponent owns from exile into that player's
    /// graveyard" (a processor, CR 400.3: to its owner's graveyard): cards
    /// in exile whose owner the filter's `who` names.
    ExileToGraveyard,
    /// "you may put a face-up exiled card they own into their graveyard"
    /// (Binding Negotiation): as `ExileToGraveyard`, only cards exiled
    /// face up (CR 406.3).
    ExileFaceUpToGraveyard,
    /// "Reveal any number of green cards in your hand" (CR 701.20a): cards
    /// in your hand, revealed where they are; "cards revealed this way"
    /// (`ThisWay::Revealed`) counts them.
    RevealFromHand,
    /// "transform an Incubator token you control", "transform any number
    /// of Human Werewolves you control" (CR 701.27; permanents you
    /// control).
    Transform,
    /// "Choose a creature you control. It gains indestructible until end
    /// of turn." (CR 608.2d: not targeted; any controller's unless the
    /// filter names one): nothing is done to it; the chosen permanent is
    /// "it" for the rest of the resolution (`Recipient::CreatedObject`).
    Choose,
    /// "Return a creature card exiled with this land to the battlefield",
    /// "put a card exiled with this Saga into its owner's hand" (CR
    /// 607.2a, 608.2d): one of the cards the source's abilities exiled,
    /// still in exile, matching the filter (judged on the card, its owner
    /// for "you own"), chosen as the effect resolves and not targeted.
    /// Nothing is done to it: it is "it" for the rest of the resolution
    /// (`Recipient::CreatedObject`, none if the pile has no such card),
    /// and the last choice for "each other card exiled with this"
    /// (`StatusQuals::unchosen` on an `ExiledWith` group).
    ExiledWith,
    /// "choose a card at random exiled with this enchantment" (Omenpath
    /// Journey): as `ExiledWith`, the card picked at random.
    ExiledWithRandom,
}

/// What a player chooses as a permanent enters ("As this land enters,
/// choose a color", CR 614.12) or as an effect resolves ("the color of
/// your choice").
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ChoiceKind {
    /// A color ("choose a color other than white").
    Color { except: Option<Color> },
    /// One or more colors ("the color or colors of your choice"): only
    /// `Effect::OfChoice` asks this, a color at a time.
    Colors,
    /// A creature type ("choose a creature type other than Wall").
    CreatureType { except: Option<Subtype> },
    /// One of these basic land types: all five for "the basic land type
    /// of your choice", or "a Plains or an Island".
    LandType(ColorSet),
    /// One of this many named options ("choose Khans or Dragons", CR
    /// 614.12): `Chosen::Option` with its index.
    Named(u8),
    /// "As this creature enters, flip a coin. If the coin comes up heads,
    /// ... If it comes up tails, ..." (Molten Sentry; CR 705, no call
    /// made): `Chosen::Option` 0 for heads, 1 for tails, by the coin.
    Coin,
    /// "choose odd or even" (Zero is even.): `Chosen::Parity`, for
    /// "with mana value of the chosen quality".
    Parity,
    /// "choose a card name", "choose a nonland card name" (CR 201.3):
    /// `Chosen::Card`. The names offered are those of the cards in the
    /// game (any zone, either player's), since naming another card has no
    /// effect on play. With `look`, "look at an opponent's hand, then
    /// choose any card name" (Sorcerous Spyglass): that hand is revealed
    /// first.
    CardName {
        nonland: bool,
        #[serde(default)]
        look: bool,
    },
    /// "choose a creature card name", "choose a card name other than a
    /// basic land card name": `Chosen::Card`, offered as for `CardName`.
    CardNameOf(NameKind),
    /// One of these creature types ("choose Elemental, Elf, Faerie, Giant,
    /// Goblin, Kithkin, Merfolk, or Treefolk"): the first `len`.
    CreatureTypeIn { types: [Subtype; 8], len: u8 },
    /// "choose a number between 0 and 10" (Expel the Interlopers):
    /// `Chosen::Number`, read by the count `CountExpr::ChosenNumber`.
    Number { min: u8, max: u8 },
    /// "choose a card type other than creature" (CR 205.2a): `Chosen::
    /// CardType`, for "spells of the chosen type"; with `look`, "look at
    /// an opponent's hand, then choose ..." (Arachne, Psionic Weaver).
    CardType {
        except: Option<CardType>,
        look: bool,
        /// "Choose artifact or enchantment." (Season of Gathering): only
        /// these card types are offered (empty: every one).
        #[serde(default)]
        only: TypeSet,
    },
    /// "choose a player", "choose an opponent" (`opponent`): `Chosen::
    /// Player`, for "the chosen player" (Stuffy Doll, Nyxathid, The Rack).
    Player { opponent: bool },
    /// "As this creature enters, choose another creature you control."
    /// (Dauntless Bodyguard, CR 614.12): a permanent, not a `Chosen`
    /// value; as the permanent enters its controller chooses one of the
    /// other creatures they control, kept in `GameState::chosen_links`
    /// for "the chosen creature" (`Recipient::ChosenLinked`).
    OtherCreatureYouControl,
    /// "As this Equipment enters, choose a creature you control it could
    /// be attached to. If you do, it enters attached to that creature."
    /// (Grifter's Blade, CR 614.12, 301.5c): one the Equipment could
    /// legally equip, chosen as it enters, which it enters attached to.
    CreatureYouControlAttach,
}

/// How many cards with the chosen name `Effect::ExileChosenName` finds.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum NameSearch {
    /// "all cards with that name".
    All,
    /// "any number of cards with that name" (the engine finds them all).
    AnyNumber,
    /// "up to four cards with that name".
    UpTo(u8),
}

/// Where `Effect::Piles` takes its cards from and puts its piles (CR
/// 700.3).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum PileForm {
    /// The top cards of the library; the chosen pile into the
    /// controller's hand, the other into their graveyard.
    #[default]
    HandGraveyard,
    /// "Put a card from the chosen pile into your hand, then put all other
    /// cards revealed this way on the bottom of your library in any
    /// order." (Truth or Tale).
    OneToHandRestBottom,
    /// "Exile up to five target creature cards from graveyards. An
    /// opponent separates those cards into two piles. Put all cards from
    /// the pile of your choice onto the battlefield under your control and
    /// the rest into their owners' graveyards." (Boneyard Parley): the
    /// cards the resolution exiled.
    ExiledToBattlefield,
    /// "Exile the top three cards of your library in a face-down pile,
    /// then exile the top three cards of your library in another
    /// face-down pile. Look at the cards in each pile, then turn a pile of
    /// your choice face up. An opponent chooses one of those piles. Put
    /// that pile into your hand and the other into your graveyard."
    /// (Hostile Negotiations): two piles of `count` cards each.
    TwoFaceDown,
    /// "Exile the top five cards of your library. An opponent separates
    /// those cards into two piles. You may play lands and cast spells from
    /// one of those piles. If you cast a spell this way, you cast it
    /// without paying its mana cost." (Brilliant Ultimatum).
    PlayFree,
}

/// What the searched player does for each card `Effect::ExileChosenName`
/// exiled from their hand, after shuffling.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum PerHandExiled {
    /// "then draws a card for each card exiled from their hand this way".
    Draw,
    /// "then creates a 2/2 black Zombie creature token for each ...".
    Create(CardRef),
}

/// A kind of card name chosen beyond `ChoiceKind::CardName`'s.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum NameKind {
    /// "Choose a creature card name."
    Creature,
    /// "Choose a card name other than a basic land card name."
    NotBasicLand,
    /// "Choose an artifact card name." (Dispossess).
    Artifact,
    /// "Choose a nonartifact, nonland card name." (Lost Legacy).
    NonartifactNonland,
    /// "Choose a noncreature, nonland card name." (Council of the
    /// Absolute).
    NoncreatureNonland,
    /// "Choose a nonbasic land card name." (Alpine Moon).
    NonbasicLand,
    /// "Choose a land card name."
    Land,
    /// "each opponent reveals their hand. You choose the name of a nonland
    /// card revealed this way." (Alhammarret, High Arbiter): only the
    /// names of nonland cards in the opponents' hands, revealed first.
    OpponentsRevealedNonland,
}

/// What a chosen-name ban forbids (`PlayerStaticKind::ChosenName`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum NameBan {
    /// "Spells with the chosen name can't be cast."
    Cast,
    /// "Your opponents can't cast spells with the chosen name." (Council
    /// of the Absolute): only the source's controller's opponents.
    CastOpponents,
    /// "Activated abilities of sources with the chosen name can't be
    /// activated unless they're mana abilities." (CR 605.1a).
    ActivateNonMana,
    /// "Activated abilities of sources with the chosen name can't be
    /// activated."
    Activate,
}

/// What a player-level static ability does (`AbilityDef::PlayerStatic`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum PlayerStaticKind {
    /// "You may activate abilities of creatures you control as though
    /// those creatures had haste." (Shang-Chi, Master of Kung Fu; CR
    /// 302.6): the controller's creatures' {T} and {Q} abilities aren't
    /// held back by summoning sickness.
    ActivateAsHaste,
    /// "You may play an additional land on each of your turns." (CR
    /// 305.2): `n` more land plays on the controller's turns; with
    /// `each_player`, on each player's own turns ("Each player may play an
    /// additional land on each of their turns.").
    ExtraLands { n: u32, each_player: bool },
    /// "You have hexproof." (CR 702.11c): the controller can't be the
    /// target of spells or abilities their opponents control.
    Hexproof,
    /// "You have shroud." (CR 702.18c): the controller can't be the target
    /// of spells or abilities.
    Shroud,
    /// "You can't get poison counters." (Melira, Sylvok Outcast; CR
    /// 122.1f): poison counters given to the controller aren't.
    CantGetPoison,
    /// "Foretelling cards from your hand costs {1} less and can be done on
    /// any player's turn." (Cosmos Charger; CR 702.143a): each such static
    /// takes {1} off the foretell action's {2}, which may then be taken
    /// any time the player has priority.
    ForetellCheaperAnyTurn,
    /// "You have protection from each of your opponents." (CR 702.16j,
    /// 702.16b-e): the controller can't be targeted, enchanted, or dealt
    /// damage by anything an opponent controls.
    ProtectionFromOpponents,
    /// A ban on the name the source chose as it entered (`Chosen::Card`,
    /// CR 201.3), for every player: Meddling Mage, Pithing Needle.
    ChosenName(NameBan),
    /// "Your opponents can't cast spells with the same name as the exiled
    /// card." (Ixalan's Binding, Ashiok's Erasure; "Players can't ...",
    /// Exclusion Ritual), "... as a card exiled with Circu." (`any`; Circu,
    /// Dimir Lobotomist): the names of the cards this permanent's abilities
    /// exiled, while they stay in exile (CR 607.2a), can't be cast by
    /// `players`.
    ExiledName { players: RulePlayers, any: bool },
    /// "You may play lands from your graveyard." (CR 305.1, 601.3): the
    /// controller may play land cards from their graveyard, using their
    /// land plays.
    LandsFromGraveyard,
    /// "The top card of your library has plot. The plot cost is equal to
    /// its mana cost." (Fblthp, Lost on the Range; CR 702.170a, 113.6):
    /// with `PlotFromTop`, the controller may plot the top card of their
    /// library for its mana cost.
    TopHasPlot,
    /// "You may plot nonland cards from the top of your library." (CR
    /// 702.170a): a special action at sorcery speed exiles the nonland
    /// top card of the controller's library plotted, for its plot cost
    /// (its own, or its mana cost by `TopHasPlot`; its own first).
    PlotFromTop,
    /// "You don't lose unspent red mana as steps and phases end." (CR
    /// 500.4, 106.4): the controller's red mana stays in their pool as
    /// each step and phase ends, cleanup included.
    KeepRedMana,
    /// "You don't lose unspent green mana as steps and phases end."
    /// (Omnath, Locus of Mana; CR 500.4): as `KeepRedMana`, green.
    KeepGreenMana,
    /// "Players don't lose unspent mana as steps and phases end."
    /// (Upwelling; CR 500.4): no player's mana empties from their pool,
    /// restricted mana included, while the source is on the battlefield.
    PlayersKeepMana,
    /// "If you would lose unspent mana, that mana becomes red instead."
    /// (Ozai, the Phoenix King; CR 500.4, 106.4): as each step and phase
    /// ends, the controller's mana stays in their pool as red mana, any
    /// restriction or rider kept (the card's ruling).
    LostManaBecomesRed,
    /// "If you would lose unspent mana, that mana becomes colorless
    /// instead." (Kruphix, God of Horizons; CR 500.4, 106.4): as
    /// `LostManaBecomesRed`, the mana colorless.
    LostManaBecomesColorless,
    /// "If you would roll one or more dice, instead roll that many dice
    /// plus one and ignore the lowest roll." (Barbarian Class, Pixie
    /// Guide; CR 706.6, 614.1a): each such ability adds a die, the lowest
    /// ignored.
    DiceAdvantage,
    /// "Damage that would be dealt by this creature can't be prevented."
    /// (Excruciator; `from` `None`, the source itself), "Combat damage
    /// that would be dealt by creatures you control can't be prevented."
    /// (Questing Beast; `from` the pooled filter, judged for this source;
    /// `combat`, combat damage only). CR 615.12.
    Unpreventable { from: Option<u16>, combat: bool },
    /// "If you would pay life while your library has at least that many
    /// cards in it, exile that many cards from the top of your library
    /// instead." (Ashiok, Wicked Manipulator; CR 119.4, 614.1a): every
    /// payment of life by the controller (`GameState::pay_life`).
    PayLifeExiles,
    /// "Unlock costs you pay cost {1} less." (CR 709.5e, 601.2f): the
    /// generic mana of the controller's unlock costs is reduced by `by`.
    UnlockCost { by: u8 },
    /// "You can't lose the game and your opponents can't win the game."
    /// (CR 104.3a-b, 104.2b; Platinum Angel).
    CantLose,
    /// "You can't win the game and your opponents can't lose the game."
    /// (CR 104.3a-b, 104.2b; Abyssal Persecutor): the controller's
    /// opponents don't lose (`GameState::cant_lose`), so the controller
    /// can't win either.
    CantWin,
    /// "Damage that would reduce your life total to less than 1 reduces
    /// it to 1 instead." (Worship, Fortune Thief; CR 614.1a, 120.3a):
    /// damage dealt to the controller is still dealt in full, but the life
    /// it makes them lose leaves them at `n` at least (none once they are
    /// below `n` already). `if_cond`: the condition is printed "If ..."
    /// first rather than "As long as ..." (wording only).
    LifeFloor { n: u8, if_cond: bool },
    /// "As long as you have 0 or less life, all damage is dealt to you as
    /// though its source had infect." (Phyrexian Unlife; CR 702.90b):
    /// damage dealt to the controller gives poison counters instead of
    /// life loss.
    DamageAsInfect,
    /// "Spells and abilities your opponents control can't cause you to
    /// sacrifice permanents." (Sigarda, Host of Herons; CR 701.21): a
    /// sacrifice by the controller during the resolution of a spell or
    /// ability an opponent controls doesn't happen.
    NoOpponentSacrifice,
    /// "If you would lose the game, instead exile this creature and your
    /// life total becomes equal to your starting life total." (Exquisite
    /// Archangel; CR 614.1a, 104.3): the controller's loss, for any
    /// reason, is replaced (`GameState::lose_instead`).
    ExileInsteadOfLosing,
    /// "Your life total can't change." (Platinum Emperion; CR 119.7,
    /// 119.8): the controller gains and loses no life, and can't pay life
    /// other than 0.
    LifeCantChange,
    /// "You don't lose the game for having 0 or less life." (CR 704.5a,
    /// Lich's Tomb): only that state-based action stops applying to the
    /// controller; the others still do.
    NoZeroLifeLoss,
    /// "Creatures your opponents control can be the targets of spells and
    /// abilities as though they didn't have hexproof. Ward abilities of
    /// those creatures don't trigger." (Nowhere to Run): a creature an
    /// opponent of the controller controls is targeted as though it had
    /// neither hexproof nor hexproof from a quality (CR 702.11), and its
    /// ward abilities (CR 702.21a) don't trigger.
    ExposeOpponentsCreatures,
    /// "Creatures your opponents control with hexproof can be the targets
    /// of spells and abilities you control as though they didn't have
    /// hexproof." (Glaring Spotlight); with `permanents`, every permanent
    /// an opponent controls, and the opponents themselves ("Your opponents
    /// and permanents your opponents control with hexproof ...", Kaya,
    /// Bane of the Dead). Only the controller's spells and abilities
    /// ignore the hexproof (and hexproof from a quality, CR 702.11d);
    /// shroud and ward still apply.
    ExposeToYou { permanents: bool },
    /// "Planeswalkers you control aren't put into their owners' graveyards
    /// for having 0 loyalty." (CR 704.5i, Sanctum Lurker): that
    /// state-based action doesn't apply to the controller's planeswalkers.
    KeepZeroLoyalty,
    /// 'Planeswalkers you control have "No more than one creature can
    /// attack this planeswalker each combat."' (Tomik, Orzhov Lawmage; CR
    /// 508.1c): each of the controller's planeswalkers may be chosen as
    /// the attack target of one attacker at most in a declaration.
    OneAttackerPerPlaneswalker,
    /// "No more than one creature can attack The Eternal Wanderer each
    /// combat." (CR 508.1c): the same limit on the source alone.
    OneAttackerOnThis,
    /// "No more than one creature can attack each combat." (`block`:
    /// "... can block each combat.", Silent Arbiter; CR 508.1c, 509.1c):
    /// a declaration has one attacker (blocker) at most, any player's.
    OneCombatant { block: bool },
    /// "Tapped creatures you control can block as though they were
    /// untapped." (Masako the Humorless; CR 509.1a).
    TappedCanBlock,
    /// "Your maximum hand size is equal to the number of hour counters on
    /// this enchantment.", "each opponent's maximum hand size is equal to
    /// seven minus the number of those card types" (CR 402.2): the size
    /// is the amount, judged as the hand size is checked.
    HandSizeCount { opponents: bool, n: Num },
    /// A rule for the whole game while the source is on the battlefield:
    /// "Players can't gain life.", "Damage can't be prevented." (CR
    /// 614.17; `GameState::rule_in_force`).
    Rule(RuleKind),
    /// "Activated abilities of artifacts you control cost {1} less to
    /// activate.", "Activated abilities cost {2} more to activate unless
    /// they're mana abilities.", "Abilities you activate that aren't mana
    /// abilities cost {2} less to activate." (CR 602.2b, 601.2f): the
    /// generic mana of the activated abilities of that `class` ("Power-up
    /// abilities of other creatures you control ...") of the `sources`,
    /// activated by the `activator` (relative to this source's
    /// controller; `None`, anyone), is raised (`more`) or reduced by
    /// `by`; with `min_one`, "This effect can't reduce the mana in that
    /// cost to less than one mana."
    ActivationCost {
        sources: AbilitySources,
        by: u8,
        more: bool,
        min_one: bool,
        class: AbilityClass,
        activator: Option<RulePlayers>,
        /// "cost {X} less to activate, where X is Agatha's power": `by`
        /// this many times, counted for this source as the cost is
        /// determined.
        #[serde(default)]
        per: Option<Num>,
    },
    /// "You may pay {0} rather than pay the equip cost of the first equip
    /// ability you activate each turn" (CR 118.9; `your_turns`: "during
    /// each of your turns"): the engine takes it for the first equip
    /// ability its controller activates in such a turn.
    FirstEquipFree { your_turns: bool },
    /// "You may pay {0} rather than pay cycling costs." (New
    /// Perspectives, with its condition; CR 118.9, 702.29a): the mana of
    /// the controller's cycling abilities is {0} (the card is still
    /// discarded); the engine takes it.
    CyclingFree,
    /// "Enchanted creature can't be the target of spells or abilities your
    /// opponents control.", "Enchanted creature can't be the target of
    /// spells." (CR 115.4): the permanent this is attached to, judged
    /// against this source's controller ("your"), not the enchanted
    /// permanent's (unlike hexproof, CR 702.11b).
    EnchantedUntargetable(TargetBan),
    /// The Flagbearer rule (Coalition Honor Guard): "While an opponent is
    /// choosing targets as part of casting a spell they control or
    /// activating an ability they control, that player must choose at
    /// least one Flagbearer on the battlefield if able." Triggered
    /// abilities and changed or copied targets are free (rulings).
    Flagbearer,
    /// "Each player can't cast more than one spell each turn.", "You
    /// can't ...", "Enchanted player can't ..." (CR 101.2): those players
    /// may cast no spell once they have cast one this turn.
    CastLimit(RulePlayers),
    /// "Each player can't cast more than one noncreature spell each
    /// turn.", "Each player who has cast a nonartifact spell this turn
    /// can't cast additional nonartifact spells." (CR 101.2): those
    /// players may cast no spell matching the pooled filter `spells` once
    /// they have cast one this turn (judged by printed characteristics).
    CastLimitOf { players: RulePlayers, spells: u16 },
    /// "Each player can't draw more than one card each turn.", "Each
    /// opponent can't ..." (CR 101.2, 121.1): a draw beyond the first in a
    /// turn doesn't happen.
    DrawLimit(RulePlayers),
    /// "Skip your draw step.", "Players skip their upkeep steps." (CR
    /// 500.11, 614.10): each of those players' steps of this kind
    /// (`Upkeep` or `Draw`, of a turn's own beginning phase) doesn't
    /// happen, so its triggers don't trigger and its draw isn't made.
    SkipStep {
        players: RulePlayers,
        step: crate::turn::Step,
    },
    /// "Your opponents can't gain life.", "Enchanted player can't gain
    /// life." (CR 119.7): life those players would gain isn't gained.
    CantGainLife(RulePlayers),
    /// The "legend rule" (CR 704.5j) doesn't apply: to any player's
    /// permanents, or with `yours` to its controller's ("... doesn't apply
    /// to permanents you control.").
    NoLegendRule { yours: bool },
    /// 'The "legend rule" doesn't apply to Spiders you control.'
    /// (Spider-Verse, CR 704.5j): permanents matching the pooled filter
    /// (judged for the source) are left out of the legend rule.
    NoLegendRuleFor { filter: u16 },
    /// "Creatures with flying can't attack you" (CR 508.1c): creatures
    /// matching the pooled filter `attackers` can't attack its controller,
    /// nor with `planeswalkers` the planeswalkers they control ("... you or
    /// planeswalkers you control"). With `block_yours`, they can't block
    /// creatures its controller controls either ("Creatures with flying
    /// can't attack you or block creatures you control.", Storm,
    /// Windrider; CR 509.1b). With `block_only` (and `block_yours`) only
    /// the block is banned: "Creatures with flying can't block creatures
    /// you control." (Bower Passage). The filter is judged for the source
    /// ("Creatures with power less than this creature's power ...",
    /// Champion of Lambholt).
    CantAttackYou {
        attackers: u16,
        planeswalkers: bool,
        block_yours: bool,
        #[serde(default)]
        block_only: bool,
    },
    /// "Noncreature spells with mana value equal to the chosen number
    /// can't be cast." (Sanctum Prelate, CR 601.2): no player may cast a
    /// spell matching the pooled filter `spells` (judged for the source,
    /// so "the chosen number" is its choice; the card as it would be cast,
    /// X as 0).
    CantCast { spells: u16 },
    /// "You can't cast noncreature spells.", "Your opponents can't cast
    /// spells with mana value 3 or less." (CR 601.2, 101.2): those
    /// `players` (relative to the source) may cast no spell matching the
    /// pooled filter `spells`, judged as `CantCast` judges it.
    CantCastBy { players: RulePlayers, spells: u16 },
    /// "You can't play lands." (CR 305.1, 101.2): those players may not
    /// play lands.
    CantPlayLands(RulePlayers),
    /// "Your opponents can't cast spells from anywhere other than their
    /// hands." (Drannith Magistrate; `hand` false), "You can't play lands
    /// or cast spells from your hand." (Experimental Frenzy; `hand` true;
    /// CR 601.3, 305.1, 101.2): those players may cast no spell from
    /// outside their hand, or play no card from it.
    PlayFrom { players: RulePlayers, hand: bool },
    /// "Creature cards in graveyards and libraries can't enter the
    /// battlefield." (Grafdigger's Cage, CR 101.2): a card matching the
    /// pooled filter `cards` (by its printed characteristics) in one of
    /// the `zones` stays where it is instead of entering.
    CantEnterFrom { cards: u16, zones: LockZones },
    /// "Players can't cast spells from graveyards or libraries.",
    /// "Players can't cast noncreature spells from graveyards or exile."
    /// (CR 601.2): no player may cast a spell matching the pooled filter
    /// `spells` from one of the `zones`.
    CantCastFrom { spells: u16, zones: LockZones },
    /// Permanents can't be turned face up (CR 702.37e, 708.7): "As long as
    /// enchanted creature is face down, it can't be turned face up.",
    /// "Permanents your opponents control can't be turned face up during
    /// your turn."
    FaceUpBan(FaceUpBan),
    /// "During combat, players can't cast spells or activate abilities
    /// that aren't mana abilities." (Yuriko), "During your turn, your
    /// opponents can't cast spells or activate abilities of artifacts,
    /// creatures, or enchantments." (Grand Abolisher; CR 101.2): while
    /// `during` holds, those `players` can't cast spells, nor activate the
    /// abilities `activate` names.
    Silence {
        players: RulePlayers,
        during: SilenceWhen,
        activate: ActivateBan,
    },
    /// A permission about when or how often its controller may activate
    /// abilities of a `class` (CR 602.5d, 606.3): "You may activate equip
    /// abilities any time you could cast an instant." (Leonin Shikari;
    /// `your_turn`: "During your turn, ...", Forge Anew), "You may
    /// activate loyalty abilities of Teferi on any player's turn any time
    /// you could cast an instant." (`of` `None`: the source's own), "You
    /// may activate the loyalty abilities of planeswalkers you control
    /// twice each turn rather than only once." (`twice`, Oath of Teferi:
    /// two loyalty activations per planeswalker each turn, however many
    /// such statics). `of` is a pooled filter judged for the source;
    /// `wording` holds `ACTIVATE_RULE_*` bits.
    ActivateRule {
        class: AbilityClass,
        of: Option<u16>,
        twice: bool,
        your_turn: bool,
        wording: u8,
    },
    /// "Players can't untap more than one creature during their untap
    /// steps." (Stoic Angel), "Your opponents can't untap more than two
    /// permanents during their untap steps." (Dovin Baan's emblem; CR
    /// 502.3): in the untap step of one of those `players`, no more than
    /// `n` of their permanents matching the pooled filter `filter` untap;
    /// the active player chooses which.
    UntapLimit {
        players: RulePlayers,
        n: u8,
        filter: u16,
    },
    /// "Planeswalkers' loyalty abilities you activate cost an additional
    /// [+1] to activate." (Carth the Lion; CR 606.4, 118.8): `n` loyalty
    /// counters are put on the planeswalker as part of the cost of each
    /// loyalty ability its controller activates, before any are removed.
    LoyaltyCostAdd { n: u8 },
    /// "Enchanted player can't activate abilities that aren't mana
    /// abilities or loyalty abilities." (Overwhelming Splendor; CR
    /// 605.1a, 606.3): those `players` activate only mana and loyalty
    /// abilities, of any source in any zone.
    OnlyManaLoyalty(RulePlayers),
    /// "Players can't get counters." (Solemnity; CR 122.1): no poison or
    /// energy counters are given to any player.
    PlayersCantGetCounters,
}

/// `PlayerStaticKind::ActivateRule` wording: "the loyalty abilities".
pub const ACTIVATE_RULE_THE: u8 = 1;
/// `PlayerStaticKind::ActivateRule` wording: "on any player's turn any
/// time you could cast an instant".
pub const ACTIVATE_RULE_ANY_TURN: u8 = 2;
/// `PlayerStaticKind::ActivateRule` wording: "her loyalty abilities" (The
/// Wandering Emperor) for the source's own.
pub const ACTIVATE_RULE_HER: u8 = 4;

/// The zones a graveyard lock names (`PlayerStaticKind::CantEnterFrom`,
/// `CantCastFrom`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct LockZones {
    pub graveyard: bool,
    pub library: bool,
    pub exile: bool,
}

impl LockZones {
    /// Whether `z` is one of these zones.
    #[must_use]
    pub fn has(self, z: crate::state::Zone) -> bool {
        match z {
            crate::state::Zone::Graveyard => self.graveyard,
            crate::state::Zone::Library => self.library,
            crate::state::Zone::Exile => self.exile,
            _ => false,
        }
    }
}

/// When a `PlayerStaticKind::Silence` applies.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum SilenceWhen {
    /// "During combat" (CR 506.1: the combat phase).
    Combat,
    /// "During your turn": its controller's.
    YourTurn,
    /// "Players can cast spells only during their own turns." (Dosan the
    /// Falling Leaf): whenever the player isn't the active player.
    NotOwnTurn,
    /// "Each opponent can cast spells only any time they could cast a
    /// sorcery." (Teferi, Time Raveler; CR 307.1): whenever the player
    /// couldn't cast a sorcery (not their main phase with an empty stack).
    NotSorcery,
    /// "As long as this creature is attacking, defending player can't
    /// cast spells." (Wardscale Dragon; CR 506.2): while the source
    /// attacks, for its defending player only.
    Attacking,
}

/// Which activated abilities a `PlayerStaticKind::Silence` forbids.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ActivateBan {
    /// None: spells only.
    None,
    /// "abilities that aren't mana abilities" (CR 605.1a), of any source
    /// in any zone.
    NonMana,
    /// "abilities of artifacts, creatures, or enchantments": of such
    /// permanents on the battlefield, mana abilities included (Grand
    /// Abolisher's rulings: not cycling from a hand).
    ArtifactsCreaturesEnchantments,
}

/// Whose activated abilities a `PlayerStaticKind::ActivationCost` changes.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum AbilitySources {
    /// Those of the permanents matching this pooled filter, judged for
    /// the static's source ("of artifacts you control", "of enchanted
    /// creature").
    Filter(u16),
    /// Every activated ability, of an object in any zone ("Activated
    /// abilities cost {2} more ...", "Abilities you activate ...": a
    /// cycling ability too).
    Any,
    /// Those of objects, in any zone, with the name the source chose
    /// (CR 201.3: "Activated abilities of sources with the chosen name
    /// cost {2} more to activate.").
    ChosenName,
}

/// Which activated abilities a `PlayerStaticKind::ActivationCost`
/// changes.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum AbilityClass {
    /// "Activated abilities", "Abilities you activate".
    All,
    /// "... unless they're mana abilities", "... that aren't mana
    /// abilities" (CR 605.1a).
    NonMana,
    /// "Power-up abilities", "Ninjutsu abilities you activate".
    Keyword(ActivatedKeyword),
    /// "Equip abilities you activate" (CR 702.6a).
    Equip,
    /// "Loyalty abilities" (CR 606.3).
    Loyalty,
}

impl AbilityClass {
    /// Whether `ab` is of this class.
    pub fn includes(self, ab: &ActivatedAbility) -> bool {
        match self {
            AbilityClass::All => true,
            AbilityClass::NonMana => !ab.is_mana_ability(),
            AbilityClass::Keyword(k) => ab.keyword == Some(k),
            AbilityClass::Equip => ab.is_equip(),
            AbilityClass::Loyalty => ab.is_loyalty(),
        }
    }
}

/// Which players a player-level "can't" applies to, relative to the
/// source (`PlayerStaticKind::CastLimit` and friends).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum RulePlayers {
    /// "Each player".
    Each,
    /// "You": its controller.
    You,
    /// "Your opponents", "Each opponent".
    Opponents,
    /// "Enchanted player": the player its source (a Curse) is attached to.
    Enchanted,
    /// "Each opponent who attacked you or a planeswalker you control this
    /// turn" (Sandswirl Wanderglyph).
    AttackedYou,
}

/// Which permanents can't be turned face up (`PlayerStaticKind::FaceUpBan`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum FaceUpBan {
    /// The permanent its source enchants ("As long as enchanted creature
    /// is face down, it can't be turned face up.").
    Enchanted,
    /// Permanents its controller's opponents control, during its
    /// controller's turn.
    OpponentsYourTurn,
}

/// What can't target the permanent with `AbilityDef::Untargetable`.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct Untargetable {
    /// The sources banned (their characteristics: "blue or black",
    /// "nongreen"); a default filter bans every source.
    pub from: ObjFilter,
    pub spells: bool,
    pub abilities: bool,
    /// Only spells and abilities an opponent of its controller controls.
    pub opponents: bool,
}

/// Which spells and abilities can't target a permanent
/// (`PlayerStaticKind::EnchantedUntargetable`, `Effect::CantBeTargeted`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum TargetBan {
    /// "spells or abilities your opponents control": those an opponent of
    /// the effect's controller controls.
    Opponents,
    /// "spells": any player's spells, no abilities.
    Spells,
    /// "blue or black spells your opponents control" (Display of
    /// Dominance): spells of one of these colors an opponent of the
    /// effect's controller controls.
    OpponentSpellsColored(crate::mana::ColorSet),
}

/// What `Effect::PickTarget` does to the target picked.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum PickAct {
    /// Nothing: "That player chooses one of those creatures."
    Choose,
    /// Its controller sacrifices it: "That player sacrifices one of them
    /// of their choice."
    Sacrifice,
    /// "Exile one of those creatures".
    Exile,
}

/// How `Effect::PickTarget` is worded (wording only).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum PickWording {
    /// "That player chooses one of those creatures.", "Exile one of those
    /// creatures".
    #[default]
    Those,
    /// "That player sacrifices one of them of their choice."
    OfTheirChoice,
    /// "That player chooses and sacrifices one of those creatures."
    ChoosesAnd,
    /// "Their controller chooses and sacrifices one of them."
    TheirController,
}

/// A static ability giving cards in a hand or graveyard a way to be cast
/// or an ability (`AbilityDef::CardGrant`): "Each instant and sorcery
/// card in your graveyard has flashback.", "Artifact cards and red
/// creature cards in your hand have warp {2}{R}.", "Each Sliver card in
/// each player's hand has slivercycling {3}." (CR 113.6b: it functions
/// only while its source is on the battlefield; the cards have the
/// ability while they are in that zone.)
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct CardGrant {
    /// The cards, judged on their characteristics and owner (`you`: the
    /// source's controller owns them).
    pub cards: ObjFilter,
    /// `Zone::Hand` or `Zone::Graveyard`.
    pub zone: crate::state::Zone,
    /// "in each player's hand": every player's cards, not only the
    /// controller's.
    pub players: bool,
    /// Worded "Each <card> ... has" rather than "<cards> ... have".
    pub each: bool,
    pub grant: GrantedWay,
    /// "During your turn, ...": a pool condition judged for the source's
    /// controller (CR 611.3a).
    pub condition: Option<u16>,
}

/// What a `CardGrant` gives its cards.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum GrantedWay {
    /// Flashback (CR 702.34a) for this mana cost, or (`None`) "The
    /// flashback cost is equal to that card's mana cost."
    Flashback(Option<crate::mana::ManaCost>),
    /// Mayhem for this cost, or (`None`) "The mayhem cost is equal to its
    /// mana cost.": cast from the graveyard if its owner discarded it this
    /// turn.
    Mayhem(Option<crate::mana::ManaCost>),
    /// Warp (CR 702.185a), cast from the hand for this cost.
    Warp(crate::mana::ManaCost),
    /// Miracle (CR 702.94a) for this cost, in a hand: the card is revealed
    /// as it is drawn, if it is the first card its owner drew this turn.
    Miracle(crate::mana::ManaCost),
    /// Retrace (CR 702.81a), in a graveyard: cast for its mana cost and a
    /// land card discarded; it isn't exiled (`AltCast::Retrace`).
    Retrace,
    /// Jump-start (CR 702.133a), in a graveyard: cast for its mana cost
    /// and a card discarded, then exiled (`AltCast::JumpStart`).
    JumpStart,
    /// Beam me up, in a graveyard: "During your main phase, each card in
    /// your graveyard has beam me up. The beam me up cost is equal to
    /// that spell's mana cost. Scotty can't be beamed up to cast a spell
    /// this way." (Scotty, Miracle Worker): an instant or sorcery card
    /// cast for its mana cost and a creature its caster controls, other
    /// than a permanent giving this, returned to its owner's hand; then
    /// exiled (`AltCast::BeamMeUp`).
    BeamMeUp,
    /// Foretell (CR 702.143a), in a hand, for a card without foretell of
    /// its own: "Its foretell cost is equal to its mana cost reduced by
    /// {2}." (Dream Devourer). A card foretold so keeps that cost in exile
    /// without the grant.
    Foretell,
    /// Sneak (CR 702.190a) for this cost, in a graveyard, with "You may
    /// cast creature spells from your graveyard using their sneak
    /// abilities." (Ninja Teen): cast from there for its sneak cost during
    /// its controller's declare blockers step (a card's own sneak cost
    /// first).
    Sneak(crate::mana::ManaCost),
    /// An activated ability of the card, activated from the zone the card
    /// is in (cycling and typecycling from a hand, unearth from a
    /// graveyard): a registered `AbilityDef::Activated`.
    Ability(AbilityId),
    /// "You may cast artifact spells from your graveyard by paying 3 life
    /// in addition to paying their other costs. If you cast a spell this
    /// way, that artifact enters with a finality counter on it." (Noctis;
    /// CR 601.3): cast from the graveyard for its costs and the rider's,
    /// with its usual timing; it isn't exiled.
    Cast(GraveRider),
}

impl GraveRider {
    /// The cost it adds to the spell's other costs.
    #[must_use]
    pub fn cost(&self) -> Cost {
        Cost {
            life: self.life,
            forage: self.forage,
            ..Cost::default()
        }
    }

    /// Whether it adds a cost.
    #[must_use]
    pub const fn costs(&self) -> bool {
        self.life > 0 || self.forage
    }
}

/// What a permission to cast spells from a graveyard adds
/// (`GrantedWay::Cast`, `Effect::GraveCastTurn`).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // one per clause of the text
pub struct GraveRider {
    /// "by paying 3 life" in addition to the spell's other costs (CR
    /// 601.2f-h, 119.4).
    pub life: u32,
    /// "by foraging" in addition to them (CR 701.61a).
    pub forage: bool,
    /// "If you cast a spell this way, that creature enters with a finality
    /// counter on it." (CR 122.1h).
    pub finality: bool,
    /// "you may play cards from your graveyard": land cards may be played
    /// too, with a land play (CR 305.1).
    pub lands: bool,
    /// Worded "in addition to their other costs" rather than "in addition
    /// to paying their other costs" (wording only).
    pub brief: bool,
    /// "Once during each of your turns, you may cast ...": one spell in
    /// each of the controller's turns by this permission (a static
    /// grant's; `GameState::activated_once`).
    #[serde(default)]
    pub once: bool,
    /// "If a spell cast this way would be put into your graveyard, exile
    /// it instead." (CR 614.1a): exiled as it leaves the stack.
    #[serde(default)]
    pub exile: bool,
    /// "During each of your turns, you may play a land and cast a
    /// permanent spell of each permanent type from your graveyard."
    /// (Muldrotha, the Gravetide; CR 601.3, 305.1): in each of the
    /// controller's turns, one card of each permanent type by this
    /// permission (`GameState::grave_types_used`); a card of several
    /// types uses one of them still open, the engine's pick (land,
    /// artifact, enchantment, planeswalker, battle, then creature).
    #[serde(default)]
    pub each_type: bool,
    /// "you may cast spells from your graveyard this turn" (Forgotten
    /// Cellar) rather than "Until end of turn, you may cast ..." (wording
    /// only, `Effect::GraveCastTurn`).
    #[serde(default)]
    pub this_turn_after: bool,
    /// "You may cast a creature spell from your graveyard this turn."
    /// (The Tomb of Aclazotz): one spell by the permission, which ends as
    /// it is cast (`Effect::GraveCastTurn` only).
    #[serde(default)]
    pub one: bool,
    /// "... and is a Vampire in addition to its other types": the
    /// permanent the spell becomes has this subtype too, for as long as
    /// it stays on the battlefield (CR 613.1d, layer 4).
    #[serde(default)]
    pub subtype: Option<Subtype>,
    /// "Once during each of your turns, you may play a permanent card you
    /// own from outside the game or from your graveyard." (The Holodeck;
    /// CR 400.11a, 601.3, 305.1): the controller's matching sideboard
    /// cards may be played too (`PlayerState::outside`), with their usual
    /// timing and costs; with `once`, one card in all each turn from
    /// either place.
    #[serde(default)]
    pub outside: bool,
}

/// The rest of a permission to play from the top of the library
/// (`AbilityDef::PlayFromTop`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // one per clause of the text
pub struct TopPlayMore {
    /// "You may look at the top card of your library any time, and you
    /// may ...": information only, as `AbilityDef::MayLook` (CR 401.2).
    pub look: bool,
    /// "As long as The Lunar Whale attacked this turn, ...": a pool
    /// condition, judged for the source.
    pub condition: Option<u16>,
    /// "If you cast a spell this way, you may cast it as though it had
    /// flash." (Elsha of the Infinite; CR 702.8a).
    pub flash: bool,
    /// "If you cast a spell this way, pay life equal to its mana value
    /// rather than pay its mana cost." (Bolas's Citadel; CR 118.9, 119.4):
    /// an alternative cost, `AltCast::PayLife`.
    pub life: bool,
    /// "If you cast a creature spell this way, that creature enters with
    /// an additional +1/+1 counter on it." (Mikey & Don, Party Planners;
    /// CR 614.1c): recorded as the spell is cast
    /// (`GameState::top_counter_spells`).
    #[serde(default)]
    pub counter: bool,
    /// "You may play historic lands and cast historic spells from the top
    /// of your library." (Crystal Skull, Isu Spyglass): the lands too
    /// must match the spells' filter.
    #[serde(default)]
    pub lands_filtered: bool,
}

/// A permission to play from the top of the library given until end of
/// turn (`Effect::TopPermission`, `GameState::top_grants`).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // one per permission
pub struct TopPlay {
    /// "play lands".
    pub lands: bool,
    /// "cast spells": the spells' filter.
    pub spells: Option<ObjFilter>,
    /// "you may look at the top card of your library any time".
    pub look: bool,
    /// "If you cast a spell this way, pay life equal to its mana value
    /// rather than pay its mana cost." (Gwenom, Remorseless).
    pub life: bool,
    /// "Until end of turn, you may look at face-down creatures you don't
    /// control any time." (Lumbering Laundry; CR 708.5).
    #[serde(default)]
    pub face_down: bool,
}

/// How often a static free-cast permission may be used
/// (`AbilityDef::CastFree`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum FreeCastLimit {
    /// Any number of spells.
    #[default]
    Always,
    /// "Once during each of your turns, you may cast ...": one spell in
    /// each of the controller's turns.
    OnceYourTurns,
    /// "The first spell each player casts during each of their turns may
    /// be cast without paying its mana cost.": every player, the first
    /// spell in each of their own turns.
    FirstEachPlayer,
}

/// Effects that modify the rules rather than objects (CR 613.11, 614.17).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum RuleKind {
    /// "Players can't gain life."
    NoLifeGain,
    /// "Damage can't be prevented." Prevention effects still apply but
    /// prevent nothing (CR 615.12).
    DamageCantBePrevented,
    /// "Combat damage can't be prevented." (Frenzied Baloth): as
    /// `DamageCantBePrevented`, for combat damage only.
    CombatDamageCantBePrevented,
    /// "Spells and abilities can't be countered." (Spider-Punk; CR
    /// 701.6): an effect that counters a spell or ability does nothing to
    /// it.
    NothingCountered,
    /// "Cards in graveyards can't be the targets of spells or abilities."
    /// (CR 115.4): no graveyard card is a legal target.
    GraveyardUntargetable,
    /// "Players can't draw cards." (CR 121.1): no draw happens, so no
    /// replacement of one applies (CR 614.10 by way of 101.2).
    NoDraw,
    /// "Players can't draw cards or gain life." (Mornsong Aria): `NoDraw`
    /// and `NoLifeGain` both.
    NoDrawOrLifeGain,
    /// "Players can't search libraries." (Mindlock Orb, CR 701.19): a
    /// library search finds nothing; a "then shuffle" still shuffles.
    NoSearch,
    /// "... they can't play cards from their hand" (Memory Vessel, CR
    /// 101.2): no spell is cast and no land played from a hand.
    NoPlayFromHand,
    /// "Permanents can't phase in." (The City on the Edge of Forever's
    /// Human token; CR 702.26a, 101.2): phased-out permanents stay phased
    /// out during their controllers' untap steps.
    NoPhaseIn,
}

/// How long an `Effect::CastBan` lasts (CR 611.2b).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum BanUntil {
    /// "this turn".
    EndOfTurn,
    /// "Until your next turn": until the controller's next turn begins.
    YourNextTurn,
    /// "until the end of your next turn" (Single Combat).
    EndOfYourNextTurn,
    /// "during that player's next turn" (Sphinx's Decree): only during
    /// the next turn the banned player takes, not before it.
    TheirNextTurn,
}

/// A "can't" effect on certain players until end of turn (CR 614.17):
/// "Target player can't play lands this turn" (CR 305.1), "... can't cast
/// creature spells this turn" (CR 601.2).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum PlayerRuleKind {
    CantPlayLands,
    CantCastCreatureSpells,
    /// "Your opponents can't gain life this turn." (CR 119.7).
    CantGainLife,
    /// "The "legend rule" doesn't apply to permanents you control this
    /// turn." (CR 704.5j).
    NoLegendRule,
    /// "Players can't cast spells this turn." (CR 101.2; Bilbo's Gambit).
    CantCastSpells,
    /// "that player can't gain life for the rest of the game" (Stigma
    /// Lasher; CR 119.7): not ended by the turn's end.
    CantGainLifeForGame,
    /// "Until end of turn, damage that would reduce your life total to
    /// less than 1 reduces it to 1 instead." (Angel's Grace; as
    /// `PlayerStaticKind::LifeFloor` with 1).
    LifeFloorOne,
    /// "You can't lose the game this turn and your opponents can't win the
    /// game this turn." (Angel's Grace; as `PlayerStaticKind::CantLose`).
    CantLose,
    /// "Until end of turn, your life total can't change" (Flare of
    /// Fortitude; as `PlayerStaticKind::LifeCantChange`).
    LifeCantChange,
}

impl PlayerRuleKind {
    /// Whether the effect lasts for the rest of the game rather than until
    /// the turn's end.
    #[must_use]
    pub fn for_game(self) -> bool {
        matches!(self, PlayerRuleKind::CantGainLifeForGame)
    }
}

/// Who or what a replacement or prevention effect's event may affect.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Affects {
    /// Any permanent or player.
    Any,
    /// The ability's source only ("if damage would be dealt to ~").
    This,
    /// The controller ("you").
    You,
    /// Players, relative to the controller.
    Players(Who),
    /// Battlefield objects matching a filter (judged for the source and
    /// its controller).
    Objects(ObjFilter),
    /// The controller and objects matching a filter ("you and creatures
    /// you control").
    YouAnd(ObjFilter),
    /// An opponent of the controller or an object matching a filter ("an
    /// opponent or a permanent an opponent controls").
    OpponentsAnd(ObjFilter),
    /// The spell's `n`th chosen target, locked in when the effect is
    /// created (stored effects only).
    Target(usize),
    /// The spell's chosen targets `first..first + count` ("up to two target
    /// creatures"; a variable group, `count` `u8::MAX`, runs to the end of
    /// the targets): one effect is stored per target, locked to it. A
    /// shield over a variable group is divided as the spell is cast
    /// (CR 601.2d, Remedy).
    Targets(u8, u8),
    /// Objects matching a filter other than the spell's `n`th chosen
    /// target, locked in likewise ("creatures other than target creature",
    /// Terrifying Presence).
    OtherThanTarget(ObjFilter, usize),
    /// A damage source matching a filter that the controller chooses as
    /// the effect is created ("a red source of your choice", CR 609.7a;
    /// stored effects only).
    Chosen(ObjFilter),
    /// "a creature dealt damage this way" (CR 608.2c): each permanent the
    /// resolution has dealt damage to so far, one effect locked to each
    /// as it is created (stored effects only).
    DamagedThisWay,
    /// "that player or a permanent that player controls" (Lightning, Army
    /// of One): the triggering player, locked in as the effect is created
    /// (stored effects only), and the permanents they control.
    TriggerPlayerAnd,
    /// "a permanent dealt damage by Torch the Tower" (CR 608.2c, 700.4): as
    /// `DamagedThisWay`, a planeswalker dying too.
    PermanentsDamagedThisWay,
    /// Anything but objects matching the filter: as a damage source,
    /// "Prevent all combat damage that would be dealt this turn except
    /// combat damage that would be dealt by enchanted creatures and
    /// enchantment creatures." (Inspire Awe).
    Except(ObjFilter),
}

/// `Replacement::Redirect`'s `next` for "the next time ... would deal
/// damage ..., that damage is dealt to ... instead" (Opal-Eye, Konda's
/// Yojimbo): all of one damage event, then the effect is used up.
pub const REDIRECT_NEXT_TIME: u32 = u32::MAX;

/// Where a redirection effect sends the damage (CR 614.9).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum RedirectTo {
    /// The ability's source ("is dealt to this creature instead").
    This,
    /// The spell's `n`th chosen target, locked in when the effect is
    /// created.
    Target(usize),
    /// The effect's controller ("is dealt to you instead", Vassal's
    /// Duty).
    You,
    /// "Choose a creature or planeswalker you control. All damage ... is
    /// dealt to the chosen permanent instead (if it's still on the
    /// battlefield)." (Gideon's Sacrifice): chosen by the controller as
    /// the effect is created (stored effects only).
    ChosenCreatureOrPlaneswalker,
}

/// The event a replacement or prevention effect watches for (CR 614.1,
/// 615.1).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // card definitions in the pool, not a hot structure
pub enum Replaces {
    /// Damage a source matching `from` (any source if `None`) would deal to
    /// `to`; `combat` restricts to combat or noncombat damage. `from` is
    /// judged as an object: `This`, `Objects`, `Target`, `OtherThanTarget`
    /// (CR 609.7: the source of the damage).
    Damage {
        from: Option<Affects>,
        to: Affects,
        combat: Option<bool>,
    },
    /// Damage that would be dealt to `what` or dealt by it ("Prevent all
    /// combat damage that would be dealt to and dealt by enchanted
    /// creature", Gaseous Form). One effect: it applies once to damage a
    /// creature would deal to itself (CR 614.5).
    DamageToAndBy {
        what: Affects,
        combat: Option<bool>,
    },
    /// A player would gain life.
    GainLife {
        whose: Who,
    },
    /// "If a spell or ability would cause its controller to gain life"
    /// (Rain of Gore): a player would gain life by a spell or ability
    /// they control (not by lifelink, CR 702.15b, a static ability).
    GainLifeByOwn,
    /// A player would lose life (CR 119.3), damage included, but not life
    /// paid as a cost: "If an opponent would lose life during your turn,
    /// they lose twice that much life instead." (Bloodletter of
    /// Aclazotz).
    LoseLife {
        whose: Who,
    },
    /// A player would draw a card; `library_empty` requires an empty
    /// library (Laboratory Maniac); `except_first`: not the first card
    /// the player draws in each of their draw steps (Bard, King of Dale).
    Draw {
        whose: Who,
        library_empty: bool,
        #[serde(default)]
        except_first: bool,
        /// "Until end of turn, if target player would draw a card, ..."
        /// (Plagiarize): only the spell's `n`th target (a stored effect,
        /// locked to it as it is created, CR 611.2c).
        #[serde(default)]
        target: Option<u8>,
    },
    /// A player would draw one or more cards: one event for each
    /// instruction to draw (CR 121.2), "you draw that many cards plus one
    /// instead" (Quantum Riddler).
    DrawMany {
        whose: Who,
    },
    /// A player would mill one or more cards (CR 701.13): one event for
    /// each instruction to mill, "they mill that many cards plus four
    /// instead" (The Water Crystal), "twice that many" (Bruvac).
    Mill {
        whose: Who,
    },
    /// A permanent matching `what` would connive (CR 701.50) or explore
    /// (CR 701.44): `Replacement::First`'s effects happen, then it does
    /// (Leader, Super-Genius; Twists and Turns).
    Connive {
        what: ObjFilter,
    },
    Explore {
        what: ObjFilter,
    },
    /// A card would be put into a graveyard owned by `whose`, from anywhere
    /// or only from the battlefield; a token too for `Who::Any` or with
    /// `tokens` ("If a card or token would be put into your graveyard from
    /// anywhere", Festival of Embers; a token isn't a card, CR 108.2).
    ToGraveyard {
        whose: Who,
        from_battlefield: bool,
        #[serde(default)]
        tokens: bool,
        /// "If a card you didn't control would be put into ..." (Valgavoth,
        /// Terror Eater): not a card the replacement's controller controls
        /// as it moves (a card in a hand or library is its owner's, CR
        /// 108.4a; a spell its caster's, a permanent its controller's).
        #[serde(default)]
        not_yours: bool,
        /// "If a card would be put into enchanted player's graveyard from
        /// anywhere" (Wheel of Sun and Moon): only the owner the source
        /// Aura enchants.
        #[serde(default)]
        enchanted: bool,
    },
    /// A card matching the filter (judged as it is, in whatever zone)
    /// would be put into a graveyard from anywhere: "If an instant or
    /// sorcery card would be put into a graveyard from anywhere, exile it
    /// instead." (Dryad Militant).
    FilteredToGraveyard {
        filter: ObjFilter,
    },
    /// The ability's own card would be put into a graveyard from anywhere
    /// (Progenitus): the ability functions in every zone (CR 113.6b).
    ThisToGraveyard,
    /// The ability's controller would flip one or more coins (CR 705):
    /// one instruction's flips (`Replacement::WinFirstFlips`).
    FlipCoins,
    /// The ability's controller would proliferate (CR 701.27): "If you
    /// would proliferate, proliferate twice instead." (Tekuthal, Inquiry
    /// Dominus; `Replacement::Double`).
    Proliferate,
    /// A player would begin an extra turn (CR 500.7): "If a player would
    /// begin an extra turn, that player skips that turn instead." (Ugin's
    /// Nexus; `Replacement::SkipDraw`, the turn skipped).
    BeginExtraTurn,
    /// +1/+1 counters would be put on a permanent matching `on`, including
    /// as it enters (CR 122.6).
    PlusCounters {
        on: ObjFilter,
        /// "If you would put one or more +1/+1 counters on ..." (Prairie
        /// Dog): only the replacement's controller's putting (as
        /// `CountersBy::You`).
        #[serde(default)]
        you: bool,
    },
    /// Counters of any kind would be put on a permanent matching `on`,
    /// including as it enters (CR 122.6): "If one or more counters would
    /// be put on ..." (`by` says whose putting counts).
    AnyCounters {
        on: ObjFilter,
        by: CountersBy,
        /// Only counters of this kind ("If you would put one or more
        /// charge counters on an artifact you control, put twice that
        /// many charge counters on that artifact instead.", Lt. Cmdr.
        /// Geordi La Forge).
        #[serde(default)]
        kind: Option<CounterKind>,
    },
    /// A permanent would be destroyed (CR 701.7); regeneration shields
    /// (CR 701.15) replace this.
    Destroy {
        to: Affects,
    },
    /// A creature would die ("If that creature would die this turn, exile
    /// it instead").
    Dies {
        to: Affects,
    },
    /// How this permanent itself enters the battlefield (CR 614.1c).
    Enters,
    /// How another permanent matching the filter enters ("Each Dragon you
    /// control enters with an additional +1/+1 counter on it", CR
    /// 614.1c), judged by its card as it enters, under the controller it
    /// will have.
    OthersEnter {
        what: ObjFilter,
    },
    /// A permanent matching the filter would enter and it wasn't cast
    /// ("If a nontoken creature would enter and it wasn't cast, exile it
    /// instead.", Containment Priest; CR 614.1c): it enters other than as
    /// a resolving permanent spell, judged by its card as it would enter.
    EntersUncast {
        what: ObjFilter,
    },
    /// One or more tokens (`creature`: creature tokens; `artifact`:
    /// artifact tokens) would be created under the controller's control
    /// (CR 111.1, 614.1a). `effect` prints the older "If an effect would
    /// create ...", `you` "If you would create ..." (rendering only).
    CreateTokens {
        creature: bool,
        effect: bool,
        artifact: bool,
        you: bool,
        /// "If you would create one or more Treasure tokens" (Xorn): only
        /// Treasure tokens are covered.
        #[serde(default)]
        treasure: bool,
    },
    /// A permanent matching `what` would produce mana as it is tapped for
    /// mana by a mana ability with {T} in its cost (CR 106.12, 605.1a):
    /// "If you tap a permanent for mana, it produces three times as much
    /// of that mana instead." (Nyxbloom Ancient; `Replacement::Double`,
    /// `Replacement::Triple`). Only the permanent's own mana is
    /// multiplied, not what triggered mana abilities add; several multiply
    /// together.
    TappedForMana {
        what: ObjFilter,
    },
}

/// Whose putting counters a counter replacement applies to
/// (`Replaces::AnyCounters`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum CountersBy {
    /// "If one or more counters would be put on ...": any.
    Any,
    /// "If an effect would put one or more counters on ...": an effect's
    /// (not a cost's, CR 122.6).
    Effect,
    /// "If you would put one or more counters on ...": the replacement's
    /// controller's spells, abilities, and costs.
    You,
    /// "If you would put one or more counters on a permanent or player"
    /// (Innkeeper's Talent): as `You`, and the counters the controller
    /// gives players too (poison and energy; doubling only).
    YouOrPlayers,
    /// "If an opponent would put one or more counters on a permanent or
    /// player" (Vorinclex, Monstrous Raider): the replacement's
    /// controller's opponents' putting, players' counters too (halving
    /// only).
    OpponentsOrPlayers,
}

/// `Effect::CollectEvidence`'s "collect evidence X": X chosen as it
/// happens (CR 107.3, 701.59a).
pub const COLLECT_EVIDENCE_X: u32 = u32::MAX;

/// `Effect::PayEnergy`'s "any amount of {E}".
pub const PAY_ANY_ENERGY: u32 = u32::MAX;
impl Affects {
    fn fill_chosen(&mut self, chosen: crate::state::Chosen) {
        match self {
            Affects::Objects(f)
            | Affects::YouAnd(f)
            | Affects::OpponentsAnd(f)
            | Affects::OtherThanTarget(f, _)
            | Affects::Chosen(f)
            | Affects::Except(f)
                if f.chosen =>
            {
                *f = f.with_chosen(chosen);
            }
            _ => {}
        }
    }
}

impl Replaces {
    /// The damage event's filters with "of the color of your choice" filled
    /// in from the choice made as the effect was created (CR 608.2d).
    pub fn fill_chosen(&mut self, chosen: crate::state::Chosen) {
        match self {
            Replaces::Damage { from, to, .. } => {
                if let Some(f) = from {
                    f.fill_chosen(chosen);
                }
                to.fill_chosen(chosen);
            }
            Replaces::DamageToAndBy { what, .. } => what.fill_chosen(chosen),
            _ => {}
        }
    }
}

/// What happens instead.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Replacement {
    /// Prevent all of the damage, or the player gains no life.
    Prevent,
    /// "If damage would be dealt to Wolverine, instead that damage is
    /// dealt, but all other damage already dealt to him is healed."
    /// (CR 614.1a): the damage marked on the permanent is removed, then
    /// the damage is dealt.
    HealFirst,
    /// A shield: prevent the next N damage (CR 615.7); N is evaluated as
    /// the effect is created ("where X is the number of Clerics on the
    /// battlefield").
    PreventNext(Num),
    /// "If damage would be dealt to this creature, put that many +1/+1
    /// counters on it instead." (Phytohydra), "If Szadek would deal combat
    /// damage to a player, instead put that many +1/+1 counters on Szadek
    /// and that player mills that many cards." (CR 614.1a): the damage
    /// isn't dealt and the ability's `then` effects happen instead, their
    /// "that many" the damage. Not a prevention, so it replaces damage that
    /// can't be prevented too (Phytohydra's ruling).
    DamageInstead,
    /// Double the damage or life.
    Double,
    /// "The first time you flip one or more coins each turn, those coins
    /// come up heads and you win those flips." (Edgar, King of Figaro; CR
    /// 705, 614.1a): only the controller's first coin-flipping
    /// instruction of the turn (`TurnEvent::CoinFlips`).
    WinFirstFlips,
    /// "If you would flip a coin, instead flip two coins and ignore one."
    /// (Krark's Thumb; CR 705.3): each coin its controller flips is two,
    /// one of them kept. Each such ability doubles the coins again; the
    /// engine keeps a winning (heads) coin if there is one.
    FlipTwoIgnoreOne,
    /// "three times that many of those tokens are created instead" (Ojer
    /// Taq, CR 614.1a); for damage, "it deals triple that damage instead"
    /// (City on Fire).
    Triple,
    /// "it deals triple that damage to that permanent or player instead"
    /// (Fiery Emancipation): `Triple` for damage, worded with the
    /// recipient (rendering only).
    TripleToThat,
    /// "it deals half that damage, rounded down, to that permanent or
    /// player instead" (Ghosts of the Innocent, CR 614.1a).
    HalfDown,
    /// "prevent half that damage, rounded up" (Gisela, Blade of
    /// Goldnight; CR 615.1): a prevention of the larger half of each
    /// damage event, nothing of damage that can't be prevented.
    PreventHalfUp,
    /// "prevent all but 1 of that damage" (Temple Altisaur, CR 615.1):
    /// a damage event of more than `n` becomes `n`.
    PreventAllBut(u32),
    /// "If an opponent would gain life, that player loses that much life
    /// instead." (Tainted Remedy, CR 614.1a).
    LoseInstead,
    /// "instead that player skips that draw and you draw a card" (Notion
    /// Thief, CR 614.1a, 614.10): the replacement's controller draws
    /// instead.
    StealDraw,
    /// "If you would draw a card, instead reveal the top three cards of
    /// your library. ..." (Sages of the Anima, CR 614.1a): the draw
    /// doesn't happen and the ability's effects do instead. `late`
    /// prints "instead" after the first sentence ("..., look at the top
    /// three cards of your library instead.", Tomorrow, Azami's Familiar;
    /// rendering only).
    DrawEffects { late: bool },
    /// That many plus one counters; that much life plus 1.
    PlusOne,
    /// "that many -1/-1 counters minus one are put on it instead" (Vizier
    /// of Remedies): counters only, none from one.
    MinusOne,
    /// "those tokens plus a 1/1 green Frog creature token are created
    /// instead" (Quina); `that_many`: "plus that many ... tokens"
    /// (Chatterfang).
    PlusToken { token: CardRef, that_many: bool },
    /// "that many 5/5 red Dragon creature tokens with flying are created
    /// instead" (Draconic Visitor): the tokens the event covers become as
    /// many of this token.
    TokensInstead { token: CardRef },
    /// "The first time you would create one or more tokens each turn, you
    /// may instead create that many tokens that are copies of enchanted
    /// permanent." (Moonlit Meditation): only the controller's first
    /// token-creating event of the turn (`TurnEvent::TokenEvents`), and
    /// only if they choose; the tokens become copies of what the source is
    /// attached to. `creature`: "As long as this Equipment is attached to
    /// a creature, ... copies of equipped creature" (Mirrormind Crown).
    CopiesOfAttached { creature: bool },
    /// "it deals that much damage plus 2 instead" (Torbran); `to_that`
    /// prints "to that permanent or player" after it (rendering only).
    PlusN { n: u32, to_that: bool },
    /// "instead it deals that much damage plus X, where X is Hawkeye's
    /// power": `n` (the source card's count) evaluated as the damage would
    /// be dealt.
    PlusCount(Num),
    /// "If a red source you control would deal an amount of noncombat
    /// damage less than Ojer Axonil's power to an opponent, that source
    /// deals damage equal to Ojer Axonil's power instead." (CR 614.1a):
    /// applies only to damage less than `n` (the source card's count,
    /// evaluated as the damage would be dealt), which becomes `n`.
    RaiseTo(Num),
    /// Put the card into this zone instead.
    Instead(crate::state::Zone),
    /// Reveal the card and shuffle it into its owner's library instead
    /// (Darksteel Colossus).
    ShuffleIntoLibrary,
    /// Put the card on top (`top`) or the bottom of its owner's library
    /// instead ("If this creature would die, put it on top of its owner's
    /// library instead.", Gravebane Zombie; Nissa's Chosen).
    IntoLibrary { top: bool },
    /// Draw two cards instead of one.
    DrawTwo,
    /// "instead you draw a card, then that creature connives": the
    /// ability's effects, then the event (connive and explore).
    First,
    /// "Lands you control enter untapped." (Spelunking): the permanent
    /// enters untapped, however it would enter tapped (its controller
    /// orders the replacements so, CR 616.1; one put onto the
    /// battlefield tapped enters untapped, the card's ruling).
    EnterUntapped,
    /// The player wins the game instead.
    WinGame,
    /// "If you would draw a card while your library has no cards in it,
    /// skip that draw instead." (Living Conundrum, CR 614.10): the draw
    /// doesn't happen.
    SkipDraw,
    /// Enters tapped.
    EnterTapped,
    /// "If a creature you control would enter while you control an
    /// attacking creature, instead it enters tapped and attacking." (Kira
    /// Nerys, Firebrand; CR 506.3a, 508.4): it attacks what an attacking
    /// creature its controller controls attacks (the engine's choice for
    /// the player).
    EnterTappedAttacking,
    /// "This creature enters prepared." (CR 722.3a).
    EnterPrepared,
    /// "As this land enters, you may pay 3 life. If you don't, it enters
    /// tapped." (CR 614.12, 119.4): its controller is asked as it enters.
    EnterTappedUnlessPay(u32),
    /// "As this land enters, you may reveal a Mountain or Forest card
    /// from your hand. If you don't, this land enters tapped." (CR
    /// 614.12, 701.20a): its controller is asked as it enters if a card in
    /// their hand matches the pool's `filter`th filter (judged as printed).
    /// `or`: "This land enters tapped unless you revealed a Dragon card
    /// this way or you control a Dragon." (the pool's `or`th condition).
    EnterTappedUnlessReveal {
        filter: u16,
        or: Option<u16>,
        /// "As this land enters, you may behold a Jace. If you don't, this
        /// land enters tapped." (CR 701.69a): a matching permanent its
        /// controller controls counts too.
        #[serde(default)]
        behold: bool,
    },
    /// Enters tapped unless the pool's `n`th condition holds for its
    /// controller ("unless you control a planeswalker", CR 614.1d).
    EnterTappedUnless(u16),
    /// Enters with counters if the pool's `cond`th condition holds
    /// (bloodthirst, CR 702.54a).
    EnterWithCountersIf {
        cond: u16,
        kind: CounterKind,
        n: u32,
    },
    /// Enters with counters.
    EnterWithCounters { kind: CounterKind, n: Num },
    /// Its controller may have it enter with N more counters (unleash, CR
    /// 702.98a); with `haste`, if they don't, it has haste (riot, CR
    /// 702.136a).
    EnterWithCountersMay {
        kind: CounterKind,
        n: u32,
        haste: bool,
    },
    /// "This creature enters with your choice of a flying counter or a
    /// first strike counter on it" (CR 614.1c, 122.1b): its controller
    /// chooses one of `kinds` as it enters; with `cond` ("escapes with
    /// ..."), only while the pool's condition holds.
    EnterWithCounterChoice {
        kinds: [CounterKind; 2],
        cond: Option<u16>,
    },
    /// "This creature enters with your choice of two different counters
    /// on it from among menace, deathtouch, and lifelink." (Grimdancer,
    /// CR 614.1c): its controller chooses two of `kinds` as it enters.
    EnterWithTwoCountersOf { kinds: [CounterKind; 3] },
    /// Devour N (CR 702.82a): "As this object enters, you may sacrifice
    /// any number of [kind]s. This permanent enters with N times that many
    /// +1/+1 counters on it." (CR 702.82b: "devour artifact", "devour
    /// land"). What it devoured is noted (`GameState::enter_notes`).
    EnterDevour { kind: CardType, n: u32 },
    /// Amplify N (CR 702.38a): "As this object enters, reveal any number
    /// of cards from your hand that share a creature type with it. This
    /// permanent enters with N +1/+1 counters on it for each card revealed
    /// this way."
    EnterAmplify(u32),
    /// "As this enters, exile up to X creature cards from your graveyard.
    /// It enters with three +1/+1 counters on it for each creature card
    /// exiled this way." (Mimeoplasm, Revered One): X is the entering
    /// spell's; the cards, chosen one at a time, are linked to the
    /// permanent (CR 607.2a), `n` +1/+1 counters for each.
    EnterExileGraveyard { kind: CardType, n: u32 },
    /// "As this creature enters, mill four cards." (CR 614.1c, 614.12):
    /// the ability's `then` effects happen as it enters, the entering
    /// object their source (X is its spell's); `Effect::EntersWith` among
    /// them ("If you do, this creature enters with a +1/+1 counter on
    /// it.", "Shimatsu enters with that many +1/+1 counters on it.") adds
    /// to the counters it enters with.
    EnterDoing,
    /// "This enchantment enters under the control of an opponent of your
    /// choice." (Captive Audience; CR 614.1c, 614.12): its controller
    /// chooses an opponent as it enters, who controls it.
    EnterUnderOpponent,
    /// "Creatures you control enter as a copy of this creature." (Essence
    /// of the Wild; CR 614.1c, 707.2): the entering permanent enters as a
    /// copy of the replacement's source, or with `attached` of the
    /// permanent it is attached to ("... enter as a copy of enchanted
    /// creature", Infinite Reflection); nothing if that is gone.
    EnterAsCopy { attached: bool },
    /// "The next time one or more creatures or planeswalkers enter this
    /// turn, they enter as copies of the chosen creature." (Mystic
    /// Reflection; CR 614.1c, 707.2): in an effect a spell creates, the
    /// entering permanent enters as a copy of the spell's first target,
    /// locked in as the effect is created (`ReplacementEffect::redirect`);
    /// nothing if that permanent is gone.
    EnterAsCopyOfChosen,
    /// "If a creature would enter the battlefield under an opponent's
    /// control this turn, it enters under your control instead." (Gather
    /// Specimens; CR 614.1c): the replacement's controller controls it.
    EnterUnderYou,
    /// Tribute N (CR 702.104a): "As this creature enters, choose an
    /// opponent. That player may put an additional N +1/+1 counters on it
    /// as it enters." Paid, it is noted (`EnterNote::TributePaid`).
    EnterTribute(u32),
    /// Read ahead (CR 702.155a): "As this Saga enters, choose a number
    /// from one to the number of chapter abilities it has. It enters with
    /// a number of lore counters equal to the chosen number." Chapters
    /// below it don't trigger as it enters (702.155c).
    EnterReadAhead,
    /// CR 701.15a: instead of being destroyed, the permanent has all damage
    /// removed, is tapped, and leaves combat. A stored shield; used once.
    Regenerate,
    /// Damage that would be dealt to the controller is dealt to the
    /// permanent this Aura is attached to instead (Pariah).
    RedirectToAttached,
    /// "The next time ... would deal damage ..., prevent that damage": a
    /// shield that prevents all of one damage event, then is used up
    /// (CR 615.7). Stored effects only.
    PreventNextTime,
    /// "The next time damage would be dealt to target creature this turn,
    /// destroy that creature instead." (Kill-Suit Cultist): a one-use
    /// replacement of one damage event to a permanent (CR 614.1a).
    DestroyNextTime,
    /// The damage is dealt to `to` instead (CR 614.9): all of it, or the
    /// next `next` damage ("The next 1 damage that would be dealt to this
    /// creature this turn is dealt to target creature you control
    /// instead"). Stored effects only.
    Redirect { to: RedirectTo, next: Option<u32> },
    /// Umbra armor (CR 702.89a): instead of the enchanted permanent being
    /// destroyed, all damage is removed from it and this Aura is
    /// destroyed.
    UmbraArmor,
    /// "If another creature you control with a +1/+1 counter on it would
    /// be destroyed, instead remove all +1/+1 counters from it and all
    /// damage already dealt to it is healed." (`Dr. McCoy, Surly Surgeon`;
    /// CR 614.8): not regeneration, so it applies to a permanent that
    /// can't be regenerated, and the permanent isn't tapped or removed
    /// from combat.
    ShedCountersHeal,
}

/// A replacement or prevention effect (CR 614, 615), either a static
/// ability of a permanent or created by a resolving spell.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct ReplacementAbility {
    pub replaces: Replaces,
    pub replacement: Replacement,
    /// Effects that happen when this applies (CR 615.5): Phantom Tiger's
    /// "Remove a +1/+1 counter from it".
    pub then: Vec<Effect>,
    /// It applies only while the pool's condition holds for its
    /// controller ("Max speed — If a source you control would deal
    /// damage ...", CR 702.179f).
    #[serde(default)]
    pub condition: Option<u16>,
    /// "Prevent that damage and <do something> that many" (Gloom Surgeon,
    /// Protean Hydra): `then` is part of the replacement itself, so it
    /// happens even where the damage can't be prevented, and its "that
    /// many" is the damage the event would have dealt, not what was
    /// prevented (CR 615.12; "the damage prevented this way", CR 615.5,
    /// is the other wording).
    #[serde(default)]
    pub joined: bool,
    /// "you may prevent X of that damage" (Battletide Alchemist), "you
    /// may instead search your library ..." (Archmage Ascension): an
    /// optional replacement; its controller chooses whether it applies
    /// each time it would (CR 614.1, 616.1). Declined, it doesn't apply
    /// to that event.
    #[serde(default)]
    pub may: bool,
}

impl ReplacementAbility {
    pub fn is_prevention(&self) -> bool {
        matches!(
            self.replacement,
            Replacement::Prevent
                | Replacement::PreventNext(_)
                | Replacement::PreventNextTime
                | Replacement::PreventAllBut(_)
                | Replacement::PreventHalfUp
        ) && matches!(
            self.replaces,
            Replaces::Damage { .. } | Replaces::DamageToAndBy { .. }
        )
    }
}

/// What a triggered ability watches: its own source, or any object matching
/// a filter (judged relative to the source and its controller).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // filters grew; boxed nowhere else
pub enum TriggerObj {
    This,
    Filter(ObjFilter),
}

/// Event classes a trigger can watch (`TriggerSpec::watch_mask`, `Event::watch_bit`).
pub const WATCH_ZONE_CHANGE: u32 = 1;
pub const WATCH_STEP_BEGIN: u32 = 2;
pub const WATCH_ATTACK: u32 = 4;
pub const WATCH_BLOCK: u32 = 8;
pub const WATCH_DAMAGE: u32 = 16;
pub const WATCH_LIFE_CHANGE: u32 = 32;
pub const WATCH_CAST: u32 = 64;
pub const WATCH_TARGETED: u32 = 128;
pub const WATCH_TAP: u32 = 256;
pub const WATCH_FACE_UP: u32 = 512;
pub const WATCH_DRAW: u32 = 1024;
pub const WATCH_CYCLE: u32 = 2048;
pub const WATCH_DISCARD: u32 = 4096;
pub const WATCH_ATTACH: u32 = 8192;
pub const WATCH_ROLL: u32 = 16384;
/// Designation changes (day and night, CR 731).
pub const WATCH_DESIG: u32 = 32768;
/// Sacrifices (CR 701.21).
pub const WATCH_SACRIFICE: u32 = 65536;
/// Counters put on permanents (CR 122.1).
pub const WATCH_COUNTERS: u32 = 131_072;
/// Keyword actions and activations: scry and surveil, explore, transform,
/// activated abilities, tapping by an effect.
pub const WATCH_ACT: u32 = 262_144;
/// Triggered abilities put on the stack (CR 603.3).
pub const WATCH_TRIGGERED: u32 = 524_288;

/// Trigger conditions (CR 603.1). Each names the event and, where the
/// ability's text restricts it, which objects or players it watches.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum TriggerSpec {
    /// "When ~ enters" / "Whenever another creature enters".
    Enters(TriggerObj),
    /// A reflexive trigger's (CR 603.12, `Effect::Reflexive`): created by
    /// the effect itself, never by an event.
    Reflexive,
    /// "When ~ dies" / "Whenever a creature you control dies" (CR 700.4);
    /// also "is put into a graveyard from the battlefield" for
    /// noncreature permanents. A leaves-the-battlefield trigger: it looks
    /// back in time (CR 603.10).
    Dies(TriggerObj),
    /// "At the beginning of [whose] <step>".
    BeginningOfStep { step: crate::turn::Step, whose: Who },
    /// "At the beginning of the upkeep of enchanted creature's controller"
    /// (Curses and their kin): the step of the turn of whoever controls
    /// what the source is attached to, judged as the step begins. That
    /// permanent is the triggering object ("that creature"), its
    /// controller the triggering player ("that player").
    AttachedControllersStep(crate::turn::Step),
    /// "At the beginning of the chosen player's upkeep" (The Rack): the
    /// step of the player the source chose as it entered; that player is
    /// the triggering player ("that player").
    ChosenPlayersStep(crate::turn::Step),
    /// A delayed trigger's "at the beginning of their next upkeep"
    /// (Phytotitan): the next such step of the owner of the object it is
    /// about (or of the player it is about), once (CR 603.7).
    TheirNextStep(crate::turn::Step),
    /// A delayed trigger's "At the beginning of that turn's end step"
    /// after "Take an extra turn after this one." (Chance for Glory): the
    /// step of the extra turn the same resolution created last (CR 500.7),
    /// once; never if that turn is skipped (CR 500.11).
    ThatExtraTurnStep(crate::turn::Step),
    /// "Whenever ~ attacks" / "Whenever a creature you control attacks".
    Attacks(TriggerObj),
    /// "Whenever ~ attacks for the first time each turn": the attacking
    /// creature hadn't attacked before this turn (an additional combat
    /// phase, CR 500.8).
    AttacksFirstTime(TriggerObj),
    /// "Whenever ~ blocks".
    Blocks(TriggerObj),
    /// "Whenever this creature blocks two or more creatures" (Lairwatch
    /// Giant): once per declaration of blockers (CR 509.3a), when the
    /// blocker blocks at least this many attackers.
    BlocksMany(TriggerObj, u8),
    /// "Whenever one or more creatures block" (Tide of War; CR 509.1):
    /// once per declaration of blockers with any blocker, any player's;
    /// the controller is the triggering player.
    CreaturesBlock,
    /// "Whenever a creature you control attacks alone" (exalted, CR
    /// 506.5).
    AttacksAlone(TriggerObj),
    /// "Whenever a creature you control attacks a player alone" (CR
    /// 506.5): it is the only creature declared as an attacker, and it
    /// attacks a player (not a planeswalker or battle); that player is the
    /// triggering player.
    AttacksPlayerAlone(TriggerObj),
    /// "Whenever this creature becomes blocked" (once per combat).
    BecomesBlocked(TriggerObj),
    /// "Whenever you attack" (`min` 1), "Whenever you attack with three or
    /// more creatures" (`min` 3), and battalion's "Whenever this creature
    /// and at least two other creatures attack" (`this`, `min` 3): once
    /// per declaration of attackers by the controller (CR 508.1m), when
    /// at least `min` creatures (with `this`, the source among them)
    /// attack.
    AttacksWith { this: bool, min: u8 },
    /// "Whenever you attack with creatures with total power 12 or
    /// greater" (Desert Were-Worm): once per declaration of attackers by
    /// the controller (CR 508.1m) whose attackers' total power, as
    /// declared, is at least this.
    AttacksWithPower(u16),
    /// "Whenever a player attacks with three or more creatures" (CR
    /// 508.1m): once per declaration of attackers by a player matching
    /// `whose`, when at least `min` creatures attack; that player is the
    /// triggering player.
    PlayerAttacksWith { whose: Who, min: u8 },
    /// "Whenever this creature attacks and isn't blocked" (CR 509.1h): as
    /// blockers are declared, an attacking creature no creature blocks.
    AttacksUnblocked(TriggerObj),
    /// "Whenever this creature blocks or becomes blocked".
    BlocksOrBlocked(TriggerObj),
    /// "Whenever this creature attacks or blocks".
    AttacksOrBlocks(TriggerObj),
    /// "When this creature leaves the battlefield" (to any zone).
    Leaves(TriggerObj),
    /// "When the chosen creature leaves the battlefield, transform Zenos
    /// yae Galvus.": the permanent this object's earlier "choose a
    /// creature ..." chose (`GameState::chosen_links`).
    ChosenLeaves,
    /// "Whenever this creature or another creature you control leaves the
    /// battlefield without dying": to any zone but a graveyard (CR 700.4),
    /// judged as it last existed. `Batch` of it: "one or more ... leave
    /// the battlefield without dying".
    LeavesWithoutDying(TriggerObj),
    /// "When this creature is exiled from the battlefield while you're
    /// activating a craft ability" (Market Gnome): exiled as a craft
    /// cost's material (CR 702.167a; `GameState::craft_exiled`).
    ExiledWhileCrafting,
    /// "Whenever another nonland permanent you control is returned to its
    /// owner's hand": leaves the battlefield for a hand, judged as it last
    /// existed.
    ReturnedToHand(TriggerObj),
    /// "When that land dies or is put into exile" (earthbend's delayed
    /// trigger, CR 701.66a), "When enchanted permanent dies or is put into
    /// exile" (Kaya's Ghostform): leaves the battlefield for a graveyard or
    /// exile, judged as it last existed.
    DiesOrExiled(TriggerObj),
    /// "Whenever ~ deals combat damage to a player".
    DealsCombatDamageToPlayer(TriggerObj),
    /// "Whenever one or more creatures you control deal combat damage to a
    /// player", "... one or more Allies you control ..." (CR 510.2,
    /// 603.2c): once for each player dealt combat damage by matching
    /// creatures in one combat damage step; that player is the triggering
    /// player.
    CreaturesDealCombatDamage(ObjFilter),
    /// "Whenever one or more Heroes you control deal damage to a player"
    /// (CR 603.2c): any damage, once for each player dealt damage by
    /// matching creatures at once; that player is the triggering player.
    CreaturesDealDamage(ObjFilter),
    /// "Whenever a source you control deals noncombat damage to a creature
    /// equal to that creature's toughness" (Taii Wakeen, Perfect Shot):
    /// one damage event of exactly the creature's toughness as it is
    /// dealt; the creature is the triggering object.
    NoncombatDamageEqualToughness,
    /// "When one or more of your opponents are dealt combat damage during
    /// your turn" (Fblthp, Impossibly Lost; CR 603.2c): once for the
    /// combat damage dealt at once, during the controller's turn only with
    /// `your_turn`; the first such opponent is the triggering player.
    OpponentsDealtCombatDamage { your_turn: bool },
    /// "Whenever one or more creatures your opponents control are dealt
    /// excess noncombat damage" (Magmatic Galleon; CR 120.4a): noncombat
    /// damage beyond lethal damage given the damage already marked (1
    /// from a deathtouch source), once for the damage dealt at once.
    OpponentsCreaturesExcessNoncombat,
    /// "Whenever an instant or sorcery spell you control that targets only
    /// a single creature deals damage to that creature" (Imodane, the
    /// Pyrohammer): the resolving spell's targets are all that creature;
    /// the creature is the triggering object, the damage "that much".
    SingleTargetSpellDamage,
    /// "Whenever a source you control deals noncombat damage to an
    /// opponent" (`yours`), "Whenever an opponent is dealt noncombat
    /// damage", "Whenever one or more opponents are dealt noncombat damage"
    /// (`batch`: once for the damage dealt at once to each opponent). The
    /// opponent is the triggering player and the damage the trigger's
    /// amount ("that many").
    NoncombatDamageToOpponent { yours: bool, batch: bool },
    /// "Whenever an opponent is dealt damage" (War Elemental): combat or
    /// noncombat damage (CR 120.2) to an opponent, each event; the
    /// opponent is the triggering player and the damage the trigger's
    /// amount ("that many").
    OpponentDealtDamage,
    /// "Whenever ~ deals combat damage to a player or battle" (CR 310.6):
    /// the player dealt damage is the triggering player.
    DealsCombatDamageToPlayerOrBattle(TriggerObj),
    /// "Whenever ~ deals combat damage to a player or planeswalker": the
    /// player dealt damage, or the planeswalker's controller, is the
    /// triggering player.
    DealsCombatDamageToPlayerOrPlaneswalker(TriggerObj),
    /// "Whenever this creature attacks a battle" (CR 310.5, 508.1).
    AttacksBattle(TriggerObj),
    /// "Whenever Kaalia attacks an opponent" (CR 508.1): declared
    /// attacking a player other than the controller, not a planeswalker
    /// or battle; that player is the triggering player ("that opponent").
    AttacksOpponent(TriggerObj),
    /// "When you unlock this door" (CR 709.5h): the door of the Room
    /// whose half has this ability (0 left, 1 right, set by
    /// `CardPool::add_room_doors`) is unlocked, as it enters or later.
    UnlocksDoor { door: u8 },
    /// "Whenever you fully unlock a Room" (CR 709.5i).
    FullyUnlocks { whose: Who },
    /// "Whenever you collect evidence" (CR 701.59).
    CollectsEvidence { whose: Who },
    /// "Whenever you manifest dread" (CR 701.62): the card put into the
    /// graveyard this way, if any, is the triggering object.
    ManifestsDread { whose: Who },
    /// "Whenever you discover" (CR 701.57): the value discovered is the
    /// trigger's amount ("discover again for the same value").
    Discovers { whose: Who },
    /// "Whenever you give a gift" (CR 702.174).
    GivesGift { whose: Who },
    /// "Whenever you solve a Case" (CR 719.3a): a Case the player controls
    /// becomes solved.
    SolvesCase { whose: Who },
    /// "Whenever you forage" (CR 701.61).
    Forages { whose: Who },
    /// "Whenever you face a dilemma": the player chose one or more modes
    /// for a spell or ability (the set's rule; Melkotian Adjudicator's
    /// rulings: once however many modes, not for no mode, whether or not
    /// the spell or ability then resolves).
    FacesDilemma { whose: Who },
    /// "Whenever you play a land" (CR 305.1; not a land put onto the
    /// battlefield otherwise), `from`: "a land from exile", "from anywhere
    /// other than your hand". The land is the triggering object, its
    /// player the triggering player.
    PlaysLand { whose: Who, from: SpellFrom },
    /// The per-permanent form of "Whenever you untap one or more
    /// permanents during your untap step" (CR 502.3, `Batch` of it): a
    /// permanent the controller controls untaps during their untap step.
    UntapsDuringUntapStep,
    /// "Whenever you cast a spell you don't own" (CR 108.3: a card of
    /// another player's, cast from exile or wherever a permission allows):
    /// the spell is the triggering object.
    CastsNotOwned { whose: Who },
    /// "Whenever you're dealt combat damage" (`combat`), "Whenever
    /// enchanted player is dealt damage" (`enchanted`: the player the
    /// source, a Curse, is attached to; otherwise its controller): once
    /// per damage event to that player, who is the triggering player, the
    /// damage the trigger's amount.
    PlayerDealtDamage { enchanted: bool, combat: bool },
    /// "Whenever an opponent searches their library" (CR 701.19): once
    /// per search a player matching `whose` makes of their own library,
    /// whatever it finds; that player is the triggering player.
    Searches { whose: Who },
    /// "Whenever you commit a crime" (CR 700.13), `your_turn`: "...
    /// during your turn". The controller is the triggering player.
    CommitsCrime { your_turn: bool },
    /// "Whenever an opponent gains control of a permanent from you" (CR
    /// 613.1b): a permanent the controller controlled comes under an
    /// opponent's control. It is the triggering object; the opponent is
    /// the triggering player.
    OpponentGainsControl,
    /// "When you lose control of that Equipment this turn" (a delayed
    /// trigger about it; Stolen Uniform): the object it is about comes
    /// under another player's control (CR 613.1b; the control effect
    /// ending, or another one). Triggers once.
    YouLoseControl(TriggerObj),
    /// "Whenever you gain life".
    GainsLife { whose: Who },
    /// "Whenever an opponent loses life", "Whenever a player loses life"
    /// (CR 119.3): once per life-losing event, damage included; the player
    /// is the triggering player and the amount lost the trigger's amount
    /// ("that much").
    LosesLife { whose: Who },
    /// "Whenever you gain life for the first time each turn": the life
    /// gain event that starts the player's life gained this turn.
    GainsLifeFirst { whose: Who },
    /// "Whenever you lose life for the first time each turn" (CR 119.3):
    /// the life-losing event that starts the player's life lost this turn;
    /// the amount lost is the trigger's amount.
    LosesLifeFirst { whose: Who },
    /// "Whenever you surveil for the first time each turn" (Whispering
    /// Snitch, CR 701.25c): the surveil instruction that starts the
    /// player's surveils this turn (`TurnEvent::Surveilled`).
    SurveilsFirst { whose: Who },
    /// "Whenever you roll one or more dice" (CR 706): once per
    /// instruction to roll, not per die.
    RollsDice { whose: Who },
    /// "When you roll a natural 20" (Critical Hit; CR 706.2): a die roll
    /// whose result, before any modifier, is `result`.
    RollsNatural { whose: Who, result: u8 },
    /// "Whenever you win a coin flip" (CR 705.2).
    WinsFlip { whose: Who },
    /// "Whenever you cast a spell"; `noncreature` or `instant_or_sorcery`
    /// restrict it. `or_copy` is magecraft's "Whenever you cast or copy an
    /// instant or sorcery spell" (CR 207.2c): a copy of a spell made on
    /// the stack triggers it too (CR 707.10, `Event::SpellCopied`).
    CastsSpell {
        whose: Who,
        noncreature: bool,
        instant_or_sorcery: bool,
        or_copy: bool,
    },
    /// "When ~ becomes the target of a spell or ability" (CR 115.4?; Phantasmal
    /// Image).
    BecomesTarget(TriggerObj),
    /// "Whenever a creature without flanking blocks this creature": the
    /// blocker is the triggering object.
    BlockedBy(ObjFilter),
    /// "Whenever this creature blocks a creature" (CR 509.3b), "becomes
    /// blocked by a creature" (CR 509.3d), or "blocks or becomes blocked
    /// by a creature": once per blocking pair, so once for each attacker
    /// it blocks or each creature blocking it. The other creature of the
    /// pair, which must match `other`, is the triggering object ("that
    /// creature").
    BlockPair {
        what: TriggerObj,
        other: ObjFilter,
        blocks: bool,
        blocked: bool,
        /// "blocks or becomes blocked by one or more Orcs": once for the
        /// declaration, on the first matching pair, not once per pair.
        #[serde(default)]
        any: bool,
    },
    /// Ward (CR 702.21a): "Whenever this permanent becomes the target of a
    /// spell or ability an opponent controls"; the spell or ability is the
    /// triggering object.
    TargetedByOpponent,
    /// "Whenever a player or permanent becomes the target of an ability
    /// you control" (Loki, God of Mischief): an activated or triggered
    /// ability its controller controls targets a permanent (the
    /// triggering object) or a player (the triggering player).
    TargetedByYourAbility,
    /// "Whenever this creature becomes the target of a spell or ability
    /// for the first time each turn" (Shimmering Glasskite): any
    /// controller's; the spell or ability is the triggering object. The
    /// compiler limits it to once each turn (`TurnLimit::Triggers(1)`),
    /// which is the same thing.
    TargetedFirstTime,
    /// Valiant (CR 207.2c): "Whenever this creature becomes the target
    /// of a spell or ability you control for the first time each turn":
    /// the spell or ability is the triggering object.
    TargetedByYouFirstTime,
    /// "Whenever an Aura becomes attached to this creature" (CR 701.3a,
    /// 303.4): the object attached, which must match, is the triggering
    /// object.
    BecomesAttachedTo(ObjFilter),
    /// "Whenever an Aura you control becomes attached to a nonland
    /// permanent an opponent controls with mana value less than or equal
    /// to that Aura's mana value" (Eriette, the Beguiler; CR 701.3a,
    /// 303.4): `aura` the object attached, `to` the permanent it becomes
    /// attached to, which is the triggering object; with
    /// `mv_at_most_aura`, that permanent's mana value is at most the
    /// Aura's.
    AuraAttachedTo {
        aura: ObjFilter,
        to: ObjFilter,
        mv_at_most_aura: bool,
    },
    /// "Whenever this creature becomes tapped".
    BecomesTapped(TriggerObj),
    /// "Whenever Agent Maria Hill becomes tapped to pay a teamwork cost".
    TappedForTeamwork(TriggerObj),
    /// "Whenever this creature becomes untapped" (inspired).
    BecomesUntapped(TriggerObj),
    /// "Whenever this creature is dealt damage" (enrage); the damaged
    /// object is the triggering object.
    DealtDamage(TriggerObj),
    /// "Whenever this creature is dealt 3 or more damage": one damage event
    /// of at least that much (damage dealt at different times doesn't add
    /// up).
    DealtDamageAtLeast(TriggerObj, u32),
    /// "Whenever this creature is dealt combat damage" (CR 510.2).
    DealtCombatDamage(TriggerObj),
    /// "Whenever Spinneret and Spiderling deals 4 or more damage": one
    /// damage event of at least that much from a matching source, to any
    /// one recipient (damage to different recipients doesn't add up). The
    /// recipient, a permanent or a player, is the triggering object or
    /// player.
    DealsDamageAtLeast(TriggerObj, u32),
    /// "Whenever this creature deals 6 or more damage to an opponent"
    /// (`this`, Deus of Calamity), "Whenever an opponent is dealt 3 or more
    /// damage by a single source" (Pain Magnification): one damage event
    /// of at least `n` to an opponent of the controller (from the source
    /// itself with `this`); that opponent is the triggering player.
    OpponentDealtAtLeast { this: bool, n: u32 },
    /// "When it dies under your control this turn" (a delayed trigger,
    /// CR 603.7c): the object it is about dies while its controller, as it
    /// last existed, is the delayed trigger's controller.
    DiesUnderYourControl,
    /// "When target creature is put into your graveyard this turn" (a
    /// delayed trigger, CR 603.7c; Saffi Eriksdotter): the object it is
    /// about dies and its owner is the delayed trigger's controller (a
    /// card goes to its owner's graveyard, CR 400.3).
    DiesToYourGraveyard,
    /// "Whenever this creature deals damage to a creature / an opponent /
    /// a player": the damaged creature (or player) is the triggering
    /// object (player); `combat` only for combat damage.
    DealsDamage {
        what: TriggerObj,
        to: DamageTo,
        combat: bool,
    },
    /// "Whenever this creature deals damage to a Vampire", "to a Goblin or
    /// Orc": the damaged permanent, which must match `filter`, is the
    /// triggering object ("that creature").
    DealsDamageTo { what: TriggerObj, filter: ObjFilter },
    /// "Whenever you cast an artifact spell", "a multicolored spell", "a
    /// Spirit or Arcane spell": the spell matches the filter.
    CastsFiltered {
        whose: Who,
        filter: ObjFilter,
        /// "... spell from your hand" (Lilah, Undefeated Slickshot): only
        /// a spell cast from there.
        #[serde(default)]
        from: SpellFrom,
    },
    /// "When this creature is turned face up", "Whenever a permanent is
    /// turned face up" (CR 708.8), the permanent judged face up.
    TurnedFaceUp(TriggerObj),
    /// "Whenever you draw your second card each turn": the `n`th card a
    /// player draws in a turn; with `or_next`, "your first or second card
    /// each turn" (Lady Octopus), the `n`th or the next.
    DrawsNth {
        whose: Who,
        n: u8,
        #[serde(default)]
        or_next: bool,
    },
    /// "When this creature exploits a creature" (CR 702.110): queued by
    /// the exploit trigger itself, never by an event.
    Exploits,
    /// "When this card becomes plotted" (CR 702.170): queued as the card
    /// is plotted, from exile, never by an event.
    BecomesPlotted,
    /// "Whenever you foretell a card" (CR 702.143a): queued as its
    /// controller foretells a card, never by an event.
    Foretells,
    /// "When you cycle this card" (`this`; CR 702.29d: it triggers from
    /// the graveyard the card was discarded to), "Whenever you cycle a
    /// card", "Whenever you cycle or discard a card" (`or_discard`: once
    /// per card discarded, cycling being a discard, CR 702.29a).
    /// `another` is wording only ("another card"): a permanent on the
    /// battlefield can't be the card cycled.
    Cycles {
        this: bool,
        another: bool,
        or_discard: bool,
    },
    /// "When you discard this card" (CR 701.9): triggers from the card
    /// itself as it is discarded, controlled by the discarding player.
    DiscardsThis,
    /// "When a spell or ability an opponent controls causes you to discard
    /// this card" (CR 701.9b): as `DiscardsThis`, only when the discard is
    /// made by the resolving spell or ability (the top of the stack) of
    /// another player's, as for `discarded by opponent enters`.
    DiscardedByOpponent,
    /// "When you cast this spell" (CR 603.2, 601.2i): triggers from the
    /// spell itself as it becomes cast, so it goes on the stack above the
    /// spell and resolves first; countering the spell doesn't stop it.
    /// "When you cast or cycle ~" is this and `Cycles { this }`.
    CastThis,
    /// "When you next cast an instant or sorcery spell this turn" (CR
    /// 603.7c): a delayed trigger on the inner event that triggers only
    /// the first time it happens, then ends.
    Next(Box<TriggerSpec>),
    /// "Whenever you sacrifice another Eldrazi" (CR 701.21a: only a
    /// permanent's controller sacrifices it): the sacrificed permanent,
    /// matching the filter as it is sacrificed, is the triggering object.
    Sacrifices(ObjFilter),
    /// "Whenever you cast your second spell each turn" and kin: the
    /// spell's place among the spells its caster cast this turn.
    CastsNth { whose: Who, nth: SpellOrdinal },
    /// "When this creature enters and whenever you cast ...", "When you
    /// cycle this card and when this creature dies": one ability with two
    /// trigger events.
    Either(Box<(TriggerSpec, TriggerSpec)>),
    /// "When you control no Islands" (a state trigger, CR 603.8): the
    /// pool's `n`th static condition, judged for the controller whenever a
    /// player would receive priority. It doesn't trigger again while the
    /// ability is waiting or on the stack.
    State(u16),
    /// "Whenever one or more artifacts you control enter": once for all
    /// the matching objects that enter together (CR 603.2c), the number
    /// of them being the trigger's amount ("that much"). Objects entering
    /// before the next time a player would receive priority count as
    /// together.
    EntersBatch(ObjFilter),
    /// "Whenever one or more other creatures you control die" (`dies`),
    /// "Whenever one or more permanents you control leave the
    /// battlefield": once for the matching objects leaving together (CR
    /// 603.2c), judged as they last existed (CR 603.10a); their number is
    /// the trigger's amount.
    LeavesBatch {
        filter: ObjFilter,
        dies: bool,
        /// The batch's amount is the total power of its objects as they
        /// last existed, not their number ("the total power of those
        /// creatures", The Skullspore Nexus).
        #[serde(default)]
        power: bool,
    },
    /// "Whenever day becomes night or night becomes day" (CR 731.2): not
    /// as it first becomes day.
    DayNight,
    /// "Whenever you sacrifice another permanent", "Whenever a player
    /// sacrifices a creature", "when you sacrifice it" (CR 701.21): the
    /// sacrificed permanent, judged as it is sacrificed (still on the
    /// battlefield), is the triggering object; `whose` is who sacrificed
    /// it, its controller (CR 701.21a).
    Sacrificed { what: TriggerObj, whose: Who },
    /// "Whenever you draw a card", "Whenever a player draws a card" (CR
    /// 121.2): once per card drawn. `except_first`: "except the first one
    /// they draw in each of their draw steps" (Orcish Bowmasters), not the
    /// active player's first card drawn in their draw step.
    Draws {
        whose: Who,
        #[serde(default)]
        except_first: bool,
        /// "Whenever enchanted opponent draws a card" (Psychic
        /// Possession): only the player the source is attached to.
        #[serde(default)]
        enchanted: bool,
        /// "Whenever you draw your first card during each of your draw
        /// steps" (Wiretapping): only the active player's first card
        /// drawn in their draw step.
        #[serde(default)]
        only_first: bool,
    },
    /// "Whenever a player discards a card", "Whenever you discard a
    /// creature card" (CR 701.9): once per card, judged as it is
    /// discarded (still in the hand); the card is the triggering object.
    Discards { whose: Who, filter: ObjFilter },
    /// "Whenever one or more cards leave your graveyard", "... creature
    /// cards ..." (CR 603.2c, 603.10a): once for the matching cards that
    /// leave the controller's graveyard together, however they leave;
    /// their number is the trigger's amount.
    LeavesGraveyard(ObjFilter),
    /// "Whenever a land card is put into your graveyard from anywhere":
    /// once per matching card its controller owns going to a graveyard,
    /// the card (as it was) the triggering object.
    PutIntoGraveyard(ObjFilter),
    /// "When Purity is put into a graveyard from anywhere" (CR 603.6a): the
    /// card itself goes to a graveyard from any zone; it triggers from the
    /// graveyard, controlled by the card's owner.
    ThisToGraveyard,
    /// "Whenever a creature is put into your graveyard from the
    /// battlefield": a matching permanent (as it last existed) its
    /// controller owns dies, whoever controlled it; the permanent the
    /// triggering object.
    PutIntoGraveyardFromBattlefield(ObjFilter),
    /// "Whenever a creature enters from your graveyard": a matching
    /// permanent that entered from its controller's graveyard (the
    /// source's controller's), the triggering object.
    EntersFromGraveyard(ObjFilter),
    /// "When this creature enters from a graveyard", "Whenever this
    /// creature or another permanent enters from a graveyard", "whenever a
    /// permanent you control enters from exile": a matching permanent put
    /// onto the battlefield from that zone (any player's graveyard; with
    /// `yours`, its owner's, the source's controller's: "this creature or
    /// another creature enters from your graveyard"), the triggering
    /// object. A permanent spell cast from there enters from the stack.
    EntersFrom {
        what: TriggerObj,
        zone: crate::state::Zone,
        yours: bool,
    },
    /// "Whenever one or more +1/+1 counters are put on this creature" (CR
    /// 122.1): once per instruction putting counters of that kind on it,
    /// however many.
    CountersPut { what: TriggerObj, kind: CounterKind },
    /// "When the fourth plan counter is put on this enchantment": counters
    /// of that kind put on the source take their number from below `n` to
    /// `n` or more.
    NthCounterPut { kind: CounterKind, n: u32 },
    /// "When the last time counter is removed from this card while it's
    /// exiled" (Riftmarked Knight): counters of that kind removed from the
    /// source leave none.
    LastCounterRemoved { kind: CounterKind },
    /// "Whenever a +1/+1 counter is removed from this creature" (Protean
    /// Hydra): once for each counter of that kind removed from a matching
    /// permanent (`CounterKind::Any`: of any kind), however they go (an
    /// effect, a cost, damage to a planeswalker, CR 704.5q). With
    /// `one_or_more`, "Whenever one or more loyalty counters are removed
    /// from Chandra" (Chandra, Fire Artisan): once per removal, their
    /// number the trigger's amount.
    CountersRemoved {
        what: TriggerObj,
        kind: CounterKind,
        one_or_more: bool,
    },
    /// The "one or more" form of a per-object trigger (CR 603.2c): "Whenever
    /// one or more creature cards are put into your graveyard from
    /// anywhere", "Whenever one or more creatures you control become
    /// tapped": once for the matching objects of events that happen
    /// together (before the next time a player would receive priority),
    /// their number the trigger's amount.
    Batch(Box<TriggerSpec>),
    /// The per-object form of a "one or more" trigger: "Whenever a card
    /// leaves your graveyard" (once for each card), "Whenever you put a
    /// +1/+1 counter on a creature you control" (the same as "one or more",
    /// in the older wording).
    Each(Box<TriggerSpec>),
    /// "At the beginning of the end step on your next turn" (a delayed
    /// trigger's step, `BeginningOfStep` of yours): not in the turn the
    /// delayed trigger was created.
    OnNextTurn(Box<TriggerSpec>),
    /// "Whenever you put one or more +1/+1 counters on a creature you
    /// control", "... counters on a Goblin, Orc, or Army you control"
    /// (`kind` `None`: any kind): once per permanent counters are put on
    /// by one instruction of a spell or ability its controller controls
    /// (CR 122.6); their number is the trigger's amount ("that many").
    YouPutCounters {
        what: TriggerObj,
        kind: Option<CounterKind>,
    },
    /// "Whenever you expend 4" (CR 700.14): as the controller spends their
    /// `n`th total mana to cast spells during a turn, judged as the spell
    /// that paid it becomes cast.
    Expends(u8),
    /// A Saga's chapter ability (CR 714.2): bit `n` set for chapter `n`
    /// ("I, II —" is bits 1 and 2, CR 714.2b). It triggers when lore
    /// counters put on the source take their number from below `n` to `n`
    /// or more (CR 714.2c), once for each chapter number so crossed.
    Chapter(u16),
    /// "When this Class becomes level 2" (CR 716.2c): the source becomes
    /// that stage of its card (`Effect::BecomeStage`).
    BecomesStage(u8),
    /// "Whenever you discard one or more cards" (CR 603.2c): once for the
    /// cards `whose` player discards together, their number the trigger's
    /// amount ("that many").
    DiscardsBatch { whose: Who },
    /// "Whenever you sacrifice one or more Foods" (CR 603.2c, 701.21):
    /// once for the matching permanents sacrificed together, their number
    /// the trigger's amount.
    SacrificesBatch(ObjFilter),
    /// "Whenever you attack with one or more Faeries" (CR 508.1m): once
    /// per declaration of attackers by the controller in which a matching
    /// creature attacks; with `player`, "Whenever you attack a player with
    /// one or more creatures with power 4 or greater", once for each
    /// player a matching creature attacks (that player is the triggering
    /// player). `min` (0 or 1 for "one or more"): "Whenever you attack
    /// with two or more Spiders", at least that many matching attackers.
    AttacksWithFilter {
        filter: ObjFilter,
        player: bool,
        #[serde(default)]
        min: u8,
        /// With `player`, "Whenever you attack a player or planeswalker
        /// with one or more creatures with power 1 or less" (Rigo,
        /// Streetwise Mentor): once for each player or planeswalker a
        /// matching creature attacks; a planeswalker's controller is the
        /// triggering player.
        #[serde(default)]
        planeswalkers: bool,
    },
    /// "Whenever this creature and at least one other Warrior attack"
    /// (Paired Tactician), "Whenever you attack with Merry and another
    /// legendary creature" (`another`): once per declaration of attackers
    /// (CR 508.1m) in which the source attacks with at least `min` other
    /// attackers matching the filter (judged for the source).
    AttacksWithOthers {
        filter: ObjFilter,
        min: u8,
        another: bool,
    },
    /// "Whenever one or more creatures attack you" (`whose` You),
    /// "Whenever one or more of your opponents are attacked" (`whose`
    /// Opponents), "... attack one of your opponents" (`each`): once per
    /// declaration of attackers (CR 508.1m) in which a creature attacks a
    /// matching player, whoever attacks; with `each`, once for each such
    /// player attacked. The player attacked (the first, without `each`) is
    /// the triggering player.
    PlayersAttacked { whose: Who, each: bool },
    /// "Whenever you gain or lose life" (CR 119.3, 119.9), `your_turn`:
    /// "... during your turn".
    GainsOrLosesLife { your_turn: bool },
    /// "Whenever you scry or surveil" (CR 701.22, 701.25): once per
    /// instruction to scry or surveil.
    ScriesOrSurveils,
    /// "Whenever you scry" (CR 701.22): once per instruction to scry, not
    /// surveil.
    Scries,
    /// "Whenever this creature saddles a Mount or crews a Vehicle" (CR
    /// 702.122b, 702.171c): it is tapped to pay a crew or saddle cost; the
    /// Mount or Vehicle is the triggering object ("that Mount or
    /// Vehicle").
    CrewsOrSaddles(TriggerObj),
    /// "Whenever this creature crews a Vehicle" (CR 702.122): as above,
    /// for a crew ability only.
    Crews(TriggerObj),
    /// "Whenever this creature becomes saddled for the first time each
    /// turn" (CR 702.171b: it stays saddled until the turn ends, so the
    /// first time is the only time).
    BecomesSaddled(TriggerObj),
    /// "Whenever a creature you control explores" (CR 701.44): the
    /// exploring creature is the triggering object. With `Some(true)`,
    /// "explores a land card" (it revealed a land card); `Some(false)`,
    /// "explores a nonland card" (a nonland card, or nothing, CR
    /// 701.44b).
    Explores(TriggerObj, Option<bool>),
    /// "Whenever you tap an untapped creature an opponent controls": a
    /// spell or ability the controller controls taps an untapped
    /// permanent matching the filter; it is the triggering object.
    YouTap(ObjFilter),
    /// "Whenever you activate an ability of a creature", "... an exhaust
    /// ability", "Whenever an opponent activates a loyalty ability" (CR
    /// 602.2): as an activated ability matching `kind` is activated by a
    /// player matching `whose` (the triggering player).
    Activates { whose: Who, kind: ActivationKind },
    /// "Whenever you activate a loyalty ability of a Chandra
    /// planeswalker" (`loyalty`), "... an ability of a Sarkhan
    /// planeswalker" (`planeswalker`: printed after the subtype), "... an
    /// ability of an Elemental": an activated ability (mana abilities
    /// included) whose source, as it is or last existed, has the subtype.
    /// The ability is the triggering object ("copy that ability").
    ActivatesOfSubtype {
        whose: Who,
        sub: Subtype,
        loyalty: bool,
        planeswalker: bool,
    },
    /// "Whenever this creature transforms into Ashling, Rimebound" (CR
    /// 701.27): the source transformed and now shows this ability's face.
    Transforms,
    /// "Whenever a permanent you control transforms into a non-Human
    /// creature", "When equipped creature transforms" (CR 701.27): a
    /// permanent matching `what` transforms; with `into`, only when it
    /// matches that filter afterwards (judged on the face it transformed
    /// into). The permanent is the triggering object.
    PermanentTransforms {
        what: TriggerObj,
        into: Option<Box<ObjFilter>>,
    },
    /// "Whenever a spell or ability you control counters a spell" (CR
    /// 701.5): a spell (not an ability) is countered by the resolving
    /// spell or ability, the top of the stack, whose controller matches
    /// `whose`. The countered spell is the triggering object, the
    /// counterer's controller the triggering player.
    CountersSpell { whose: Who },
    /// "Whenever you become the target of a spell" (`spells`), "... of a
    /// spell or ability an opponent controls" (CR 115.10): a spell or
    /// ability whose controller matches `whose` targets the source's
    /// controller. The spell or ability is the triggering object, its
    /// controller the triggering player.
    YouTargeted { whose: Who, spells: bool },
    /// "Whenever a creature you control attacking causes a triggered
    /// ability of that creature to trigger" (Firebender Ascension): as an
    /// ability of a creature the controller controls that triggers on
    /// that creature's attacking ("Whenever this creature attacks",
    /// firebending) is put on the stack (CR 603.3), so this one goes on
    /// above it. That ability is the triggering object ("copy that
    /// ability").
    AttackTriggersAbility,
    /// "Whenever you tap this creature for mana", "Whenever a player taps
    /// a land for mana", "Whenever an opponent taps a Mountain for mana"
    /// (CR 106.11a): a permanent matching `what`, controlled by a player
    /// matching `whose`, is tapped for mana by a mana ability (activated,
    /// or tapped by payment). Not a mana ability (CR 605.1b: it adds no
    /// mana), so it uses the stack. The permanent is the triggering
    /// object, its controller the triggering player ("that player").
    TapsForMana { what: TriggerObj, whose: Who },
    /// "When enchanted creature becomes the target of a spell" (`spells`),
    /// "Whenever a permanent you control becomes the target of a spell or
    /// ability an opponent controls" (`whose` Opponents): a matching
    /// permanent becomes a target of a spell (or, without `spells`, a spell
    /// or ability) whose controller matches `whose`. The targeted permanent
    /// is the triggering object, the spell's or ability's controller the
    /// triggering player.
    TargetedBy {
        what: TriggerObj,
        spells: bool,
        whose: Who,
        /// "Whenever a creature you control or a creature spell you
        /// control becomes the target of ..." (Surrak, Elusive Hunter): a
        /// spell on the stack matching the filter counts too.
        #[serde(default)]
        or_spell: bool,
        /// "... the target of an instant or sorcery spell", "... of an Aura
        /// spell" (with `spells`): the spell must match.
        #[serde(default)]
        spell: Option<Box<ObjFilter>>,
    },
    /// A keyword action (CR 701) or a like event happening once where it
    /// is performed (`Event::Acted`, surveil's `Event::Scried`): "Whenever
    /// you surveil", "Whenever you proliferate", "Whenever you get one or
    /// more {E}", "When this creature becomes monstrous". For an action of
    /// an object (`KeywordAction::of_object`) only the source's counts;
    /// otherwise the player performing it must match `whose`. That player
    /// is the triggering player, the number involved (energy gotten, the
    /// monstrosity's N) the trigger's amount.
    Acts { action: KeywordAction, whose: Who },
    /// "Whenever a creature attacks you" (`planeswalkers` false), "... you
    /// or a planeswalker you control" (CR 508.1): once for each matching
    /// attacker declared attacking the controller (or one of their
    /// planeswalkers), whoever controls it. The attacker is the triggering
    /// object, its controller the triggering player ("that creature's
    /// controller").
    AttacksYou {
        what: TriggerObj,
        planeswalkers: bool,
    },
    /// "Whenever a source an opponent controls deals damage to you",
    /// "Whenever a creature deals damage to you", "Whenever a source deals
    /// damage to this creature", "Whenever a source you control other than
    /// this artifact deals damage to an opponent": once per damage event
    /// (CR 120.3) from a source matching `from` (as it is, or as it last
    /// existed: a spell, a sacrificed permanent) to `to`; `combat`, combat
    /// damage only. The source is the triggering object ("it", "that
    /// source"); the triggering player is the damaged opponent for
    /// `DamageVictim::Opponent`, else the source's controller ("that
    /// source's controller", "that player"). The damage is the trigger's
    /// amount ("that many").
    SourceDealsDamage {
        from: ObjFilter,
        to: DamageVictim,
        combat: bool,
    },
    /// "Whenever this Equipment becomes attached to a creature"
    /// (`attached`), "Whenever this Equipment becomes unattached from a
    /// permanent" (CR 701.3): the source is attached, or stops being
    /// attached (moved to another permanent, unattached, or leaving the
    /// battlefield while attached, judged as it last existed). The
    /// permanent is the triggering object ("that creature", "that
    /// permanent").
    ThisAttachment { attached: bool },
    /// "When this card is put into your graveyard from your library"
    /// (Narcomoeba; `named`: "When Creeping Chill is put ...", wording
    /// only): the card itself goes to its owner's graveyard from that zone
    /// (CR 603.6a); it triggers from the graveyard, controlled by the
    /// card's owner.
    ThisToGraveyardFrom {
        from: crate::state::Zone,
        #[serde(default)]
        named: bool,
    },
    /// "When this card is put into your hand from your graveyard" (Golgari
    /// Brownscale): the card itself goes from its owner's graveyard to
    /// their hand (dredge, an effect); it triggers from the hand, the
    /// card being one all players saw (CR 603.10a), controlled by its
    /// owner.
    ThisToHandFromGraveyard,
    /// "Whenever a card is put into an opponent's graveyard from
    /// anywhere", "Whenever a creature card is put into your graveyard
    /// from your library" (`Batch` of it: "one or more ... cards"): a card
    /// matching the filter, judged as it is in the graveyard, goes to the
    /// graveyard of a player matching `whose` (its owner), from `from`
    /// (anywhere if `None`). The card is the triggering object, its owner
    /// the triggering player.
    PutIntoGraveyardFrom {
        filter: ObjFilter,
        whose: Who,
        from: Option<crate::state::Zone>,
    },
    /// "Whenever one or more cards are put into exile from graveyards
    /// and/or the battlefield", "... creatures you control and/or creature
    /// cards in your graveyard are put into exile" (`Batch` of it, CR
    /// 603.2c): an object put into exile from the battlefield matching
    /// `battlefield`, judged as it last existed (CR 603.10a), or from a
    /// graveyard matching `graveyard`, judged as the card was there, its
    /// owner standing for its controller ("in your graveyard"). With
    /// `cards`, a token isn't one (CR 111.1). The object in exile is the
    /// triggering object, its owner the triggering player.
    PutIntoExile {
        battlefield: Option<ObjFilter>,
        graveyard: Option<ObjFilter>,
        cards: bool,
    },
    /// "Whenever you or a permanent you control becomes the target of a
    /// spell or ability an opponent controls" (`and_or`, wording only: "you
    /// and/or at least one permanent you control"): once per spell or
    /// ability whose controller matches `whose` that targets the controller
    /// or a permanent they control, however many of them (CR 603.2c). The
    /// spell or ability is the triggering object, its controller the
    /// triggering player.
    YouOrYoursTargeted {
        whose: Who,
        #[serde(default)]
        and_or: bool,
        /// "you or another permanent you control" (Valkmira, Protector's
        /// Shield): the source itself doesn't count.
        #[serde(default)]
        another: bool,
    },
}

/// Who is dealt damage, for `TriggerSpec::SourceDealsDamage`.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum DamageVictim {
    /// The controller ("you").
    You,
    /// "you or a permanent you control".
    YouOrYours,
    /// The source of the ability ("this creature").
    This,
    /// "an opponent", "another player".
    Opponent,
    /// "enchanted player" (Curse of Stalked Prey): the player the source,
    /// a Curse, is attached to.
    EnchantedPlayer,
    /// "another player" (Night Dealings): any player but the controller.
    AnotherPlayer,
    /// No recipient named ("Whenever a noncreature source you control
    /// deals damage", Tamanoa): any player or permanent.
    Any,
}

/// What a `TriggerSpec::Acts` trigger watches.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum KeywordAction {
    /// Surveil (CR 701.25): once per instruction to surveil a number above
    /// 0 (CR 701.25c).
    Surveil,
    /// Proliferate (CR 701.27), once per time.
    Proliferate,
    /// Getting one or more {E} (CR 107.14, 122.1): once per instruction.
    GetEnergy,
    /// Becoming monstrous (CR 701.37b): the source's monstrosity resolves
    /// while it isn't monstrous.
    Monstrous,
    /// The four bending actions, as a player performs them (CR 701.67c,
    /// 701.66b, 702.189b, 701.65b; `TurnEvent::Waterbent` and the rest).
    Waterbend,
    Earthbend,
    Firebend,
    Airbend,
    /// "Whenever you waterbend, earthbend, firebend, or airbend" (Avatar
    /// Aang): any of the four; never an event's own action.
    AnyBend,
    /// "Whenever you exert a creature" (CR 701.43): the exerted creature
    /// is the triggering object.
    Exert,
    /// "Whenever you clash" (CR 701.23): each clashing player clashes;
    /// the trigger's amount is 1 if they won ("If you won, ..."), else 0.
    Clash,
    /// "Whenever you clash and win" (CR 701.23): a clash its player won.
    ClashWon,
    /// "Whenever an opponent shuffles their library", "Whenever a spell or
    /// ability causes a player to shuffle their library" (CR 701.24).
    Shuffle,
    /// "Whenever the Ring tempts you" (CR 701.54): the creature chosen as
    /// Ring-bearer, if any, is the triggering object (`Event::RingTempted`).
    RingTempts,
    /// "Whenever you choose a creature as your Ring-bearer" (CR 701.54a):
    /// the Ring tempted the player and they chose one (`Event::RingTempted`
    /// with a bearer); it is the triggering object.
    RingBearer,
    /// "Whenever a creature you control becomes renowned" (CR 702.112b):
    /// the creature is the triggering object, its controller the player.
    Renowned,
    /// "When this creature becomes renowned": the source only; an event's
    /// action is `Renowned`.
    RenownedThis,
    /// "Whenever this creature enlists a creature" (CR 702.154c): the
    /// source only.
    Enlists,
    /// "Whenever you complete a dungeon" (CR 309.7; `Event::CompletedDungeon`).
    CompletesDungeon,
    /// "Whenever you create a token" (CR 111.2; `Event::TokenCreated`):
    /// once per token, which is the triggering object.
    CreateToken,
    /// "Whenever you pay life" (CR 119.4): the life paid is the trigger's
    /// amount ("that many").
    PayLife,
    /// "Whenever a creature you control fights" (CR 701.14): each
    /// creature that fights is a triggering object, its controller the
    /// player.
    Fights,
    /// "Whenever a creature you control mutates" (CR 702.140d): the
    /// mutated permanent is the triggering object, its controller the
    /// player; the event's `n` is how many times it has mutated.
    Mutates,
    /// "Whenever this creature mutates": the source only; an event's
    /// action is `Mutates`.
    MutatesThis,
}

impl KeywordAction {
    /// The action is the source's own ("this creature becomes monstrous"),
    /// not a player's.
    pub fn of_object(self) -> bool {
        matches!(
            self,
            KeywordAction::Monstrous
                | KeywordAction::RenownedThis
                | KeywordAction::Enlists
                | KeywordAction::MutatesThis
        )
    }

    /// Whether a trigger on `self` sees an event of `action`: the same
    /// action, or any bending action for `AnyBend`.
    pub fn covers(self, action: KeywordAction) -> bool {
        self == action
            || (self == KeywordAction::RenownedThis && action == KeywordAction::Renowned)
            || (self == KeywordAction::MutatesThis && action == KeywordAction::Mutates)
            || (self == KeywordAction::AnyBend
                && matches!(
                    action,
                    KeywordAction::Waterbend
                        | KeywordAction::Earthbend
                        | KeywordAction::Firebend
                        | KeywordAction::Airbend
                ))
    }
}

/// An event about one object, counted per object each turn for
/// `Condition::FirstTime`.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ObjEvent {
    /// It became tapped (CR 701.26a).
    Tapped,
    /// Counters were put on it (CR 122.6), one event per instruction.
    CountersPut,
    /// Charge counters were put on it ("Whenever one or more charge
    /// counters are put on U.S.S. Enterprise-D for the first time each
    /// turn"), one event per instruction.
    ChargeCountersPut,
    /// +1/+1 counters were put on it ("Whenever one or more +1/+1
    /// counters are put on this creature for the first time each turn",
    /// Axgard Artisan), one event per instruction.
    PlusOneCountersPut,
}

/// The event whose triggers an `AbilityDef::TriggerAgain` with a cause
/// filter doubles: a permanent entering, a creature dying, a creature
/// attacking (CR 603.2d).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize, Default)]
pub enum TriggerCause {
    #[default]
    Enters,
    Dies,
    Attacks,
    /// "Creatures entering or dying don't cause abilities to trigger."
    /// (Hushbringer): either event.
    EntersOrDies,
    /// "If you gaining life causes a triggered ability of a permanent you
    /// control to trigger, that ability triggers an additional time." (Dr.
    /// Beverly Crusher): the ability's controller gaining life; no cause
    /// filter.
    YouGainLife,
}

impl TriggerCause {
    /// Whether an ability about `self` is about the event `kind` (one of
    /// `Enters`, `Dies`, `Attacks`).
    pub fn covers(self, kind: TriggerCause) -> bool {
        self == kind
            || (self == TriggerCause::EntersOrDies
                && matches!(kind, TriggerCause::Enters | TriggerCause::Dies))
    }
}

/// Which activated abilities a `TriggerSpec::Activates` trigger sees.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ActivationKind {
    /// "an ability of a creature": the source is a creature (mana
    /// abilities included, CR 605.3a).
    OfCreature,
    /// "an exhaust ability" (CR 702.177).
    Exhaust,
    /// "an ability of a source with the chosen name" (Kai Winn, Faithless
    /// Leader): the source's name, as it is or last existed, is the name
    /// the trigger's source chose as it entered.
    OfChosenName,
    /// "a loyalty ability" (CR 606.3).
    Loyalty,
    /// "a loyalty ability, if you removed two or more loyalty counters to
    /// activate it" (Way of the Mind Sculptor): a loyalty ability whose
    /// cost removed at least this many (−N, or −X with X that large).
    LoyaltyRemoving(u8),
    /// "a ninjutsu ability" (CR 702.49), the card's own or one a
    /// permanent gives it (Satoru Umezawa).
    Ninjutsu,
    /// "an ability that targets a creature or player" (Ertha Jo, Frontier
    /// Mentor): one of its targets, as activated, is a creature on the
    /// battlefield or a player. The ability itself, not its source, is the
    /// triggering object ("copy that ability").
    TargetsCreatureOrPlayer,
    /// "an exhaust ability that isn't a mana ability" (Pit Automaton's
    /// "When you next activate ..., copy it."): the ability itself is the
    /// triggering object.
    ExhaustNonMana,
    /// "an ability that isn't a mana ability" (Locus of Enlightenment's
    /// "Whenever you activate an ability that isn't a mana ability, copy
    /// it."; CR 605.1a): the ability itself is the triggering object.
    NonMana,
    /// "an ability of an artifact, creature, or land that isn't a mana
    /// ability" (Immolation Shaman): a non-mana ability whose source, on
    /// the battlefield as it is or as it last existed (sacrificed to pay
    /// the cost), has one of the `NONMANA_*` types in the mask; the
    /// `NONMANA_WORDING_*` bits pick the wording only. The ability is the
    /// triggering object ("copy that ability", Kurkesh).
    NonManaOf(u8),
    /// "a boast ability" (CR 702.142).
    Boast,
    /// "Whenever an ability of equipped creature is activated, if it isn't
    /// a mana ability" (Illusionist's Bracers): a non-mana ability of the
    /// creature the source is attached to, whoever activates it. The
    /// ability is the triggering object.
    OfEquippedNonMana,
}

/// `ActivationKind::NonManaOf`'s source types.
pub const NONMANA_ARTIFACT: u8 = 1;
pub const NONMANA_CREATURE: u8 = 2;
pub const NONMANA_LAND: u8 = 4;
/// "... on the battlefield, if it isn't a mana ability" (Harsh Mentor).
pub const NONMANA_WORDING_BATTLEFIELD: u8 = 8;
/// "..., if it isn't a mana ability" (Kurkesh, Onakke Ancient).
pub const NONMANA_WORDING_IF: u8 = 16;

/// Which of a player's spells this turn a cast trigger wants.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum SpellOrdinal {
    /// "your first spell each turn".
    First,
    /// "your second spell each turn".
    Second,
    /// "your third spell each turn".
    Third,
    /// "your third spell in a turn" (Vance's Blasting Cannons): `Third`
    /// in other words.
    ThirdInATurn,
    /// "a spell other than your first spell each turn".
    NotFirst,
    /// "a spell during your turn other than your first spell that turn"
    /// (Geralf, the Fleshwright).
    NotFirstOnOwnTurn,
    /// "your first spell during each opponent's turn".
    FirstOnOpponentsTurn,
    /// "a spell during an opponent's turn": any spell cast on another
    /// player's turn.
    OnOpponentsTurn,
    /// "an opponent casts a spell during their turn" (Sandswirl
    /// Wanderglyph): any spell cast on its caster's own turn.
    OnOwnTurn,
    /// "their first noncreature spell each turn": a noncreature spell, the
    /// first of its caster's noncreature spells this turn (counted by the
    /// trigger, not by `holds`).
    FirstNoncreature,
    /// "your first instant or sorcery spell each turn": the first of its
    /// caster's instant and sorcery spells this turn (counted by the
    /// trigger, not by `holds`).
    FirstInstantOrSorcery,
    /// "a spell from exile": any spell cast from exile (checked by the
    /// trigger, not by `holds`).
    FromExile,
    /// "a spell from a graveyard": any spell cast from a graveyard
    /// (River Kelpie; checked by the trigger, not by `holds`).
    FromGraveyard,
    /// "a spell from your graveyard": a spell its caster cast from their
    /// own graveyard (checked by the trigger, not by `holds`).
    FromYourGraveyard,
    /// "a spell from anywhere other than your hand": any spell not cast
    /// from its caster's hand (checked by the trigger, not by `holds`).
    NotFromHand,
    /// "a spell, if it's the first instant spell, the first sorcery
    /// spell, or the first Otter spell other than Alania you've cast this
    /// turn" (Alania, Divergent Storm): the first of its caster's instant
    /// spells this turn, or of their sorcery spells, or of their Otter
    /// spells not named like the source (counted by the trigger, not by
    /// `holds`).
    FirstInstantSorceryOrOtter,
}

impl SpellOrdinal {
    /// Whether the `n`th spell its caster cast this turn qualifies, cast
    /// on its caster's turn or not.
    pub fn holds(self, n: u8, own_turn: bool) -> bool {
        match self {
            SpellOrdinal::First
            | SpellOrdinal::FirstNoncreature
            | SpellOrdinal::FirstInstantOrSorcery => n == 1,
            SpellOrdinal::Second => n == 2,
            SpellOrdinal::Third | SpellOrdinal::ThirdInATurn => n == 3,
            SpellOrdinal::NotFirst => n >= 2,
            SpellOrdinal::NotFirstOnOwnTurn => n >= 2 && own_turn,
            SpellOrdinal::FirstOnOpponentsTurn => n == 1 && !own_turn,
            SpellOrdinal::OnOpponentsTurn => !own_turn,
            SpellOrdinal::OnOwnTurn => own_turn,
            SpellOrdinal::FromExile
            | SpellOrdinal::FromGraveyard
            | SpellOrdinal::FromYourGraveyard
            | SpellOrdinal::NotFromHand
            | SpellOrdinal::FirstInstantSorceryOrOtter => true,
        }
    }
}

/// What a damage trigger's damage must be dealt to.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum DamageTo {
    Any,
    Creature,
    Player,
    Opponent,
    /// "to that player": in a delayed trigger about a player ("Choose
    /// target opponent. Whenever a creature you control deals combat
    /// damage to that player this turn, ..."), that player only.
    ThatPlayer,
    /// "to a planeswalker" (Zagras, Thief of Heartbeats): the planeswalker
    /// is the triggering object ("that planeswalker").
    Planeswalker,
}

impl TriggerSpec {
    /// A trigger on a permanent entering the battlefield (alone or as one
    /// of two events): what Torpor Orb stops.
    pub fn is_enters(&self) -> bool {
        match self {
            TriggerSpec::Enters(_)
            | TriggerSpec::EntersBatch(_)
            | TriggerSpec::EntersFromGraveyard(_)
            | TriggerSpec::EntersFrom { .. } => true,
            TriggerSpec::Either(pair) => pair.0.is_enters() || pair.1.is_enters(),
            _ => false,
        }
    }

    /// Valiant's trigger, alone or as one of two events.
    pub fn is_valiant(&self) -> bool {
        match self {
            TriggerSpec::TargetedByYouFirstTime => true,
            TriggerSpec::Either(pair) => pair.0.is_valiant() || pair.1.is_valiant(),
            _ => false,
        }
    }

    /// "When you cycle this card", alone or as one of two events.
    pub fn cycles_this(&self) -> bool {
        match self {
            TriggerSpec::Cycles { this, .. } => *this,
            TriggerSpec::Either(pair) => pair.0.cycles_this() || pair.1.cycles_this(),
            _ => false,
        }
    }

    /// "When you discard this card", alone or as one of two events.
    pub fn discards_this(&self) -> bool {
        match self {
            TriggerSpec::DiscardsThis | TriggerSpec::DiscardedByOpponent => true,
            TriggerSpec::Either(pair) => pair.0.discards_this() || pair.1.discards_this(),
            _ => false,
        }
    }

    /// "Whenever you tap this creature for mana", alone or as one of two
    /// events.
    pub fn taps_for_mana(&self) -> bool {
        match self {
            TriggerSpec::TapsForMana { .. } => true,
            TriggerSpec::Either(pair) => pair.0.taps_for_mana() || pair.1.taps_for_mana(),
            _ => false,
        }
    }

    /// "When you cast this spell", alone or as one of two events.
    pub fn casts_this(&self) -> bool {
        match self {
            TriggerSpec::CastThis => true,
            TriggerSpec::Either(pair) => pair.0.casts_this() || pair.1.casts_this(),
            _ => false,
        }
    }

    /// Whether this kind of trigger can see `event` at all, judged from the
    /// event's kind alone. A cheap filter before the full check.
    pub fn watches(&self, event: &crate::event::Event) -> bool {
        self.watch_mask() & event.watch_bit() != 0
    }

    /// The kinds of event this trigger can fire on, as bits matching
    /// `Event::watch_bit`. A definition's mask is the union over its
    /// triggers, so "could anything here care about this event" is one
    /// `&` instead of a walk over abilities.
    #[allow(clippy::too_many_lines)] // one arm per trigger kind
    pub fn watch_mask(&self) -> u32 {
        match self {
            TriggerSpec::Enters(_)
            | TriggerSpec::Dies(_)
            | TriggerSpec::DiesUnderYourControl
            | TriggerSpec::DiesToYourGraveyard
            | TriggerSpec::Leaves(_)
            | TriggerSpec::ChosenLeaves
            | TriggerSpec::LeavesWithoutDying(_)
            | TriggerSpec::ExiledWhileCrafting
            | TriggerSpec::ReturnedToHand(_)
            | TriggerSpec::DiesOrExiled(_)
            | TriggerSpec::EntersBatch(_)
            | TriggerSpec::LeavesBatch { .. }
            | TriggerSpec::LeavesGraveyard(_)
            | TriggerSpec::PutIntoGraveyard(_)
            | TriggerSpec::ThisToGraveyard
            | TriggerSpec::ThisToGraveyardFrom { .. }
            | TriggerSpec::ThisToHandFromGraveyard
            | TriggerSpec::PutIntoGraveyardFrom { .. }
            | TriggerSpec::PutIntoExile { .. }
            | TriggerSpec::PutIntoGraveyardFromBattlefield(_)
            | TriggerSpec::EntersFromGraveyard(_)
            | TriggerSpec::EntersFrom { .. } => WATCH_ZONE_CHANGE,
            TriggerSpec::AttacksOrBlocks(_) => WATCH_ATTACK | WATCH_BLOCK,
            TriggerSpec::BeginningOfStep { .. }
            | TriggerSpec::AttachedControllersStep(_)
            | TriggerSpec::ChosenPlayersStep(_)
            | TriggerSpec::TheirNextStep(_)
            | TriggerSpec::ThatExtraTurnStep(_) => WATCH_STEP_BEGIN,
            TriggerSpec::Attacks(_)
            | TriggerSpec::AttacksFirstTime(_)
            | TriggerSpec::AttacksBattle(_)
            | TriggerSpec::AttacksOpponent(_)
            | TriggerSpec::AttacksAlone(_)
            | TriggerSpec::AttacksPlayerAlone(_)
            | TriggerSpec::AttacksWith { .. }
            | TriggerSpec::AttacksWithPower(_)
            | TriggerSpec::PlayerAttacksWith { .. }
            | TriggerSpec::AttacksWithFilter { .. }
            | TriggerSpec::AttacksWithOthers { .. }
            | TriggerSpec::PlayersAttacked { .. }
            | TriggerSpec::AttacksYou { .. } => WATCH_ATTACK,
            TriggerSpec::Blocks(_)
            | TriggerSpec::BlocksMany(..)
            | TriggerSpec::CreaturesBlock
            | TriggerSpec::BecomesBlocked(_)
            | TriggerSpec::BlocksOrBlocked(_)
            | TriggerSpec::BlockedBy(_)
            | TriggerSpec::BlockPair { .. }
            | TriggerSpec::AttacksUnblocked(_) => WATCH_BLOCK,
            TriggerSpec::DealsCombatDamageToPlayer(_)
            | TriggerSpec::CreaturesDealCombatDamage(_)
            | TriggerSpec::CreaturesDealDamage(_)
            | TriggerSpec::NoncombatDamageToOpponent { .. }
            | TriggerSpec::OpponentDealtDamage
            | TriggerSpec::NoncombatDamageEqualToughness
            | TriggerSpec::OpponentsDealtCombatDamage { .. }
            | TriggerSpec::OpponentsCreaturesExcessNoncombat
            | TriggerSpec::SingleTargetSpellDamage
            | TriggerSpec::DealsCombatDamageToPlayerOrBattle(_)
            | TriggerSpec::DealsCombatDamageToPlayerOrPlaneswalker(_)
            | TriggerSpec::DealtDamage(_)
            | TriggerSpec::DealtDamageAtLeast(..)
            | TriggerSpec::DealsDamageAtLeast(..)
            | TriggerSpec::OpponentDealtAtLeast { .. }
            | TriggerSpec::DealtCombatDamage(_)
            | TriggerSpec::DealsDamage { .. }
            | TriggerSpec::DealsDamageTo { .. }
            | TriggerSpec::SourceDealsDamage { .. }
            | TriggerSpec::PlayerDealtDamage { .. } => WATCH_DAMAGE,
            TriggerSpec::BecomesTapped(_)
            | TriggerSpec::TappedForTeamwork(_)
            | TriggerSpec::BecomesUntapped(_)
            | TriggerSpec::TapsForMana { .. }
            | TriggerSpec::UntapsDuringUntapStep => WATCH_TAP,
            TriggerSpec::TurnedFaceUp(_) => WATCH_FACE_UP,
            TriggerSpec::DrawsNth { .. } | TriggerSpec::Draws { .. } => WATCH_DRAW,
            TriggerSpec::Exploits
            | TriggerSpec::BecomesPlotted
            | TriggerSpec::Foretells
            | TriggerSpec::Reflexive
            | TriggerSpec::State(_) => 0,
            TriggerSpec::GainsLife { .. }
            | TriggerSpec::LosesLife { .. }
            | TriggerSpec::GainsLifeFirst { .. }
            | TriggerSpec::LosesLifeFirst { .. }
            | TriggerSpec::GainsOrLosesLife { .. } => WATCH_LIFE_CHANGE,
            TriggerSpec::RollsDice { .. }
            | TriggerSpec::RollsNatural { .. }
            | TriggerSpec::WinsFlip { .. } => WATCH_ROLL,
            TriggerSpec::CastsSpell { .. }
            | TriggerSpec::CastsFiltered { .. }
            | TriggerSpec::CastsNth { .. }
            | TriggerSpec::CastThis
            | TriggerSpec::PlaysLand { .. }
            | TriggerSpec::CastsNotOwned { .. }
            | TriggerSpec::Expends(_) => WATCH_CAST,
            TriggerSpec::BecomesTarget(_)
            | TriggerSpec::TargetedBy { .. }
            | TriggerSpec::TargetedByOpponent
            | TriggerSpec::TargetedByYourAbility
            | TriggerSpec::TargetedFirstTime
            | TriggerSpec::TargetedByYouFirstTime
            | TriggerSpec::YouOrYoursTargeted { .. }
            | TriggerSpec::YouTargeted { .. }
            | TriggerSpec::CommitsCrime { .. } => WATCH_TARGETED,
            TriggerSpec::BecomesAttachedTo(_)
            | TriggerSpec::AuraAttachedTo { .. }
            | TriggerSpec::ThisAttachment { attached: true } => WATCH_ATTACH,
            TriggerSpec::ThisAttachment { attached: false } => WATCH_ATTACH | WATCH_ZONE_CHANGE,
            TriggerSpec::Discards { .. }
            | TriggerSpec::DiscardsThis
            | TriggerSpec::DiscardedByOpponent
            | TriggerSpec::DiscardsBatch { .. }
            | TriggerSpec::Cycles {
                or_discard: true, ..
            } => WATCH_DISCARD,
            TriggerSpec::Cycles { .. } => WATCH_CYCLE,
            TriggerSpec::Either(pair) => pair.0.watch_mask() | pair.1.watch_mask(),
            TriggerSpec::Next(inner)
            | TriggerSpec::Batch(inner)
            | TriggerSpec::Each(inner)
            | TriggerSpec::OnNextTurn(inner) => inner.watch_mask(),
            TriggerSpec::UnlocksDoor { .. }
            | TriggerSpec::BecomesStage(_)
            | TriggerSpec::FullyUnlocks { .. }
            | TriggerSpec::CollectsEvidence { .. }
            | TriggerSpec::ManifestsDread { .. }
            | TriggerSpec::GivesGift { .. }
            | TriggerSpec::Discovers { .. }
            | TriggerSpec::SolvesCase { .. }
            | TriggerSpec::Forages { .. }
            | TriggerSpec::FacesDilemma { .. }
            | TriggerSpec::Searches { .. }
            | TriggerSpec::OpponentGainsControl
            | TriggerSpec::YouLoseControl(_)
            | TriggerSpec::DayNight => WATCH_DESIG,
            TriggerSpec::Sacrifices(_)
            | TriggerSpec::Sacrificed { .. }
            | TriggerSpec::SacrificesBatch(_) => WATCH_SACRIFICE,
            TriggerSpec::CountersPut { .. }
            | TriggerSpec::NthCounterPut { .. }
            | TriggerSpec::CountersRemoved { .. }
            | TriggerSpec::LastCounterRemoved { .. }
            | TriggerSpec::YouPutCounters { .. }
            | TriggerSpec::Chapter(_) => WATCH_COUNTERS,
            TriggerSpec::ScriesOrSurveils
            | TriggerSpec::SurveilsFirst { .. }
            | TriggerSpec::Scries
            | TriggerSpec::CrewsOrSaddles(_)
            | TriggerSpec::Crews(_)
            | TriggerSpec::BecomesSaddled(_)
            | TriggerSpec::Explores(..)
            | TriggerSpec::Activates { .. }
            | TriggerSpec::ActivatesOfSubtype { .. }
            | TriggerSpec::Transforms
            | TriggerSpec::PermanentTransforms { .. }
            | TriggerSpec::CountersSpell { .. }
            | TriggerSpec::Acts { .. }
            | TriggerSpec::YouTap(_) => WATCH_ACT,
            TriggerSpec::AttackTriggersAbility => WATCH_TRIGGERED,
        }
    }
}

/// An intervening "if" clause (CR 603.4), checked when the ability would
/// trigger and again on resolution.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Condition {
    /// A triggered ability that works from the graveyard
    /// (`TriggeredAbility::from_graveyard`) and on the battlefield both:
    /// "At the beginning of your upkeep, if Firemane Angel is in your
    /// graveyard or on the battlefield, ..." (`None`: wording, it holds
    /// wherever the ability can trigger), "This ability triggers only if
    /// Quakebringer is on the battlefield or if Quakebringer is in your
    /// graveyard and you control a Giant." (`Some`: a pooled condition
    /// judged as it triggers only, and only from the graveyard).
    AlsoOnBattlefield(Option<u16>),
    SourceUntapped,
    /// "if this creature is tapped" (survival).
    SourceTapped,
    /// "if no creatures are on the battlefield" (Pestilence).
    NoCreatures,
    /// "if it was kicked" (CR 702.33c): the source was cast with its kicker
    /// paid.
    Kicked,
    /// "if it had no -1/-1 counters on it" (persist), judged from the
    /// source as it last existed on the battlefield.
    HadNoCounters(CounterKind),
    /// "if it had a +1/+1 counter on it" (Promising Duskmage), judged the
    /// same way.
    HadCounters(CounterKind),
    /// "if it had counters on it" of the triggering object, any kind, as
    /// it last existed (Buzzard-Wasp Colony's "Whenever another creature
    /// you control dies, if it had counters on it, ...").
    TriggerHadCounters,
    /// "if no spells were cast last turn" (werewolves).
    NoSpellsLastTurn,
    /// "if a player cast two or more spells last turn".
    TwoSpellsLastTurn,
    /// Echo (CR 702.30a): the source came under its controller's control
    /// since their last upkeep.
    EchoDue,
    /// "if it isn't renowned" (renown, CR 702.112a).
    NotRenowned,
    /// "if you chose a creature other than Aragorn as your Ring-bearer"
    /// after "Whenever the Ring tempts you" (CR 701.54a): the triggering
    /// object (the chosen Ring-bearer) is there and isn't the source.
    ChoseOtherRingBearer,
    /// "if it was blocking" (`true`), "if it wasn't blocking" (`false`) in
    /// a leaves-the-battlefield trigger: the source as it last existed on
    /// the battlefield (CR 603.10a).
    WasBlocking(bool),
    /// "if this creature isn't prepared" (CR 722.3a).
    NotPrepared,
    /// "if it's the first time that creature has become tapped this turn"
    /// (Captain America, Living Legend), "if it's the first time counters
    /// have been put on that creature this turn" (Stalwart Successor): the
    /// triggering event is the first of its kind this turn for the
    /// triggering object (`GameState::object_events`, kept while a
    /// permanent with `DefFlags::has_object_firsts` is on the
    /// battlefield). A fact about the event, so it still holds as the
    /// ability resolves. `your_turn`: the trigger condition "during your
    /// turn" before it too (CR 603.2).
    FirstTime {
        what: ObjEvent,
        your_turn: bool,
    },
    /// An ∞ ability ("∞ — At the beginning of your end step, ..."): it
    /// triggers only while the source is harnessed (`OBJ_HARNESSED`).
    /// Printed as the label, not as an "if".
    Harnessed,
    /// Evolve (CR 702.100a): the triggering creature's power is greater
    /// than the source's, or its toughness is greater than the source's.
    Evolves,
    /// Increment (CR 702.191a): the source is a creature and the amount of
    /// mana spent to cast the triggering spell is greater than its power or
    /// its toughness.
    Increments,
    /// "if the amount of mana spent to cast that spell is greater than
    /// Liberator's power" (Liberator, Urza's Battlethopter): increment's
    /// comparison with power alone.
    SpentOverPower,
    /// The pool's `n`th static condition ("if you control an artifact",
    /// "if you have 5 or less life").
    Static(u16),
    /// "if it was evoked" (CR 702.74a).
    Evoked,
    /// The pool's `n`th static condition as a trigger condition, not an
    /// intervening "if": "Whenever this creature attacks while you control
    /// two or more artifacts" is judged only as the event happens, so the
    /// ability resolves even if the condition no longer holds (CR 603.2,
    /// unlike CR 603.4).
    While(u16),
    /// `While` on the second of two trigger events joined by "and" ("When
    /// this creature enters and whenever it attacks while saddled"): the
    /// first event triggers it regardless (CR 603.2).
    WhileSecond(u16),
    /// Training (CR 702.149a): "Whenever this creature and at least one
    /// other creature with power greater than this creature's power
    /// attack": judged only as attackers are declared (another attacking
    /// creature its controller controls has greater power).
    Trains,
    /// Dethrone (CR 702.105a): "Whenever this creature attacks the player
    /// with the most life or tied for most life": judged only as it
    /// attacks; attacking a planeswalker or battle doesn't count.
    Dethrones,
    /// Blitz (CR 702.152a): "When this creature dies, draw a card." is
    /// the source's only while its blitz cost was paid (as it last
    /// existed).
    Blitzed,
    /// Tribute (CR 702.104b): "if tribute wasn't paid", judged as the
    /// ability resolves (the permanent as it is, or last existed).
    TributeNotPaid,
    /// Melee (CR 702.121a) in a two-player game: an opponent was attacked
    /// with a creature this combat (a planeswalker doesn't count), so the
    /// bonus "for each opponent you attacked" is one. Judged only as the
    /// ability triggers: attackers are declared once each combat.
    AttackedOpponent,
    /// Meld's intervening "if" (CR 603.4, 701.42a): "if you both own and
    /// control this creature and a creature named <its pair>", the pair
    /// named by the ability's `Effect::Meld`. Set by the compiler on a
    /// triggered ability that melds; the effect prints the words.
    MeldPair,
}

/// A triggered ability (CR 603).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct TriggeredAbility {
    pub trigger: TriggerSpec,
    pub condition: Option<Condition>,
    /// Targets chosen when the ability is put on the stack (CR 603.3d).
    pub targets: Vec<TargetSpec>,
    pub effects: Vec<Effect>,
    /// Works only while its card is in its owner's graveyard, not on the
    /// battlefield (CR 113.6k: "Whenever you cast a multicolored spell, you
    /// may return this card from your graveyard to your hand").
    #[serde(default)]
    pub from_graveyard: bool,
    /// Works only while its card is in exile (CR 113.6; a suspended
    /// card's "Whenever a time counter is removed from this card while
    /// it's exiled", Senu's "if this card is exiled"), controlled by its
    /// owner (`CardDef::exile_works`).
    #[serde(default)]
    pub from_exile: bool,
    /// "This ability triggers only once each turn." and kin: a count kept
    /// per object and ability, so a new object after a zone change starts
    /// fresh (CR 400.7).
    #[serde(default)]
    pub limit: TurnLimit,
}

/// `Effect::EachPutsFromGraveyard`'s count when absent: one card.
const fn one_card() -> u32 {
    1
}

impl TriggeredAbility {
    /// It works on the battlefield: not only from a graveyard or exile,
    /// or from a graveyard and the battlefield both
    /// (`Condition::AlsoOnBattlefield`).
    pub fn works_on_battlefield(&self) -> bool {
        !self.from_exile
            && (!self.from_graveyard
                || matches!(self.condition, Some(Condition::AlsoOnBattlefield(_))))
    }
}

/// A triggered ability's limit each turn.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize, Default)]
pub enum TurnLimit {
    #[default]
    None,
    /// "This ability triggers only once each turn." (1), "only twice each
    /// turn" (2): past that many, it doesn't trigger at all this turn.
    Triggers(u8),
    /// "Do this only once each turn.": the ability triggers every time,
    /// but its first "you may" is offered only until it is done once this
    /// turn; declining doesn't count.
    Do,
    /// "This ability triggers only once.": once for the object, ever (a
    /// new object after a zone change starts fresh, CR 400.7).
    Ever,
}

/// What a cost does to the permanent chosen for it.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize, Default)]
pub enum ChosenCost {
    #[default]
    Sacrifice,
    Return,
    Tap,
    /// "Unattach Leonin Bola" (with `SacCost::Granter` only): the granting
    /// Equipment moves off the creature and stays on the battlefield; it
    /// doesn't matter who controls it (its rulings).
    Unattach,
    /// "Exile a creature you control" (The Soul Stone): the chosen
    /// permanent is exiled.
    Exile,
    /// "Untap a tapped creature you control" (Halo Fountain): the chosen
    /// permanents are untapped.
    Untap,
}

/// What an activated ability's cost sacrifices (CR 602.2b, 701.21).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // as `TriggerObj`
pub enum SacCost {
    /// "Sacrifice ~".
    This,
    /// "Sacrifice a Goblin": the player chooses a matching permanent.
    Filter(ObjFilter),
    /// "Sacrifice Blazing Torch" in an ability an Aura or Equipment grants
    /// the permanent it is attached to ("Equipped creature has '{T},
    /// Sacrifice Blazing Torch: ...'"): the granting permanent, not the
    /// one with the ability (`Recipient::Granter`). `Cost::chosen` says
    /// what the cost does to it: sacrifice it, tap it ("Tap Fishing
    /// Pole"), or unattach it ("Unattach Leonin Bola").
    Granter,
}

/// Craft's materials (CR 702.167a): "Exile [materials] from among
/// permanents you control and/or cards in your graveyard".
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct Craft {
    /// One material for each filter, each a different object: "Craft
    /// with artifact" is one, "Craft with two creatures" two alike,
    /// "Craft with a Dinosaur, a Merfolk, a Pirate, and a Vampire" four
    /// different ones.
    pub materials: Vec<ObjFilter>,
    /// "Craft with one or more Dinosaurs", "four or more nonlands": any
    /// number more matching the last filter. The engine adds every other
    /// matching card in the payer's graveyard, no more permanents.
    pub or_more: bool,
}

/// The cost of an activated ability (CR 118, 602.2b).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize, Default)]
#[allow(clippy::struct_excessive_bools)] // each is one independent cost part
pub struct Cost {
    pub mana: ManaCost,
    /// "X can't be 0." (Katara, Water Tribe's Hope; CR 107.3): the
    /// activation's X is chosen from 1 up.
    #[serde(default)]
    pub x_not_zero: bool,
    /// "This ability can't be copied" (Gogo, Master of Mimicry; CR
    /// 707.10): an effect that would copy the ability on the stack makes
    /// no copy.
    #[serde(default)]
    pub uncopyable: bool,
    /// "Discard this card" (cycling, CR 702.29): the source leaves the hand
    /// as the cost is paid.
    pub discard_self: bool,
    /// "Exile this card from your graveyard" (an ability activated from
    /// the graveyard).
    pub exile_self: bool,
    /// With `exile_self`: "Put this card from your graveyard on the bottom
    /// of your library" (Daniels, Temporal Agent) moves it there instead
    /// of exiling it.
    #[serde(default)]
    pub bottom_self: bool,
    /// "The embalm cost is equal to its mana cost." (CR 702.128a, a
    /// granted embalm): the source card's mana cost is paid besides
    /// `mana`.
    #[serde(default)]
    pub own_mana: bool,
    /// "Exile this artifact": the permanent exiles itself from the
    /// battlefield as the cost is paid (CR 602.2b).
    #[serde(default)]
    pub exile_this: bool,
    /// "Exile this card from your hand" (Simian Spirit Guide): an ability
    /// activated from the hand, the card exiled as the cost is paid.
    #[serde(default)]
    pub exile_hand: bool,
    /// Crew N (CR 702.122): tap any number of other untapped creatures you
    /// control with total power N or more.
    pub crew: u32,
    /// "Remove a charge counter from this artifact" (CR 122.8).
    pub remove_counters: Option<(CounterKind, u32)>,
    /// "Put a -1/-1 counter on this creature" (CR 118.3, 602.2b): the
    /// counters go on the source as the cost is paid; it may die to state-
    /// based actions before the ability resolves.
    #[serde(default)]
    pub put_counters: Option<(CounterKind, u32)>,
    /// "Pay {E}{E}" (CR 107.14).
    pub energy: u32,
    /// What a `SacCost::Filter` cost does to the chosen permanent:
    /// sacrifice it, return it to its owner's hand ("Return a land you
    /// control to its owner's hand"), or tap it ("Tap an untapped creature
    /// you control").
    pub chosen: ChosenCost,
    /// "Pay N life" (CR 119.4: payable only with at least that much life).
    pub life: u32,
    /// "Discard N cards" (CR 701.8); the cards are chosen as the cost is paid.
    pub discard: u32,
    /// "Discard X cards" (a spell's additional cost): X is announced as the
    /// spell is cast (CR 601.2b, 107.3) and that many cards are discarded.
    pub discard_x: bool,
    /// "Discard a card at random": the `discard` cards are chosen at
    /// random as the cost is paid, not by the player.
    pub discard_random: bool,
    /// "Discard a creature card": what the discarded card must match.
    pub discard_filter: Option<ObjFilter>,
    /// "Exile a blue card from your hand" (a pitch spell's alternative
    /// cost, CR 118.9): the `discard` cards are exiled from the hand
    /// rather than discarded.
    #[serde(default)]
    pub discard_exile: bool,
    /// A loyalty ability's cost (CR 606): +N puts, −N removes that many
    /// loyalty counters; nonzero marks the ability as a loyalty ability
    /// (sorcery speed, one per planeswalker per turn, CR 606.3).
    pub loyalty: i32,
    /// "−X:" (CR 606.4, 107.3): a loyalty ability removing X loyalty
    /// counters, X announced as it is activated, at most the source's
    /// loyalty; `loyalty` is 0.
    #[serde(default)]
    pub loyalty_x: bool,
    /// A loyalty ability whatever its `loyalty`: set for every loyalty
    /// cost, so a "0:" ability (CR 606.3) is one too. Read through
    /// `ActivatedAbility::is_loyalty`.
    #[serde(default)]
    pub loyalty_ability: bool,
    /// {T}: tap the source. A creature's {T} ability needs the source to
    /// have been under its controller's control since their most recent
    /// turn began (CR 302.6).
    pub tap: bool,
    pub sacrifice: Option<SacCost>,
    /// How many permanents a `SacCost::Filter` cost chooses ("Tap two
    /// untapped creatures you control"); 0 and 1 are one. The player
    /// chooses the first and the engine the rest.
    #[serde(default)]
    pub count: u32,
    /// "Exile two cards from your graveyard", "exile a creature card from
    /// your graveyard" (CR 118.3): cards other than the source, the oldest
    /// first.
    #[serde(default)]
    pub exile_cards: Option<Box<GraveExile>>,
    /// "Exile any number of black cards from your graveyard with fifteen
    /// or more black mana symbols among their mana costs" (Baron Helmut
    /// Zemo; CR 107.4, 202.1): cards of that color, chosen one at a time
    /// by the payer, until their mana costs hold that many symbols of the
    /// color (a hybrid or Phyrexian symbol counts once), then any more
    /// they like.
    #[serde(default)]
    pub exile_pips: Option<(crate::mana::Color, u8)>,
    /// "Reveal your hand" (Land Grant's alternative cost, CR 701.20):
    /// every card left in the payer's hand becomes known.
    #[serde(default)]
    pub reveal_hand: bool,
    /// "Reveal this card from your hand" (forecast, CR 702.57a): the
    /// ability is activated from the hand and the card becomes known.
    #[serde(default)]
    pub reveal_self: bool,
    /// "Blight N" (CR 701.68a): put N -1/-1 counters on a creature the
    /// payer controls (the engine picks the toughest).
    #[serde(default)]
    pub blight: u32,
    /// "Behold a Kithkin" (CR 701.69a): choose a Kithkin you control or
    /// reveal a Kithkin card from your hand; "and exile it".
    #[serde(default)]
    pub behold: Option<Box<Behold>>,
    /// "Collect evidence N" (CR 701.59a): exile cards with total mana value
    /// N or greater from the payer's graveyard (the engine picks them).
    /// `EVIDENCE_TARGETS`: "collect evidence X, where X is the total mana
    /// value of the permanents this spell targets" (Urgent Necropsy).
    pub evidence: u32,
    /// "Forage" (CR 701.61a): exile three cards from the payer's graveyard
    /// or sacrifice a Food (the engine picks: the three oldest cards if
    /// there are three, else a Food).
    #[serde(default)]
    pub forage: bool,
    /// Craft's materials (CR 702.167a): "Exile another artifact you
    /// control or an artifact card from your graveyard": permanents the
    /// payer controls or cards in their graveyard matching the filters,
    /// other than the source (the engine picks, graveyard cards first).
    pub craft: Option<Box<Craft>>,
    /// "Waterbend {5}" (CR 701.67a): the generic mana of `mana` may be
    /// paid, {1} each, by tapping untapped artifacts and creatures the
    /// payer controls. Every waterbend cost is generic mana only.
    #[serde(default)]
    pub waterbend: bool,
    /// "For each mana in this ability's activation cost, you may tap an
    /// untapped creature you control rather than pay that mana." (Heirloom
    /// Epic; convoke for an activated ability, CR 702.51a by analogy): the
    /// generic mana of `mana` may be paid, {1} each, by tapping untapped
    /// creatures the payer controls.
    #[serde(default)]
    pub convoke: bool,
    /// "Exert this creature" (CR 701.43a): it won't untap during its
    /// controller's next untap step.
    #[serde(default)]
    pub exert: bool,
    /// "Discard your hand": every card in the payer's hand (none is
    /// payable too).
    #[serde(default)]
    pub discard_hand: bool,
    /// "As an additional cost to cast this spell, pay X life" (CR 107.3,
    /// 119.4): X announced as the spell is cast; payable only with at
    /// least that much life.
    #[serde(default)]
    pub life_x: bool,
    /// "Pay half your life, rounded up" (CR 119.4, 107.1a): always
    /// payable, even with no life to pay.
    #[serde(default)]
    pub half_life: bool,
    /// "Put a -1/-1 counter on a creature you control" (Lethal Sting): the
    /// older wording of blight (CR 701.68a), the `blight` counters.
    #[serde(default)]
    pub blight_put: bool,
    /// "As an additional cost to cast this spell, blight X. X can't be
    /// greater than the greatest toughness among creatures you control."
    /// (Soul Immolation; CR 107.3, 601.2b): X announced as the spell is
    /// cast, at most that toughness, and `blight` is X.
    #[serde(default)]
    pub blight_x: bool,
    /// "Put a card an opponent owns from exile into that player's
    /// graveyard" (a processor's cost): that many cards in exile owned by
    /// the payer's opponents go to their owners' graveyards (the engine
    /// picks: the longest exiled first).
    #[serde(default)]
    pub process: u32,
    /// "Remove a +1/+1 counter from a creature you control": the
    /// `remove_counters` come off a creature the payer controls rather
    /// than the source (the engine picks the one with the most of them).
    #[serde(default)]
    pub remove_from_creature: bool,
    /// "Remove two +1/+1 counters from among artifacts you control",
    /// "removing six counters from among creatures you control" (CR
    /// 118.3): the `remove_counters` come off any permanents the payer
    /// controls matching this, the source among them, together (the engine
    /// takes them from the one with the most first).
    #[serde(default)]
    pub remove_among: Option<Box<ObjFilter>>,
    /// "As an additional cost to cast this spell, sacrifice any number of
    /// creatures" (1; "you may sacrifice any number of Spirits", 2): X
    /// announced as the spell is cast (CR 601.2b, 107.3), at most the
    /// matching permanents, and X permanents matching the `sacrifice`
    /// filter sacrificed (the caster chooses each: the first with the
    /// cast, the rest as the cost is paid). 0: none. 3: the same worded with X ("sacrifice X lands",
    /// "{T}, Sacrifice X Goats:", "Tap X untapped artifacts you
    /// control"). `chosen` says what is done to them: with
    /// `ChosenCost::Tap` they are tapped ("tap any number of untapped
    /// creatures you control"). On an activated ability X is the
    /// ability's (CR 602.2b) and the player chooses each as it is paid.
    /// 4: "Sacrifice one or more artifacts" (Radiant Lotus), 3 with X at
    /// least 1. 5: "Exile one or more other artifacts you control with
    /// total mana value X" (Fabrication Foundry; `chosen` is
    /// `ChosenCost::Exile`): X is their total mana value, only a total
    /// some of them make, and the player chooses each.
    #[serde(default)]
    pub sacrifice_any: u8,
    /// "Remove X ki counters from this creature" (CR 107.3, 602.2b): the
    /// `remove_counters` count is the ability's X, announced as it is
    /// activated, at most the source's counters of that kind.
    #[serde(default)]
    pub remove_x: bool,
    /// "Remove all charge counters from this artifact" (with `remove_x`):
    /// X is every counter of that kind on the source, none included
    /// (Relic Amulet, Jar of Eyeballs).
    #[serde(default)]
    pub remove_all: bool,
    /// "Sacrifice three artifact tokens with different names"
    /// (Transmutation Font; CR 201.2): no two of the `count` chosen
    /// permanents share a name.
    #[serde(default)]
    pub different_names: bool,
    /// {Q}, the untap symbol (CR 107.6): untap the source. Payable only
    /// while it is tapped; a creature's needs it to have been controlled
    /// since the turn began (CR 302.6).
    #[serde(default)]
    pub untap: bool,
    /// "Mill a card", "Mill four cards" (CR 701.17a, 118.3): the payer
    /// mills that many; payable only with that many cards in their
    /// library.
    #[serde(default)]
    pub mill: u32,
    /// "Sacrifice a green creature, a white creature, and a blue
    /// creature", "Sacrifice this land and a creature you control" (CR
    /// 118.3, 602.2b): permanents sacrificed besides `sacrifice`, a
    /// different one the payer controls for each filter (never the source
    /// when `sacrifice` is `This`), chosen as the cost is paid
    /// (`GameState::sac_also_picks`).
    #[serde(default)]
    pub sac_also: Option<Box<Vec<ObjFilter>>>,
    /// "Exile the top ten cards of your library" (Arc-Slogger, CR 118.3):
    /// payable only with that many cards in the library.
    #[serde(default)]
    pub exile_top: u32,
    /// "Put a card from your hand on top of your library" (Leashling): the
    /// `discard` cards go on top of the payer's library instead.
    #[serde(default)]
    pub hand_to_top: bool,
    /// "Put this creature on the bottom of its owner's library"
    /// (Timestream Navigator): the source, from the battlefield (CR
    /// 401.1).
    #[serde(default)]
    pub bottom_this: bool,
}

/// One alternative of `Effect::UnlessPaysCost`: a cost paid by a player
/// other than the source's controller as an effect resolves. Of `cost`,
/// mana, life, discarded cards (of the payer's choice, any filter, or at
/// random), waterbend, sacrificed permanents (the payer chooses each),
/// collect evidence and blight are paid; `life_count` is life equal to a
/// number counted as it resolves ("Pay life equal to this creature's
/// power", CR 119.4), and `poison` poison counters the payer gets.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize, Default)]
pub struct UnlessCost {
    pub cost: Cost,
    pub life_count: Option<Num>,
    pub poison: u32,
}

/// `Cost::evidence` for "collect evidence X, where X is the total mana
/// value of the permanents this spell targets": paid after the targets
/// are chosen (CR 601.2h), which may only be those it can pay for.
pub const EVIDENCE_TARGETS: u32 = u32::MAX;

/// `Effect::ExtraLandPlays` with X lands: "You may play X additional
/// lands this turn." (Nahiri's Lithoforming).
pub const EXTRA_LANDS_X: u32 = u32::MAX;

/// A behold cost (CR 701.69a): `n` objects matching `filter`, each a
/// permanent the payer controls or a card revealed from their hand; with
/// `exile`, "behold a Kithkin and exile it", they are exiled, linked to
/// the spell's permanent ("return the exiled card to its owner's hand",
/// CR 607.2a).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent parts of the wording
pub struct Behold {
    pub filter: ObjFilter,
    pub n: u32,
    pub exile: bool,
    /// "Reveal a Kithkin card from your hand" (the older wording, CR
    /// 601.2b): a card from the hand only, never a permanent. As the
    /// spell is cast, controlling a matching permanent also counts as
    /// paid ("If you revealed a Dragon card or controlled a Dragon as you
    /// cast this spell").
    #[serde(default)]
    pub hand: bool,
    /// "Reveal X red cards from your hand" (an activated ability's cost):
    /// `n` is the ability's X, announced as it is activated, at most the
    /// matching cards.
    #[serde(default)]
    pub x: bool,
    /// "choose a creature you control or reveal a creature card from your
    /// hand" (Monstrous Emergence, behold's older wording): the one with
    /// the greatest power is chosen, the payer's best pick for "the power
    /// of the creature you chose or the card you revealed".
    #[serde(default)]
    pub strongest: bool,
    /// "choose a creature you control or a warped creature card you own
    /// in exile" (Close Encounter): with `strongest`, the cards are the
    /// payer's warped cards in exile (CR 702.185a) rather than their
    /// hand's.
    #[serde(default)]
    pub warped: bool,
}

/// A cost that exiles cards from its payer's graveyard: `n` of them (X,
/// announced as the spell is cast, with `x`), each matching `filter`.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct GraveExile {
    pub n: u32,
    pub x: bool,
    pub filter: Option<ObjFilter>,
    /// "the top three black cards of your graveyard": the most recent
    /// matching cards rather than the oldest.
    #[serde(default)]
    pub top: bool,
}

/// A card's permission to be cast from its owner's graveyard
/// (`CardDef::graveyard_cast`).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize, Default)]
#[allow(clippy::struct_excessive_bools)] // one per clause of the text
pub struct GraveyardCast {
    /// Offered only while this holds ("as long as you control a Zombie",
    /// "if you gained life this turn"; "Max speed —").
    pub condition: Option<u16>,
    /// Printed "as long as" rather than "if".
    pub as_long_as: bool,
    /// Printed "Max speed — " first (the condition is max speed).
    pub max_speed: bool,
    /// The cost's mana replaces the mana cost ("by paying {2}{W} rather
    /// than paying its mana cost"); otherwise it is the mana cost and the
    /// rest is paid in addition.
    pub alt_mana: bool,
    /// "If you do, this creature enters with a +1/+1 counter on it."
    /// (Undead Sprinter; CR 614.1c): a permanent spell cast by this
    /// permission enters with one.
    #[serde(default)]
    pub counter: bool,
    /// "If you cast this card this way and it would be put into your
    /// graveyard, exile it instead." (Glimpse the Cosmos): exiled as it
    /// leaves the stack, as with flashback (CR 702.34a's wording aside).
    #[serde(default)]
    pub exile: bool,
}

/// A modal spell's entwine or escalate cost that isn't mana alone
/// (`CardDef::mode_cost`). `costs[k]` is what is paid with `k + 1` modes
/// beyond the first (escalate, CR 702.120a: the cost once for each);
/// entwine (CR 702.42a) has one, paid with the set of every mode.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct ModeCost {
    pub entwine: bool,
    pub costs: Vec<Cost>,
}

impl ModeCost {
    /// `cost` once, or (escalate) once for each mode beyond the first, for
    /// up to `modes - 1` of them: the counts of cards, permanents, life,
    /// and energy multiplied. No mana: the DSL rejects a mana part.
    #[must_use]
    pub fn new(cost: &Cost, entwine: bool, modes: usize) -> ModeCost {
        let n = if entwine {
            1
        } else {
            modes.saturating_sub(1).max(1)
        };
        let costs = (1..=n)
            .map(|k| {
                let k = u32::try_from(k).unwrap_or(1);
                let mut c = cost.clone();
                c.discard *= k;
                c.life *= k;
                c.energy *= k;
                if c.sacrifice.is_some() {
                    c.count = u32::try_from(cost.chosen_count()).unwrap_or(1) * k;
                }
                c
            })
            .collect();
        ModeCost { entwine, costs }
    }
}

/// "You may pay {1} and return a basic land you control to its owner's hand
/// rather than pay this spell's mana cost" (CR 118.9): mana and one chosen
/// permanent to sacrifice or return (`cost.sacrifice`, `cost.chosen`),
/// `count` of them ("sacrifice two Mountains"), offered only while the
/// pool's condition `condition` holds ("If it's your turn, ...").
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct AltCost {
    pub cost: Cost,
    pub count: u32,
    pub condition: Option<u16>,
    /// "you may have each other player gain 6 life rather than pay this
    /// spell's mana cost": paid by each other player gaining this much
    /// life (a cost the caster can always pay, CR 118.3; it is paid even
    /// if they can't gain life).
    pub others_gain: u32,
    /// "Evoke—Exile a white card from your hand." (CR 702.74a): the
    /// card's evoke cost, which isn't mana alone; a spell cast for it is
    /// evoked (`CastInfo::evoked`).
    #[serde(default)]
    pub evoke: bool,
}

/// Beam me up's cost besides its mana: "return a creature you control to
/// its owner's hand" (the creature chosen as the cost is paid; one that
/// can't be beamed up isn't offered).
#[must_use]
pub fn beam_me_up_cost() -> Cost {
    Cost {
        sacrifice: Some(SacCost::Filter(ObjFilter {
            who: Some(Who::You),
            types: TypeSet::of([CardType::Creature]),
            ..ObjFilter::default()
        })),
        chosen: ChosenCost::Return,
        ..Cost::default()
    }
}

impl Cost {
    /// Whether paying this cost uses up the ability's own source: it taps,
    /// sacrifices or exiles it. Such a source pays no mana toward the same
    /// ability (CR 605.3a lets a permanent make mana for its own ability
    /// only while it can still pay the rest of the cost: Tinder Wall can't
    /// be sacrificed once for {R}{R} and again for "{R}, Sacrifice").
    pub fn spends_source(&self) -> bool {
        self.tap || self.exile_this || matches!(self.sacrifice, Some(SacCost::This))
    }

    pub fn parse(mana: &str) -> Cost {
        Cost {
            mana: ManaCost::parse(mana).unwrap_or_else(|e| panic!("{mana}: {e}")),
            x_not_zero: false,
            uncopyable: false,
            discard_self: false,
            exile_self: false,
            bottom_self: false,
            own_mana: false,
            exile_this: false,
            exile_hand: false,
            crew: 0,
            remove_counters: None,
            put_counters: None,
            energy: 0,
            chosen: ChosenCost::Sacrifice,
            life: 0,
            discard: 0,
            discard_x: false,
            discard_random: false,
            discard_filter: None,
            discard_exile: false,
            loyalty: 0,
            loyalty_x: false,
            loyalty_ability: false,
            tap: false,
            sacrifice: None,
            count: 0,
            exile_cards: None,
            exile_pips: None,
            reveal_hand: false,
            reveal_self: false,
            blight: 0,
            behold: None,
            evidence: 0,
            forage: false,
            craft: None,
            waterbend: false,
            convoke: false,
            exert: false,
            discard_hand: false,
            life_x: false,
            half_life: false,
            blight_put: false,
            blight_x: false,
            process: 0,
            remove_from_creature: false,
            remove_among: None,
            sacrifice_any: 0,
            remove_x: false,
            remove_all: false,
            different_names: false,
            untap: false,
            mill: 0,
            sac_also: None,
            exile_top: 0,
            hand_to_top: false,
            bottom_this: false,
        }
    }

    /// How many permanents the `SacCost::Filter` part chooses.
    pub fn chosen_count(&self) -> usize {
        self.count.max(1) as usize
    }

    /// Paying this takes several permanents or hand cards of the player's
    /// choice ("Sacrifice two Goblins", "Tap X untapped artifacts you
    /// control", "Discard two cards"):
    /// each after the first is asked as the cost is paid (CR 601.2h), a
    /// question in the middle of an action
    /// (`GameState::may_need_mid_decision`).
    pub fn picks_many(&self) -> bool {
        (matches!(self.sacrifice, Some(SacCost::Filter(_)))
            && (self.count > 1 || self.sacrifice_any > 0))
            // "Discard two cards", "exile two white cards from your hand".
            || ((self.discard > 1 || self.discard_x) && !self.discard_random)
            // "Remove a +1/+1 counter from a creature you control": which
            // creature is asked as the cost is paid.
            || (self.remove_from_creature && self.remove_among.is_none())
            // Craft's materials among permanents (`GameState::craft_picks`).
            || self.craft.is_some()
            // "Exile any number of black cards ...": each asked.
            || self.exile_pips.is_some()
            // "Sacrifice a Swamp and a Forest": each asked.
            || self.sac_also.is_some()
            // Crew and saddle: which creatures to tap (CR 702.122a).
            || self.crew > 0
    }

    /// "Sacrifice a creature you control with mana value X" (Sidisi,
    /// Regent of the Mire): with no X of its own elsewhere in the cost, X
    /// is the mana value of the one permanent chosen (CR 107.3, 601.2b).
    pub fn sacrifice_sets_x(&self) -> bool {
        matches!(&self.sacrifice, Some(SacCost::Filter(f)) if f.status.mana_value_x)
            && self.sacrifice_any == 0
            && self.count <= 1
            && !self.mana.has_x()
    }

    /// "Tap an untapped creature you control": the chosen permanents are
    /// tapped, before any mana is paid, so they don't also tap for mana.
    pub fn taps_chosen(&self) -> bool {
        self.chosen == ChosenCost::Tap && matches!(self.sacrifice, Some(SacCost::Filter(_)))
    }

    #[must_use]
    pub fn loyalty(mut self, n: i32) -> Cost {
        self.loyalty = n;
        self
    }

    #[must_use]
    pub fn life(mut self, n: u32) -> Cost {
        self.life = n;
        self
    }

    #[must_use]
    pub fn discard(mut self, n: u32) -> Cost {
        self.discard = n;
        self
    }

    /// Whether paying needs a choice from the player (what to sacrifice or
    /// discard) beyond mana.
    pub fn needs_choice(&self) -> bool {
        matches!(self.sacrifice, Some(SacCost::Filter(_))) || self.discard > 0 || self.discard_x
    }

    #[must_use]
    pub fn tap(mut self) -> Cost {
        self.tap = true;
        self
    }

    #[must_use]
    pub fn sacrifice(mut self, what: SacCost) -> Cost {
        self.sacrifice = Some(what);
        self
    }
}

/// What restricted mana may be spent on (CR 106.6): "Spend this mana only
/// to cast an artifact spell or activate an ability." Mana spent on
/// anything else (a cost an effect asks for, a special action) is never
/// allowed.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent permissions and wordings
pub struct ManaRestriction {
    /// The spells it may be spent to cast; `None` for none. With
    /// `SpendWording::CantCast`, the spells it may *not* be spent on.
    pub spells: Option<ObjFilter>,
    /// It may be spent to activate abilities (any activated ability, mana
    /// abilities and abilities of objects off the battlefield included).
    pub abilities: bool,
    /// Only abilities of sources matching this ("activate an ability of
    /// an artifact source"); `None` for any source.
    #[serde(default)]
    pub ability_source: Option<ObjFilter>,
    /// It may be spent to foretell a card (CR 702.143a): "Spend this mana
    /// only to foretell a card from your hand or cast an instant or
    /// sorcery spell."
    #[serde(default)]
    pub foretell: bool,
    /// "Spend this mana only to pay a disturb cost or cast an instant or
    /// sorcery spell." Disturb (CR 702.146) isn't implemented, so this is
    /// the wording only.
    #[serde(default)]
    pub disturb: bool,
    /// How the sentence reads; `CantCast` also turns `spells` around.
    pub wording: SpendWording,
    /// "artifact spells or activate abilities of artifacts": the plural
    /// wording, and how alternatives join. Wording only.
    #[serde(default)]
    pub plural: SpendPlural,
    /// "abilities of Elementals", "an ability of a creature": the source
    /// named without "source". Wording only.
    #[serde(default)]
    pub bare: bool,
    /// The other things it may be spent on (power-up and equip abilities,
    /// a Class level, unlocking a door, turning a permanent face up, a
    /// cost with {C} or {X}), what `spells` must have been cast as (from
    /// exile, face down, ...), and the "that spell can't be countered"
    /// rider.
    #[serde(default)]
    pub ways: SpendWays,
    /// "or spells with {X} in their mana costs": also spells matching this
    /// whose mana cost has {X} (CR 107.3).
    #[serde(default)]
    pub x_spells: Option<ObjFilter>,
}

/// What restricted mana may further be spent on, and what a spell it pays
/// for must have been cast as (`ManaRestriction::ways`); also what a
/// payment is (`SpendWays::of_ability`, the engine's spell context), so
/// that a restriction allows a payment when they share an alternative.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SpendWays(pub u32);

impl SpendWays {
    /// "activate power-up abilities" (CR 702.193).
    pub const POWER_UP: u32 = 1;
    /// "activate an equip ability" (CR 702.6).
    pub const EQUIP: u32 = 1 << 1;
    /// "gain a Class level" (CR 716.2a).
    pub const CLASS_LEVEL: u32 = 1 << 2;
    /// "unlock a door" (CR 709.5e).
    pub const UNLOCK: u32 = 1 << 3;
    /// "turn a permanent face up" (CR 116.2b).
    pub const FACE_UP: u32 = 1 << 4;
    /// "pay a cost that contains {C}": any spell or ability whose mana
    /// cost has {C}.
    pub const COST_C: u32 = 1 << 5;
    /// "on costs that contain {X}": any spell or ability whose mana cost
    /// has {X}.
    pub const COST_X: u32 = 1 << 6;
    /// The spell is cast from exile ("cast spells from exile").
    pub const FROM_EXILE: u32 = 1 << 7;
    /// The spell is cast from its owner's graveyard ("from your
    /// graveyard").
    pub const FROM_GRAVEYARD: u32 = 1 << 8;
    /// The spell is cast from anywhere other than its caster's hand.
    pub const NOT_FROM_HAND: u32 = 1 << 9;
    /// The spell has flashback and is cast from a graveyard ("spells with
    /// flashback from a graveyard").
    pub const FLASHBACK: u32 = 1 << 10;
    /// The spell is face down (CR 708.4: "face-down spells").
    pub const FACE_DOWN: u32 = 1 << 11;
    /// "..., and that spell can't be countered" (Cavern of Souls): a spell
    /// this mana is spent to cast can't be countered.
    pub const UNCOUNTERABLE: u32 = 1 << 12;
    /// Wording: "turn creatures face up" rather than "permanents".
    pub const FACE_UP_CREATURES: u32 = 1 << 13;
    /// Wording: "pay a mana cost to turn a manifested creature face up, or
    /// pay a morph cost" (the same rule as `FACE_UP`).
    pub const FACE_UP_MORPH: u32 = 1 << 14;
    /// Wording: "Spend this mana only on costs that contain {X}."
    pub const ON_COSTS: u32 = 1 << 15;
    /// Wording: an alternative after the first joined with "or to" ("cast
    /// face-down spells or to turn creatures face up").
    pub const OR_TO: u32 = 1 << 16;
    /// The spell is cast from its caster's hand ("This mana can't be spent
    /// to cast spells from your hand.", with `SpendWording::CantCast`).
    pub const FROM_HAND: u32 = 1 << 17;

    /// The spell properties: each must hold of a spell for `spells` to
    /// allow it.
    pub const SPELL_QUALIFIERS: u32 = Self::FROM_EXILE
        | Self::FROM_HAND
        | Self::FROM_GRAVEYARD
        | Self::NOT_FROM_HAND
        | Self::FLASHBACK
        | Self::FACE_DOWN;
    /// The alternatives an activated ability's kind gives.
    pub const ABILITY_KINDS: u32 = Self::POWER_UP | Self::EQUIP | Self::CLASS_LEVEL;
    /// The alternatives a cost's symbols give.
    pub const COSTS: u32 = Self::COST_C | Self::COST_X;

    pub const fn has(self, bit: u32) -> bool {
        self.0 & bit != 0
    }

    #[must_use]
    pub const fn with(self, bit: u32) -> SpendWays {
        SpendWays(self.0 | bit)
    }

    /// What paying for `ab` is: its kind, and the symbols of its mana
    /// cost.
    pub fn of_ability(ab: &ActivatedAbility) -> SpendWays {
        let mut w = Self::of_cost(&ab.cost.mana);
        if ab.keyword == Some(ActivatedKeyword::PowerUp) {
            w.0 |= Self::POWER_UP;
        }
        if ab.is_equip() {
            w.0 |= Self::EQUIP;
        }
        if ab.sorcery_speed && matches!(ab.effects.first(), Some(Effect::BecomeStage(_))) {
            w.0 |= Self::CLASS_LEVEL;
        }
        w
    }

    /// `COST_C` and `COST_X` as `cost` has those symbols.
    pub fn of_cost(cost: &crate::mana::ManaCost) -> SpendWays {
        let mut w = 0;
        if cost.has_x() {
            w |= Self::COST_X;
        }
        if cost.has_colorless_symbol() {
            w |= Self::COST_C;
        }
        SpendWays(w)
    }
}

/// Whether a `ManaRestriction` reads in the plural ("Spend this mana only
/// to cast instant and sorcery spells."), and how its alternatives join.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum SpendPlural {
    /// "an artifact spell", "an ability".
    #[default]
    One,
    /// "instant or sorcery spells", "abilities".
    Or,
    /// "instant and sorcery spells".
    And,
    /// "instant and/or sorcery spells".
    AndOr,
}

/// The sentence of a `ManaRestriction`.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum SpendWording {
    /// "Spend this mana only to cast an artifact spell [or activate an
    /// ability]."
    #[default]
    CastFirst,
    /// "Spend this mana only to cast an artifact spell or to activate an
    /// ability."
    CastFirstTo,
    /// "Spend this mana only to activate an ability or cast an artifact
    /// spell."
    ActivateFirst,
    /// "This mana can't be spent to cast a nonartifact spell.": anything
    /// but casting a spell `spells` matches.
    CantCast,
    /// "Spend this mana only to cast Elf spells and activate abilities of
    /// Elf sources." (the same rule as `CastFirst`).
    CastAnd,
}

impl ManaRestriction {
    /// Whether the mana may be spent to cast a spell with these
    /// characteristics.
    pub fn allows_spell(&self, c: &crate::state::Characteristics) -> bool {
        let matched = self
            .spells
            .as_ref()
            .is_some_and(|f| f.matches_characteristics(c));
        if self.wording == SpendWording::CantCast {
            !matched
        } else {
            matched
        }
    }

    /// Whether the mana may be spent to activate an ability of a source
    /// with these characteristics (`None`: a source not known, which
    /// passes only a restriction that names none).
    pub fn allows_abilities(&self, source: Option<&crate::state::Characteristics>) -> bool {
        (self.abilities || self.wording == SpendWording::CantCast)
            && match (&self.ability_source, source) {
                (None, _) => true,
                (Some(f), Some(c)) => f.matches_characteristics(c),
                (Some(_), None) => false,
            }
    }
}

/// An activated ability (CR 602): "[cost]: [effect]". Uses the stack like a
/// spell; mana abilities are `AbilityDef::TapForMana` instead (CR 605).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent restrictions
pub struct ActivatedAbility {
    pub cost: Cost,
    pub targets: Vec<TargetSpec>,
    pub effects: Vec<Effect>,
    /// "Activate only as a sorcery" (CR 602.5a; equip, CR 702.6a).
    pub sorcery_speed: bool,
    /// "Activate only once each turn" (1), "no more than twice" (2); 0
    /// is no limit.
    pub per_turn: u8,
    /// "Activate only if ..." / "Activate only during your upkeep" (CR
    /// 602.5b): each must hold, judged from the activating player.
    #[serde(default)]
    pub conditions: Vec<StaticCondition>,
    /// "Activate only once": once for as long as the source stays the same
    /// object (CR 400.7), not once each turn.
    #[serde(default)]
    pub once_ever: bool,
    /// Activated from the hand rather than the battlefield (cycling, CR
    /// 702.29).
    pub from_hand: bool,
    /// A cycling or typecycling ability (CR 702.29): activating it is
    /// "cycling" the card, for "when you cycle" triggers.
    #[serde(default)]
    pub cycling: bool,
    /// Activated from the graveyard (unearth, CR 702.84).
    pub from_graveyard: bool,
    /// Activated from exile by the card's owner ("{3}{B/G}{B/G}: Put this
    /// card from exile onto the battlefield tapped.", Torrent Elemental;
    /// Greater Gargadon's "Activate only if this card is suspended.").
    #[serde(default)]
    pub from_exile: bool,
    /// A keyword that adds rules to the ability ("Boast — {1}{W}: ...").
    pub keyword: Option<ActivatedKeyword>,
    /// The ability's text, for naming the choice.
    pub text: String,
    /// "This ability costs {1} less to activate for each Town you
    /// control" (CR 601.2f, by way of 602.2b).
    #[serde(default)]
    pub reduction: Option<Box<ActivationReduction>>,
    /// Its activations are recorded each turn (`GameState::activated_once`)
    /// for a condition on how often it has been activated
    /// (`StaticCondition::ActivatedThisTurn`).
    #[serde(default)]
    pub counted: bool,
    /// Who may activate it (CR 602.1): `None`, its controller; `Any`,
    /// "Any player may activate this ability."; `Opponents`, "Only your
    /// opponents may activate this ability." The activating player pays
    /// the cost and controls the ability on the stack (CR 602.2a).
    #[serde(default)]
    pub activators: Option<Who>,
}

impl ActivatedAbility {
    /// An equip ability (CR 702.6a): it attaches its source to its target.
    pub fn is_equip(&self) -> bool {
        matches!(
            self.effects.first(),
            Some(Effect::Attach {
                what: Recipient::Source,
                to: Recipient::Target(0),
            })
        ) && self.sorcery_speed
    }

    /// A loyalty ability (CR 606.3), "0:" ones included.
    pub fn is_loyalty(&self) -> bool {
        self.cost.loyalty != 0 || self.cost.loyalty_x || self.cost.loyalty_ability
    }
}

/// What an activated ability's own text takes off its cost: `by` once for
/// each of `each`, or once if `condition` holds ("This ability costs
/// {4}{B} less to activate if you've drawn three or more cards this
/// turn"), judged from the activating player.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct ActivationReduction {
    pub by: ManaCost,
    pub each: Option<CountExpr>,
    pub condition: Option<StaticCondition>,
    /// "This ability costs {1} less to activate if it targets a creature
    /// with power 3 or less": `by` once if the first target matches (CR
    /// 601.2f comes after the targets are chosen, 601.2c).
    #[serde(default)]
    pub target: Option<ObjFilter>,
    /// "This ability costs {1} less to activate for each +1/+1 counter on
    /// the creature it targets" / "for each color of the creature it
    /// targets": `by` once for each, judged on the first target.
    #[serde(default)]
    pub per_target: Option<PerTarget>,
}

/// What an activation reduction counts on its first target
/// (`ActivationReduction::per_target`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum PerTarget {
    /// Its counters of this kind.
    Counters(CounterKind),
    /// Its colors (CR 105.2).
    Colors,
}

/// A keyword that adds rules to the activated ability after it.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum ActivatedKeyword {
    /// CR 702.142a: "Activate only if this creature attacked this turn
    /// and only once each turn."
    Boast,
    /// CR 702.177a: "Activate only once."
    Exhaust,
    /// CR 702.193a: "If this permanent entered this turn, this ability's
    /// cost is reduced by this permanent's mana cost. Activate this
    /// ability only once."
    PowerUp,
    /// CR 702.49a: "[Cost], Reveal this card from your hand, Return an
    /// unblocked attacking creature you control to its owner's hand: Put
    /// this card onto the battlefield from your hand tapped and attacking."
    /// Activated from the hand, once blockers are declared (CR 509.1h: only
    /// then is an attacker unblocked); the creature returned is chosen as
    /// the ability's `sacrifice`.
    Ninjutsu,
}

impl ActivatedKeyword {
    /// The keyword as printed before the cost.
    pub fn name(self) -> &'static str {
        match self {
            ActivatedKeyword::Boast => "Boast",
            ActivatedKeyword::Exhaust => "Exhaust",
            ActivatedKeyword::PowerUp => "Power-up",
            ActivatedKeyword::Ninjutsu => "Ninjutsu",
        }
    }

    /// Whether the ability may be activated only once for the object's
    /// whole existence (CR 702.177a, 702.193a), not once each turn.
    pub fn once_ever(self) -> bool {
        matches!(self, ActivatedKeyword::Exhaust | ActivatedKeyword::PowerUp)
    }
}

impl ActivatedAbility {
    /// Saddle's ability (CR 702.171a), whose cost is a crew-like tap.
    pub fn saddles(&self) -> bool {
        self.effects.contains(&Effect::BecomeSaddled)
    }

    /// CR 605.1a: no targets, not a loyalty ability, and it could add
    /// mana; it may do other things too ("Add {G}{G}. If there are no
    /// depletion counters on this land, sacrifice it.").
    pub fn is_mana_ability(&self) -> bool {
        self.targets.is_empty() && !self.is_loyalty() && self.effects.iter().any(Effect::adds_mana)
    }

    /// "{T}: Add {C}." written as an activated ability: a cost of {T}
    /// alone and one mana, nothing else. The payment plan taps such a
    /// permanent as it taps a land (`mana_sources`), so its mana pays
    /// `{S}` and an ability of the same permanent (Faceless Haven).
    pub fn plain_tap_mana(&self) -> Option<Mana> {
        let [Effect::AddMana(m)] = self.effects.as_slice() else {
            return None;
        };
        let [one] = m.as_slice() else {
            return None;
        };
        (self.targets.is_empty()
            && self.conditions.is_empty()
            && !self.sorcery_speed
            && self.per_turn == 0
            && !self.once_ever
            && !self.from_hand
            && !self.from_graveyard
            && !self.from_exile
            && self.activators.is_none()
            && self.keyword.is_none()
            && self.reduction.is_none()
            && !self.counted
            && self.cost
                == Cost {
                    tap: true,
                    ..Cost::default()
                })
        .then_some(*one)
    }
}

/// How a face-down card turns face up (CR 702.37, 702.168).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum MorphKind {
    Morph,
    /// Also gets a +1/+1 counter as it turns face up (CR 702.37b).
    Megamorph,
    /// Face down, it has ward {2} (CR 702.168).
    Disguise,
}

/// A static ability changing the generic part of spells' costs (CR
/// 601.2f): `generic` below zero is "cost {N} less", above is "more".
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent qualities of the change
pub struct CostChange {
    /// What the spell must be, judged on its characteristics.
    pub spells: ObjFilter,
    /// `per` counted for the spell's caster rather than the source's
    /// controller ("for each artifact its controller controls", Hum of the
    /// Radix).
    #[serde(default)]
    pub per_caster: bool,
    /// Whose spells, from the source's controller.
    pub whose: Who,
    pub generic: i32,
    /// Only while this pooled condition holds for the source's controller
    /// ("During turns other than yours, spells you cast cost {1} less").
    #[serde(default)]
    pub cond: Option<u16>,
    /// "Spells you cast have delve" (`generic` 0): what the matching
    /// spells have besides.
    #[serde(default)]
    pub grant: Option<Box<SpellGrant>>,
    /// "... cost {1} less to cast for each creature you control with
    /// power 4 or greater": `generic` this many times, counted for the
    /// source's controller as the cost is determined.
    #[serde(default)]
    pub per: Option<Num>,
    /// "The first creature spell you cast each turn costs {2} less": only
    /// while its caster hasn't cast a matching spell this turn.
    #[serde(default)]
    pub first: bool,
    /// "Spells you cast from your graveyard cost {2} less", "Noncreature
    /// spells you cast from exile have convoke": only spells cast from
    /// there (judged where the card is, or on the stack where it was cast
    /// from).
    #[serde(default)]
    pub from: SpellFrom,
    /// "Each spell that would cost less than three mana to cast costs
    /// three mana to cast." (Trinisphere): after every other change (CR
    /// 601.2f), a matching spell's total cost below this much gets generic
    /// mana up to it. 0: none.
    #[serde(default)]
    pub floor: u8,
    /// "Each spell costs {3} more to cast except during its controller's
    /// turn." (Defense Grid): not while its caster is the active player.
    #[serde(default)]
    pub off_turn: bool,
    /// "Spells you cast cost {W}{U}{B}{R}{G} less to cast. (This can
    /// reduce generic costs.)" (Aang, Master of Elements; CR 601.2f,
    /// 118.7b): one mana of each of these colors less, generic mana where
    /// the cost has none of that color.
    #[serde(default)]
    pub less_colors: crate::mana::ColorSet,
    /// With `less_colors`: "This effect reduces only the amount of colored
    /// mana you pay." (Morophon, the Boundless): no generic mana where the
    /// cost has none of a color.
    #[serde(default)]
    pub less_colored_only: bool,
    /// "Spells your opponents cast that target this creature cost {2}
    /// more to cast.", "Spells you cast cost {1} less to cast for each
    /// target.": only a spell with such a target (CR 601.2f: the cost is
    /// determined after the targets are chosen).
    #[serde(default)]
    pub target: Option<Box<CostTarget>>,
    /// "As an additional cost to cast white permanent spells, you may pay
    /// 2 life. Those spells cost {W} less to cast if you paid life this
    /// way." (Defiler of Faith): one mana symbol of each of these colors
    /// in a matching spell's cost may be paid with 2 life instead, as a
    /// Phyrexian symbol is (CR 107.4f, 601.2b); with `pay_life_all`, every
    /// such symbol, in the costs of the controller's activated abilities
    /// too ("For each {B} in a cost, you may pay 2 life rather than pay
    /// that mana.", K'rrik, Son of Yawgmoth).
    #[serde(default)]
    pub pay_life: crate::mana::ColorSet,
    #[serde(default)]
    pub pay_life_all: bool,
}

/// The targets a `CostChange` looks for (`CostChange::target`). With none
/// of `this`, `you` and `filter`, any target counts ("for each target").
#[derive(Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct CostTarget {
    /// The source itself ("that target this creature").
    pub this: bool,
    /// The source's controller ("that target you or a permanent you
    /// control").
    pub you: bool,
    /// A permanent matching this, judged for the source's controller
    /// ("that target a creature or planeswalker you control").
    pub filter: Option<ObjFilter>,
    /// "for each target", "for each creature it targets": the change once
    /// for each such target (each object or player once); otherwise once
    /// however many there are.
    pub each: bool,
}

/// Where the spells a `CostChange` applies to are cast from.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum SpellFrom {
    #[default]
    Anywhere,
    /// "from your hand".
    Hand,
    /// "from your graveyard".
    Graveyard,
    /// "from exile".
    Exile,
    /// "from anywhere other than your hand".
    NotHand,
    /// "from graveyards or from exile" (Aven Interrupter).
    GraveyardOrExile,
    /// A cast trigger's "using mana produced by Tecutlan": mana the
    /// trigger's source was tapped for while the spell was paid for
    /// (`GameState::cast_sources`).
    ManaFromThis,
    /// "your first Human creature spell each turn" (Torgal, A Fine
    /// Hound): the first spell matching the trigger's filter its caster
    /// cast this turn (judged by the trigger from the spells cast this
    /// turn, by their printed characteristics).
    FirstEachTurn,
    /// "Whenever the fourth spell of a turn is cast" (Erayo, Soratami
    /// Ascendant), "the first noncreature spell of a turn" (Nullstone
    /// Gargoyle): the `n`th spell matching the trigger's filter among the
    /// spells every player cast this turn (judged by the trigger from the
    /// spells cast this turn, each as it was cast).
    NthOfTurn(u8),
    /// "Whenever you cast a spell, if it's the second creature spell you
    /// cast this turn" (Vengevine): the `n`th spell matching the trigger's
    /// filter its caster cast this turn (judged like `FirstEachTurn`).
    NthThisTurnIf(u8),
}

impl SpellFrom {
    /// Whether a spell cast from `zone` qualifies.
    pub fn allows(self, zone: Option<crate::state::Zone>) -> bool {
        use crate::state::Zone;
        match self {
            // `ManaFromThis` is judged by the trigger from the payment's
            // sources.
            SpellFrom::Anywhere
            | SpellFrom::ManaFromThis
            | SpellFrom::FirstEachTurn
            | SpellFrom::NthOfTurn(_)
            | SpellFrom::NthThisTurnIf(_) => true,
            SpellFrom::Hand => zone == Some(Zone::Hand),
            SpellFrom::Graveyard => zone == Some(Zone::Graveyard),
            SpellFrom::Exile => zone == Some(Zone::Exile),
            SpellFrom::NotHand => zone.is_some_and(|z| z != Zone::Hand),
            SpellFrom::GraveyardOrExile => matches!(zone, Some(Zone::Graveyard | Zone::Exile)),
        }
    }
}

/// What a static ability gives the spells its controller casts (CR
/// 702.51 convoke, 702.66 delve, 702.126 improvise, 702.85 cascade,
/// 702.40 storm, 702.41 affinity): "Instant and sorcery spells you cast
/// have storm", "... from your hand have cascade", "Spells you cast have
/// affinity for artifacts".
#[derive(Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent grants
pub struct SpellGrant {
    /// Convoke, improvise, delve, cascade; lifelink, deathtouch, wither
    /// and split second the spell has on the stack ("Instant and sorcery
    /// spells you control have lifelink", CR 702.15, 702.61).
    pub keywords: KeywordSet,
    pub storm: bool,
    /// Affinity for these: {1} less for each such permanent the caster
    /// controls.
    pub affinity: Option<ObjFilter>,
    /// "Spells you control can't be countered" (CR 701.5): an effect that
    /// counters a matching spell does nothing to it.
    #[serde(default)]
    pub uncounterable: bool,
    /// "You may spend mana as though it were mana of any color to cast
    /// planeswalker spells." (CR 609.4b).
    #[serde(default)]
    pub spend: SpendAs,
    /// With `spend`: also to activate abilities of the controller's
    /// permanents matching the filter ("You may spend mana as though it
    /// were mana of any color.").
    #[serde(default)]
    pub spend_abilities: bool,
    /// With `spend_abilities`: only to activate abilities, not to cast
    /// spells ("You may spend mana as though it were mana of any color to
    /// activate abilities of creatures you control.", Agatha's Soul
    /// Cauldron).
    #[serde(default)]
    pub abilities_only: bool,
    /// "Each noncreature spell you cast has conspire." (CR 702.78).
    #[serde(default)]
    pub conspire: bool,
    /// "Each instant and sorcery spell you cast has casualty 1." (CR
    /// 702.153): N, 0 for none.
    #[serde(default)]
    pub casualty: u8,
    /// "Spells you cast have ripple 4." (Thrumming Stone, CR 702.60): N,
    /// 0 for none. Each source's grant is its own instance (CR 702.60b).
    #[serde(default)]
    pub ripple: u8,
    /// "Each instant and sorcery spell you cast has replicate. The
    /// replicate cost is equal to its mana cost." (Djinn Illuminatus, CR
    /// 702.56): the spell's own mana cost as its replicate cost.
    #[serde(default)]
    pub replicate: bool,
    /// "You may pay {W}{U}{B}{R}{G} rather than pay the mana cost for
    /// spells you cast." (Leyline of Mutation; "collect evidence 10",
    /// Conspiracy Unraveler; CR 118.9): an alternative cost the matching
    /// spells may be cast for (`AltCast::Granted`): its mana, and the
    /// rest paid as an alternative cost's is. X is 0.
    #[serde(default)]
    pub alt: Option<Box<Cost>>,
    /// With `alt`: "Once each turn, you may pay {0} rather than pay the
    /// mana cost for a spell you cast from exile." (Warped Space): one
    /// spell a turn by each source's grant (`GameState::activated_once`).
    #[serde(default)]
    pub alt_once: bool,
}

/// "This spell costs {1} less to cast for each artifact you control"
/// (affinity, CR 702.41): `per` generic mana less, `times` times.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct SelfCost {
    pub per: u32,
    pub times: Num,
    /// "This effect can't reduce the amount of mana this spell costs by
    /// more than {5}." (Valiant Changeling): the most generic mana it
    /// takes off; 0: no cap.
    #[serde(default)]
    pub max: u32,
}

/// One mode of a "choose one" spell (CR 700.2).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct Mode {
    pub targets: Vec<TargetSpec>,
    pub effects: Vec<Effect>,
    pub text: String,
    /// "Choose one or both" (CR 700.2): the mode that is both, made of two
    /// modes' targets and effects one after the other. Effects from index
    /// `.0` on see the targets from index `.1` on as their own.
    pub split: Option<(u16, u16)>,
    /// A spree mode of three parts (CR 702.172a): where the third part
    /// starts, as `split` for the second.
    #[serde(default)]
    pub split2: Option<(u16, u16)>,
    /// A combination of more parts (pawprint modes chosen more than once,
    /// CR 700.2d, 700.2i): where each part after the third starts.
    #[serde(default)]
    pub more: Vec<(u16, u16)>,
    /// "Choose one that hasn't been chosen [this turn] —": the mode can be
    /// chosen only once for each object's ability (CR 700.2; a new object
    /// starts fresh, CR 400.7), or once each turn.
    #[serde(default)]
    pub once: ModeOnce,
    /// A named mode's name ("• Smash the Chest — Destroy target
    /// artifact."), printed before its effect; it has no rules meaning.
    pub name: Option<String>,
    /// "Choose up to X —" with a variable X (CR 700.2): this set of `.1`
    /// modes can be chosen only while `.1` is at most `.0`'s value, judged
    /// as the modes are chosen (X of the ability or spell, a count).
    #[serde(default)]
    pub up_to: Option<(Num, u8)>,
    /// "Choose one. If you have no cards in hand, choose one or more
    /// instead." as an ability's effect (CR 700.2; Captain James T. Kirk):
    /// this set of modes can be chosen only while the pooled condition
    /// (`CardPool::condition`) holds, judged as the modes are chosen.
    #[serde(default)]
    pub when: Option<u16>,
}

/// How often a mode of an ability may be chosen (`Mode::once`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum ModeOnce {
    /// Any number of times.
    #[default]
    Any,
    /// "choose one that hasn't been chosen —": once for each object.
    Ever,
    /// "choose one that hasn't been chosen this turn —".
    ThisTurn,
}

/// Modifications a copy effect makes as part of copying (CR 707.9b):
/// "except it's an Illusion and has ..." (Phantasmal Image), "except it has
/// haste" (Kiki-Jiki), "except it isn't legendary", "except it's an
/// artifact in addition to its other types". They become part of the
/// copiable values.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize, Default)]
#[allow(clippy::struct_excessive_bools)] // one per exception
pub struct CopyExcept {
    pub subtypes: Vec<String>,
    pub keywords: KeywordSet,
    pub abilities: Vec<AbilityDef>,
    /// "except it isn't legendary": the copy has no legendary supertype.
    #[serde(default)]
    pub not_legendary: bool,
    /// "except it's an artifact in addition to its other types".
    #[serde(default)]
    pub types: TypeSet,
    /// "except it's a 1/1 ...": its base power and toughness.
    #[serde(default)]
    pub pt: Option<(i32, i32)>,
    /// "a ... red Balloon creature in addition to its other colors and
    /// types": colors added to its own.
    #[serde(default)]
    pub colors: ColorSet,
    /// "except it's legendary" (Adagia): the copy has the legendary
    /// supertype.
    #[serde(default)]
    pub legendary: bool,
    /// "except it's a 1/1 green Frog", "a 4/4 black Zombie" (no "in
    /// addition"): `colors` replace its colors and `subtypes` its creature
    /// types (CR 707.9b, 205.1b); its card types stay.
    #[serde(default)]
    pub exactly: bool,
    /// "except his name is Absorbing Man" (CR 707.9b): the copy keeps the
    /// name of the card whose copy effect this is.
    #[serde(default)]
    pub own_name: bool,
    /// "and has no mana cost" (embalm, eternalize; CR 707.9b): the copy
    /// has no mana cost, so its mana value is 0 (`GameState::mana_value`).
    #[serde(default)]
    pub no_mana_cost: bool,
    /// "except it's a white Zombie in addition to its other types"
    /// (embalm, CR 702.128a): `colors` replace its colors; its types stay
    /// and `subtypes` are added.
    #[serde(default)]
    pub colors_exactly: bool,
}

/// How an "enters as a copy" ability copies (`AbilityDef::EntersAsCopy`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent printed options
pub struct EntersCopy {
    /// "You may have this land enter tapped as a copy of ..." (Vesuva):
    /// it enters tapped if it copies something.
    pub tapped: bool,
    /// "... a copy of any land card in a graveyard" (Echoing Deeps): what
    /// it may copy is a card in any graveyard, not a permanent (CR 707.2).
    pub graveyard: bool,
    /// "When you do, exile that card." (Superior Spider-Man): with
    /// `graveyard`, a reflexive trigger (CR 603.12) exiles the card copied
    /// once it has entered (the card's `TriggerSpec::Reflexive` ability).
    #[serde(default)]
    pub exile_copied: bool,
    /// "If you do, it enters with additional counters on it equal to the
    /// same number and kinds of counters the copied permanent has on it."
    /// (Dominion Saboteur; CR 614.1c): counters aren't copiable values
    /// (CR 707.2), so it enters with them by this replacement.
    #[serde(default)]
    pub counters: bool,
    /// "Raid — If you attacked this turn, you may have this creature enter
    /// as a copy of any creature on the battlefield." (Protean Raider): the
    /// pool's condition, judged for the entering object as it enters; the
    /// choice is offered only while it holds.
    #[serde(default)]
    pub cond: Option<u16>,
    /// "As this artifact enters, you may have it become a copy of any
    /// creature on the battlefield until end of turn, except it has
    /// haste." (Cursed Mirror; CR 707.2, 611.2b): the copy effect ends
    /// with the turn (`TempCopy`), and it is its own card again.
    #[serde(default)]
    pub until_eot: bool,
    /// "except it enters with a shield counter on it if you control that
    /// creature" (Undercover Operative; CR 614.1c): one counter of this
    /// kind if the copied permanent's controller is the entering one's.
    #[serde(default)]
    pub counter_if_yours: Option<CounterKind>,
}

/// What else a triggered mana ability (`AbilityDef::ManaTrigger`) says
/// about its event, and how it is worded.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct ManaTriggerForm {
    /// "Whenever you tap a land for {C}" (`Mana::Colorless`), "Whenever a
    /// basic land is tapped for mana of the chosen color" (`Mana::Chosen`,
    /// the source's chosen color): it triggers only if the tapped
    /// permanent made mana of that kind.
    pub made: Option<Mana>,
    /// "add an additional {B}" after "Whenever you tap ..." or "Whenever a
    /// player taps ..." (rendering only).
    pub additional: bool,
    /// "Whenever a Forest is tapped for mana, its controller adds ..."
    /// for a filter with no controller, not "Whenever a player taps ..."
    /// (rendering only).
    pub passive: bool,
}

#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum AbilityDef {
    /// The effect of an instant or sorcery spell when it resolves.
    Spell {
        targets: Vec<TargetSpec>,
        effects: Vec<Effect>,
    },
    /// A "choose one" instant or sorcery (CR 700.2): the mode is chosen as
    /// the spell is cast (CR 601.2b), before targets.
    Modal(Vec<Mode>),
    /// "You may have ~ enter as a copy of any creature on the battlefield"
    /// (CR 707.? Clone, CR 614.1c): the choice is made as the permanent
    /// enters, however it enters (a resolving spell, a land played, a card
    /// put onto the battlefield), among the objects matching the filter:
    /// permanents, or with `EntersCopy::graveyard` cards in graveyards.
    EntersAsCopy(ObjFilter, EntersCopy),
    /// "As this land enters, choose a color" (CR 614.12): the controller
    /// chooses as the permanent enters; the object remembers the choice
    /// (`GameObject::chosen`) for the abilities that refer to it ("the
    /// chosen color", CR 607.2a) until it leaves the battlefield.
    AsEntersChoose(ChoiceKind),
    /// "Enchant <spec>" (CR 702.5): an Aura's targeting requirement and
    /// attachment legality.
    Enchant(TargetSpec),
    /// "{T}: Add <mana>" (CR 605). Basic land types grant theirs
    /// intrinsically (CR 305.6) and do not list this.
    TapForMana(Mana),
    /// "Whenever enchanted land is tapped for mana, its controller adds
    /// an additional {G}" (CR 605.1b): a triggered mana ability. It
    /// triggers when a permanent matching `what` (`enchanted`: the one
    /// this is attached to) is tapped for mana by a mana ability, and
    /// resolves at once, right after that ability (CR 605.4a), adding
    /// `effects`' mana for the tapped permanent's controller. Payment
    /// counts it as part of what that permanent makes.
    ManaTrigger {
        what: ObjFilter,
        effects: Vec<Effect>,
        #[serde(default)]
        form: ManaTriggerForm,
    },
    /// "{T}, Sacrifice this artifact: Add <mana>" (Treasure, Lotus
    /// Petal): a mana ability that sacrifices its source.
    SacForMana(Mana),
    /// "{T}: Add {C}. Spend this mana only to cast an instant or sorcery
    /// spell." (CR 106.6): a mana ability whose mana may be spent only as
    /// `restriction` allows. Payment uses it only where it is allowed.
    RestrictedMana {
        mana: Mana,
        restriction: ManaRestriction,
    },
    /// "Spend only black mana on X." (CR 107.3): the X in this card's cost
    /// is paid with mana of this color only.
    XManaColor(crate::mana::Color),
    /// "Spend only mana produced by basic lands to cast this spell."
    /// (Imperiosaur, CR 106.6): the spell's mana is paid only with mana
    /// that permanents matching `from` make as it is cast, none from the
    /// pool (the pool doesn't remember where its mana came from). With
    /// `this_way`, only when it is cast for its alternative cost ("Spend
    /// only mana produced by Treasures to cast it this way.", Security
    /// Rhox).
    SpendOnlyFrom {
        from: Box<ObjFilter>,
        this_way: bool,
    },
    /// A blocking restriction on this creature (CR 509.1b–c): "can't be
    /// blocked by Walls", "can block only creatures with flying".
    BlockRule(BlockRule),
    /// "Artifact spells you cast cost {1} less to cast" (CR 601.2f).
    CostChange(CostChange),
    /// "This creature can't attack unless defending player controls an
    /// Island", "can't block unless you control another Goblin", "can't
    /// attack or block unless ...": the pool's `condition`, judged for its
    /// controller (CR 508.1c, 509.1c).
    AttackUnless {
        condition: u16,
        attack: bool,
        block: bool,
        /// "can't attack if defending player controls an untapped land":
        /// the restriction applies while the condition holds.
        negated: bool,
    },
    /// An attack or block tax (CR 508.1d, 508.1g-h, 509.1d, 509.1f-g):
    /// "Creatures can't attack you unless their controller pays {2} for
    /// each creature they control that's attacking you", "Enchanted
    /// creature can't attack or block unless its controller pays {3}".
    CombatTax(CombatTax),
    /// Protection from what matches the filter ("protection from
    /// artifacts", "from Goblins", "from everything"), judged on a source's
    /// characteristics (CR 702.16); the object also has
    /// `Keyword::ProtectionFromFilter`.
    Protection(ObjFilter),
    /// Landwalk of the lands the filter matches ("snow forestwalk": a snow
    /// Forest; "nonbasic landwalk"; CR 702.14a): the creature can't be
    /// blocked as long as the defending player controls such a land. The
    /// object also has `Keyword::LandwalkFilter`.
    Landwalk(ObjFilter),
    /// Toxic N (CR 702.164): combat damage this deals to a player also
    /// gives them N poison counters.
    Toxic(u32),
    /// Hexproof from what matches the filter ("hexproof from black",
    /// "from monocolored", "from instants"), judged on the targeting
    /// source's characteristics (CR 702.11d): spells and abilities an
    /// opponent controls from such sources can't target it. The object
    /// also has `Keyword::HexproofFromFilter`.
    HexproofFrom(ObjFilter),
    /// "This creature can't be the target of blue or black spells", "...
    /// of nongreen spells or abilities from nongreen sources", "... of
    /// abilities your opponents control" (CR 115.4): spells (`spells`)
    /// and abilities (`abilities`) from sources `from` matches, with
    /// `opponents` only those an opponent of its controller controls,
    /// can't target it. The object also has `Keyword::HexproofFromFilter`.
    Untargetable(Box<Untargetable>),
    /// A static ability of its controller as a player: "You have
    /// hexproof.", "You may play an additional land on each of your
    /// turns." `condition`: "As long as ..." (a pool condition, judged
    /// for the controller, CR 611.3a).
    PlayerStatic {
        kind: PlayerStaticKind,
        condition: Option<u16>,
    },
    /// "If a triggered ability of another Elemental you control triggers,
    /// it triggers an additional time." (CR 603.2d): a triggered ability
    /// of a permanent matching the filter (judged for this source) that
    /// triggers, triggers once more for each such ability; `entering`:
    /// "If an artifact or creature entering causes a triggered ability of
    /// a permanent you control to trigger, ...", only on a permanent
    /// matching it entering (`battlefield`: worded "entering the
    /// battlefield"); with `cause` `Dies` or `Attacks`, "If a creature
    /// dying causes ...", "If a creature attacking causes ...". Counted
    /// with the player-level statics. With `suppress`, "Creatures entering
    /// don't cause abilities to trigger." (Torpor Orb): an enters trigger
    /// of a permanent matching the filter doesn't trigger at all on a
    /// permanent matching `entering` entering (CR 603.2, 603.6a), whatever
    /// would add to it.
    TriggerAgain {
        filter: ObjFilter,
        entering: Option<ObjFilter>,
        battlefield: bool,
        #[serde(default)]
        cause: TriggerCause,
        #[serde(default)]
        suppress: bool,
        /// While this pool condition holds (judged for the source): a
        /// named option's ability ("• Mardu — If a creature attacking
        /// causes ...").
        #[serde(default)]
        condition: Option<u16>,
        /// "... of this creature or an emblem you own" (The Masamune's
        /// granted ability): a triggered ability of an emblem the
        /// source's controller owns (CR 114.4) counts too.
        #[serde(default)]
        emblems: bool,
    },
    /// "If this card is in your opening hand, you may begin the game with
    /// it on the battlefield." (CR 103.6a; the Leylines).
    OpeningHand,
    /// "Plotting cards from your hand costs {2} less." (Doc Aurlock, CR
    /// 702.170a): the controller's plot costs have this much less generic
    /// mana.
    PlotLess(u32),
    /// "Dash costs you pay cost {2} less (as long as this creature is on
    /// the battlefield)." (Warbringer; CR 702.109a, 601.2f): generic mana
    /// off the dash costs its controller pays.
    DashLess(u32),
    /// "Spells your opponents cast that target this creature cost an
    /// additional 3 life to cast." (Terror of the Peaks; CR 601.2f,
    /// 119.4): an opponent's spell pays this much life for targeting the
    /// permanent, and can target it only with that much life to pay.
    TargetedLife(u32),
    /// "This Equipment can be attached only to a creature with toughness 4
    /// or greater." (Gate Smasher, O-Naginata; CR 301.5c): it doesn't
    /// become attached to a permanent that doesn't match as the attach
    /// resolves (its equip ability can still target one), and it becomes
    /// unattached from one that stops matching (CR 704.5n).
    AttachOnly(ObjFilter),
    /// "You may reveal this card from your opening hand. If you do, at
    /// the beginning of the first upkeep, ..." (the Chancellors; CR
    /// 103.6a's moment): revealed, the card creates the delayed
    /// triggered ability `AbilityId` (a registered `BeginningOfStep`
    /// trigger), which happens once, at the next such step.
    OpeningHandReveal(AbilityId),
    /// "Each power-up ability of permanents you control can be activated
    /// an additional time." (Wonder Man, Hollywood Hero; CR 702.193a).
    PowerUpAgain,
    /// "During your turn, as long as you haven't activated an exhaust
    /// ability this turn, you may activate exhaust abilities as though they
    /// haven't been activated." (Elvish Refueler; CR 702.177a): the
    /// controller's exhaust abilities, once a turn.
    ExhaustAgain,
    /// "This token can't be sacrificed." (Zurgo, Thunder's Decree; CR
    /// 701.21): the permanent can't be sacrificed, chosen for a sacrifice
    /// cost, or chosen by an edict (`GameState::can_be_sacrificed`).
    CantBeSacrificed,
    /// "You have no maximum hand size" (`delta` None), "Your maximum hand
    /// size is increased by one" (CR 402.2); `whose` from the controller.
    HandSize {
        whose: Who,
        delta: Option<i32>,
        /// "Your maximum hand size is eight": `delta` is the size itself.
        #[serde(default)]
        set: bool,
    },
    /// "While voting, you get an additional vote." (`optional` false) or
    /// "While voting, you may vote an additional time." (CR 701.38d: the
    /// votes happen when the controller would otherwise vote).
    ExtraVote {
        optional: bool,
    },
    /// "You may look at the top card of your library any time." (`top`),
    /// "You may look at face-down creatures you don't control any time."
    /// (`face_down`; `opponents`: "... your opponents control ...", the
    /// same in a two-player game): information only (CR 401.2, 708.5),
    /// what the controller's view shows.
    MayLook {
        top: bool,
        face_down: bool,
        opponents: bool,
    },
    /// "You may play lands from the top of your library." (`lands`), "You
    /// may cast creature spells from the top of your library." (`spells`,
    /// the spells' filter), or both: the controller may play the top card
    /// of their library as though it were in their hand, paying its costs
    /// and following the usual timing and land-play rules (CR 601.3,
    /// 305.1). With `once`, "Once each turn, you may cast ...": one spell
    /// a turn by this permanent's permission.
    PlayFromTop {
        lands: bool,
        spells: Option<ObjFilter>,
        once: bool,
        /// The rest of the permission (looking, a condition, flash, life
        /// rather than mana).
        #[serde(default)]
        more: TopPlayMore,
    },
    /// "You may cast spells from your hand without paying their mana
    /// costs." (Omniscience; CR 601.2b, 118.9): the controller may cast
    /// spells matching `spells` from their hand without paying their mana
    /// costs, with the usual timing (`Choice::CastFree`). `from_hand`
    /// false: the text names no zone ("You may cast Dragon spells without
    /// paying their mana costs."; only the hand is offered). `max`: "with
    /// mana value less than or equal to <count>" (judged for the source).
    /// `limit`: once during each of the controller's turns, or the first
    /// spell each player casts during each of their turns (for every
    /// player).
    CastFree {
        spells: ObjFilter,
        from_hand: bool,
        max: Option<CountExpr>,
        limit: FreeCastLimit,
    },
    /// Cards in a hand or graveyard have a way to be cast or an ability
    /// (`CardGrant`). Counted with the player-level statics.
    CardGrant(Box<CardGrant>),
    /// "You may cast spells from among cards exiled with this creature.",
    /// "You may play lands and cast spells from among ...", "During your
    /// turn, you may play cards exiled with this artifact." (`your_turn`):
    /// the controller may play the cards the source's abilities exiled
    /// (CR 607.2a), paying their costs with the usual timing and land-play
    /// rules (CR 601.3, 305.1). `spells` filters the spells ("Dinosaur
    /// creature spells"); `owned`, "cards you own exiled with ...".
    PlayExiled {
        lands: bool,
        spells: Option<ObjFilter>,
        your_turn: bool,
        owned: bool,
        /// "You may look at cards exiled with this creature." (CR 406.3):
        /// the controller may look at the face-down ones, and keeps
        /// knowing them while they stay exiled (also with neither lands
        /// nor spells, a permission to look only).
        #[serde(default)]
        look: bool,
        /// The permission's riders and condition.
        #[serde(default)]
        more: PlayExiledMore,
    },
    /// "Play with the top card of your library revealed." (`players`:
    /// "Players play with the top card of their libraries revealed."):
    /// every player knows that top card while it stays there (CR 401.2).
    TopRevealed {
        players: bool,
        /// "Players play with their hands revealed." (Wandering Eye):
        /// every card in a hand is known to every player instead.
        #[serde(default)]
        hands: bool,
        /// With `hands`: "Your opponents play with their hands revealed."
        /// (Telepathy): only the hands of the controller's opponents.
        #[serde(default)]
        opponents: bool,
    },
    /// "As this creature is turned face up, put four +1/+1 counters on
    /// it." (CR 708.11: applied while it is being turned face up, before
    /// "turned face up" triggers look). "As this creature enters or is
    /// turned face up" is this and an enters-with replacement.
    AsTurnedFaceUp {
        kind: CounterKind,
        n: Num,
    },
    /// "This creature crews Vehicles using its toughness rather than its
    /// power." (`toughness`), "... saddles Mounts and crews Vehicles as
    /// though its power were 2 greater." (`plus` 2): what it counts for
    /// when tapped to pay a crew cost (CR 702.122a), and with `saddles` a
    /// saddle cost too (CR 702.171a).
    CrewsAs {
        saddles: bool,
        toughness: bool,
        plus: u32,
    },
    Activated(ActivatedAbility),
    Static(StaticAbility),
    Triggered(TriggeredAbility),
    /// A replacement or prevention effect generated while the source is on
    /// the battlefield (CR 614.1a, 615.1a), or, for `Replaces::Enters`, as
    /// it enters (CR 614.1c).
    Replacement(ReplacementAbility),
}

impl AbilityDef {
    /// Targets chosen when this ability goes on the stack.
    pub fn targets(&self) -> &[TargetSpec] {
        match self {
            AbilityDef::Spell { targets, .. } => targets,
            AbilityDef::Triggered(t) => &t.targets,
            AbilityDef::Activated(a) => &a.targets,
            AbilityDef::Enchant(_)
            | AbilityDef::TapForMana(_)
            | AbilityDef::ManaTrigger { .. }
            | AbilityDef::SacForMana(_)
            | AbilityDef::RestrictedMana { .. }
            | AbilityDef::XManaColor(_)
            | AbilityDef::SpendOnlyFrom { .. }
            | AbilityDef::BlockRule(_)
            | AbilityDef::CostChange(_)
            | AbilityDef::AttackUnless { .. }
            | AbilityDef::CombatTax(_)
            | AbilityDef::Protection(_)
            | AbilityDef::Landwalk(_)
            | AbilityDef::HandSize { .. }
            | AbilityDef::PowerUpAgain
            | AbilityDef::ExhaustAgain
            | AbilityDef::CantBeSacrificed
            | AbilityDef::ExtraVote { .. }
            | AbilityDef::MayLook { .. }
            | AbilityDef::PlayFromTop { .. }
            | AbilityDef::CastFree { .. }
            | AbilityDef::CardGrant(_)
            | AbilityDef::PlayExiled { .. }
            | AbilityDef::TopRevealed { .. }
            | AbilityDef::AsTurnedFaceUp { .. }
            | AbilityDef::CrewsAs { .. }
            | AbilityDef::Toxic(_)
            | AbilityDef::HexproofFrom(_)
            | AbilityDef::Untargetable(_)
            | AbilityDef::PlayerStatic { .. }
            | AbilityDef::OpeningHand
            | AbilityDef::PlotLess(_)
            | AbilityDef::DashLess(_)
            | AbilityDef::TargetedLife(_)
            | AbilityDef::AttachOnly(_)
            | AbilityDef::OpeningHandReveal(_)
            | AbilityDef::TriggerAgain { .. }
            | AbilityDef::Static(_)
            | AbilityDef::Replacement(_)
            | AbilityDef::Modal(_)
            | AbilityDef::EntersAsCopy(..)
            | AbilityDef::AsEntersChoose(_) => &[],
        }
    }

    /// Effects applied when this ability resolves.
    pub fn effects(&self) -> &[Effect] {
        match self {
            AbilityDef::Spell { effects, .. } | AbilityDef::ManaTrigger { effects, .. } => effects,
            AbilityDef::Triggered(t) => &t.effects,
            AbilityDef::Activated(a) => &a.effects,
            AbilityDef::Enchant(_)
            | AbilityDef::TapForMana(_)
            | AbilityDef::SacForMana(_)
            | AbilityDef::RestrictedMana { .. }
            | AbilityDef::XManaColor(_)
            | AbilityDef::SpendOnlyFrom { .. }
            | AbilityDef::BlockRule(_)
            | AbilityDef::CostChange(_)
            | AbilityDef::AttackUnless { .. }
            | AbilityDef::CombatTax(_)
            | AbilityDef::Protection(_)
            | AbilityDef::Landwalk(_)
            | AbilityDef::HandSize { .. }
            | AbilityDef::PowerUpAgain
            | AbilityDef::ExhaustAgain
            | AbilityDef::CantBeSacrificed
            | AbilityDef::ExtraVote { .. }
            | AbilityDef::MayLook { .. }
            | AbilityDef::PlayFromTop { .. }
            | AbilityDef::CastFree { .. }
            | AbilityDef::CardGrant(_)
            | AbilityDef::PlayExiled { .. }
            | AbilityDef::TopRevealed { .. }
            | AbilityDef::AsTurnedFaceUp { .. }
            | AbilityDef::CrewsAs { .. }
            | AbilityDef::Toxic(_)
            | AbilityDef::HexproofFrom(_)
            | AbilityDef::Untargetable(_)
            | AbilityDef::PlayerStatic { .. }
            | AbilityDef::OpeningHand
            | AbilityDef::PlotLess(_)
            | AbilityDef::DashLess(_)
            | AbilityDef::TargetedLife(_)
            | AbilityDef::AttachOnly(_)
            | AbilityDef::OpeningHandReveal(_)
            | AbilityDef::TriggerAgain { .. }
            | AbilityDef::Static(_)
            | AbilityDef::Replacement(_)
            | AbilityDef::Modal(_)
            | AbilityDef::EntersAsCopy(..)
            | AbilityDef::AsEntersChoose(_) => &[],
        }
    }

    /// "You may have this permanent enter with ..." (unleash, CR 702.98a)
    /// or "enters with your choice of ...": its controller is asked as it
    /// enters.
    pub const fn enters_may(&self) -> bool {
        matches!(
            self,
            AbilityDef::Replacement(ReplacementAbility {
                replacement: Replacement::EnterWithCountersMay { .. }
                    | Replacement::EnterWithCounterChoice { .. }
                    | Replacement::EnterWithTwoCountersOf { .. }
                    | Replacement::EnterDevour { .. }
                    | Replacement::EnterAmplify(_)
                    | Replacement::EnterExileGraveyard { .. }
                    | Replacement::EnterDoing
                    | Replacement::EnterUnderOpponent
                    | Replacement::EnterTribute(_)
                    | Replacement::EnterReadAhead
                    | Replacement::EnterTappedUnlessPay(_)
                    | Replacement::EnterTappedUnlessReveal { .. },
                ..
            })
        )
    }

    /// Whether this ability names the Aura or Equipment that grants it
    /// (`Recipient::Granter`, `SacCost::Granter`): each grant of it is
    /// then its own ability, carrying its granter.
    pub fn names_granter(&self) -> bool {
        if let AbilityDef::Activated(a) = self
            && a.cost.sacrifice == Some(SacCost::Granter)
        {
            return true;
        }
        self.all_effects().iter().any(|e| e.names_granter())
    }

    /// Every effect this ability can apply, across modes and "you may"
    /// clauses, for static inspection.
    pub fn all_effects(&self) -> Vec<&Effect> {
        let mut out = Vec::new();
        match self {
            AbilityDef::Modal(modes) => {
                for m in modes {
                    for e in &m.effects {
                        walk(e, &mut out);
                    }
                }
            }
            other => {
                for e in other.effects() {
                    walk(e, &mut out);
                }
            }
        }
        out
    }
}

/// Every effect of `e`, itself first, then those nested in it (the
/// conditions' and choices' effects), in printed order.
fn walk<'a>(e: &'a Effect, out: &mut Vec<&'a Effect>) {
    out.push(e);
    if let Effect::YouMay(inner)
    | Effect::PlayerMay { effects: inner, .. }
    | Effect::PlayerDoes { effects: inner, .. }
    | Effect::AnyPlayerMay { effects: inner, .. }
    | Effect::IfKicked(inner)
    | Effect::IfYouDo(inner)
    | Effect::IfYouDoOr(_, inner)
    | Effect::Otherwise(inner)
    | Effect::IfCondition(_, inner)
    | Effect::IfTarget { then: inner, .. }
    | Effect::IfCard { then: inner, .. }
    | Effect::IfThisWay { then: inner, .. }
    | Effect::IfExcessDamage(inner)
    | Effect::FixAmount { then: inner, .. }
    | Effect::IfAny { then: inner, .. }
    | Effect::OneOf(inner)
    | Effect::Lasting { effects: inner, .. }
    | Effect::RepeatEach { effects: inner, .. }
    | Effect::ForEachTargetController(inner)
    | Effect::UnlessPays { effects: inner, .. }
    | Effect::UnlessPaysCost { effects: inner, .. }
    | Effect::UnlessSacrifices { effects: inner, .. }
    | Effect::SpendOnly { effects: inner, .. }
    | Effect::SpendRider { effects: inner, .. }
    | Effect::Repeat { effects: inner, .. }
    | Effect::CumulativeUpkeepDo(inner)
    | Effect::WithX { then: inner, .. }
    | Effect::RepeatProcessWhile(inner) = e
    {
        for i in inner {
            walk(i, out);
        }
    }
    if let Effect::FlipUntilLoseOrStop { tiers } = e {
        for i in tiers.iter().flatten() {
            walk(i, out);
        }
    }
    if let Effect::IfRolledAtLeast(_, inner) = e {
        for i in inner {
            walk(i, out);
        }
    }
    if let Effect::FlipCoin { won, lost, .. } = e {
        for i in won.iter().chain(lost) {
            walk(i, out);
        }
    }
    if let Effect::Clash { won } = e {
        for i in won {
            walk(i, out);
        }
    }
    if let Effect::UnlessYou { act, effects } = e {
        for i in act.iter().chain(effects) {
            walk(i, out);
        }
    }
    if let Effect::RollDie { rows, .. } = e {
        for i in rows.iter().flat_map(|r| &r.effects) {
            walk(i, out);
        }
    }
    if let Effect::Instead { base, alt, .. } = e {
        for i in base.iter().chain(alt) {
            walk(i, out);
        }
    }
    if let Effect::Modes(modes) = e {
        for m in modes {
            for i in &m.effects {
                walk(i, out);
            }
        }
    }
}

impl Effect {
    /// This effect and every effect nested in it (`walk`).
    pub fn with_nested(&self) -> Vec<&Effect> {
        let mut out = Vec::new();
        walk(self, &mut out);
        out
    }
}

/// Printed characteristics plus abilities (CR 109.3, 200.1).
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // independent facts
pub struct CardDef {
    pub name: String,
    /// How the card's faces relate (CR 709, 712, 715); see `faces`.
    pub layout: Layout,
    /// Variable amounts the card's effects use (`Num::Count`).
    pub counts: Vec<CountExpr>,
    /// The card's other faces, registered as their own definitions: an
    /// adventurer's or omen's spell (CR 715), a double-faced card's other
    /// face (CR 712), a split card's halves (CR 709).
    pub faces: Vec<CardRef>,
    pub mana_cost: ManaCost,
    /// Color indicator (CR 204), for cards whose color is not their cost's.
    pub color_indicator: Option<ColorSet>,
    pub supertypes: SupertypeSet,
    pub types: TypeSet,
    pub subtypes: Vec<String>,
    pub power: Option<i32>,
    pub toughness: Option<i32>,
    pub keywords: KeywordSet,
    pub abilities: Vec<AbilityDef>,
    pub oracle_text: String,
    /// A token definition (CR 111): created by effects, never in a deck.
    pub token: bool,
    /// An emblem definition (CR 114): not a card, lives in the command zone.
    pub emblem: bool,
    /// A planeswalker's printed loyalty (CR 306.5b).
    pub loyalty: u32,
    /// A battle's printed defense (CR 310.4a).
    pub defense: u32,
    /// A dungeon card's rooms (CR 309.4), topmost first; empty for any
    /// other card.
    #[serde(default)]
    pub rooms: Vec<Room>,
    /// A Room's definitions, one per unlock state (CR 709.5): set by
    /// `CardPool::add_room_doors` on the split card, its halves, and the
    /// fully locked and fully unlocked states.
    #[serde(default)]
    pub doors: Option<Box<RoomDoors>>,
    /// A fused split spell (CR 702.102b-d, `CardPool::add_fused`): its
    /// spell ability is the left half's targets and effects followed by
    /// the right half's, which start at these indices (effect, target), as
    /// a combined mode's `Mode::split`.
    #[serde(default)]
    pub fused: Option<(u16, u16)>,
    /// A Class's levels (CR 716) or a Case's unsolved and solved states
    /// (CR 719), in order, the first the card itself: each a definition
    /// with the abilities it has then. Set by `CardPool::set_stages` on
    /// every one of them; empty for other cards.
    #[serde(default)]
    pub stages: Vec<CardRef>,
    /// Ascend, start your engines!, and becoming day as it enters
    /// (`Marks`).
    #[serde(default)]
    pub marks: Marks,
    /// What this card's copy effects add to the copiable values of what
    /// they copy (CR 707.9b).
    pub copy_except: Option<CopyExcept>,
    /// Filled in by `CardPool::add`: `subtypes` interned.
    #[serde(skip)]
    pub subtype_ids: SubtypeSet,
    /// Filled in by `CardPool::add`: `abilities` registered in the pool.
    #[serde(skip)]
    pub ability_ids: AbilitySet,
    /// Filled in by `CardPool::add`: `copy_except` interned and registered.
    #[serde(skip)]
    pub except_subtype_ids: SubtypeSet,
    #[serde(skip)]
    pub except_ability_ids: AbilitySet,
    #[serde(skip)]
    pub except_flags: DefFlags,
    /// "As an additional cost to cast this spell, ..." (CR 601.2b, 118.8):
    /// sacrifice, discard, or life paid alongside the mana cost.
    pub additional: Cost,
    /// "As an additional cost to cast this spell, sacrifice a creature or
    /// pay {3}{B}" (CR 601.2b): the other of two additional costs, of which
    /// the caster pays one, chosen as the spell is cast. `additional` is
    /// the one printed first.
    #[serde(default)]
    pub additional_or: Option<Box<Cost>>,
    /// Kicker (CR 702.33): an optional additional mana cost chosen as the
    /// spell is cast.
    pub kicker: Option<Box<ManaCost>>,
    /// The second of two kicker costs ("Kicker {R} and/or {W}", CR
    /// 702.33f): either, both or neither may be paid. The cast's kick
    /// count (`CastInfo::kicks`) then holds which were paid: 1 the first,
    /// 2 the second, 3 both (`CastInfo::times_kicked`).
    #[serde(default)]
    pub kicker2: Option<Box<ManaCost>>,
    /// A kicker cost that isn't mana ("Kicker—Sacrifice two lands.", CR
    /// 702.33a): paid with the other costs when the spell is kicked, a
    /// permanent it chooses settled after targets like an additional
    /// cost's (`kicker` is then its mana part, "Kicker—{2}{R}, Sacrifice
    /// a land."). Such a card has no
    /// additional cost of its own.
    #[serde(default)]
    pub kicker_cost: Option<Box<Cost>>,
    /// The spell's targets from this index on are chosen only if it was
    /// kicked ("If this spell was kicked, return another target permanent
    /// card ...", CR 601.2c).
    #[serde(default)]
    pub kicker_targets: Option<u8>,
    /// What this spell's own text takes off its cost (affinity).
    pub self_cost: Option<SelfCost>,
    /// "You may cast this creature from your graveyard if you pay {1} more
    /// to cast it for each other creature card in your graveyard." (Risen
    /// Executioner): generic mana `.0` times the count, added when cast
    /// from the graveyard (CR 601.2f).
    #[serde(default)]
    pub grave_more: Option<(u32, Num)>,
    /// "Disguise {5}{R}. This cost is reduced by {1} for each instant and
    /// sorcery card in your graveyard." (Fugitive Codebreaker): what the
    /// card's text takes off its morph or disguise cost as it is turned
    /// face up (CR 601.2f, 702.168).
    #[serde(default)]
    pub morph_less: Option<SelfCost>,
    /// "This spell costs {3} less to cast if it targets a tapped
    /// creature" (negative) or "{2} more ... a Dragon": generic mana, and
    /// what the first target must match.
    pub target_cost: Option<Box<(i32, ObjFilter)>>,
    /// With `target_cost`: one mana of each of these colors less too
    /// ("This spell costs {1}{U} less to cast if it targets an instant or
    /// sorcery spell", CR 118.7b: generic mana instead where the cost has
    /// none of that color).
    #[serde(default)]
    pub target_cost_colors: crate::mana::ColorSet,
    /// "This spell costs {3} less to cast if a creature died this turn":
    /// generic mana, and the pool's condition index.
    pub cond_cost: Option<(i32, u16)>,
    /// A second one, applied on its own: "This spell costs {1} less to
    /// cast if you control an artifact and {1} less to cast if you
    /// control an enchantment." (Assassin's Ink).
    #[serde(default)]
    pub cond_cost2: Option<(i32, u16)>,
    /// Colored mana the spell's own reduction takes off too, by color
    /// (white, blue, black, red, green): with `cond_cost`, while its
    /// condition holds ("This spell costs {2}{U} less to cast if you've
    /// cast an instant or sorcery spell this turn."); with `self_cost`,
    /// that many for each it counts ("This spell costs {G} less to cast
    /// for each green creature you control."). Where the cost has less of
    /// a color, generic mana instead (CR 601.2f).
    #[serde(default)]
    pub less_colors: [u8; 5],
    /// "You may activate each of those abilities only once each turn."
    /// (Locus of Enlightenment): each activated ability it has from the
    /// cards exiled with it (its craft materials, `AddActivatedOf`) may be
    /// activated once each turn (`GameState::once_granted`).
    #[serde(default)]
    pub granted_once: bool,
    /// "This spell can't be countered." (CR 101.2: a spell or ability
    /// that would counter it does nothing to it).
    #[serde(default)]
    pub uncounterable: bool,
    /// "You can't choose an untapped creature as this spell's target as
    /// you cast it." (Enthralling Hold; CR 601.2c): the Aura spell's cast
    /// target (`cast_targets`) must be tapped; its enchant restriction,
    /// judged on resolution and after, doesn't say so.
    #[serde(default)]
    pub cast_target_tapped: bool,
    /// "This spell can't be copied." (CR 101.2: an effect that would copy
    /// it makes no copy; Choreographed Sparks).
    #[serde(default)]
    pub uncopyable: bool,
    /// "X can't be greater than the number of players in the game." (Open
    /// the Way; CR 107.3): the X announced for the spell is at most the
    /// players still in the game.
    #[serde(default)]
    pub x_max_players: bool,
    /// "If X is 5 or more, this spell can't be countered and the damage
    /// can't be prevented." (Banefire), "Spell mastery — If there are two
    /// or more instant and/or sorcery cards in your graveyard, this spell
    /// can't be countered." (Exquisite Firecraft): the pool's condition,
    /// judged for the spell's controller when an effect would counter it
    /// (CR 101.2) and, with `unpreventable`, as it resolves (CR 615.12).
    #[serde(default)]
    pub uncounterable_if: Option<(u16, bool)>,
    /// Buyback (CR 702.27): an optional additional cost; if paid, the
    /// spell goes to its owner's hand as it resolves.
    pub buyback: Option<Box<ManaCost>>,
    /// "Buyback—Sacrifice a land." (CR 702.27a): a buyback cost that
    /// sacrifices a matching permanent, chosen as buyback is decided.
    pub buyback_sacrifice: Option<Box<ObjFilter>>,
    /// "Buyback—Discard two cards." (Demonic Collusion): a buyback cost
    /// of this many cards of the caster's choice, discarded as the costs
    /// are paid.
    #[serde(default)]
    pub buyback_discard: u8,
    /// Morph, megamorph, or disguise (CR 702.37, 702.168): cast face down
    /// for {3}, turned face up for this cost ("Morph—Pay 5 life.",
    /// "Morph—Discard a card.", "Morph—Return a Bird you control to its
    /// owner's hand.": CR 702.37a allows any cost).
    pub morph: Option<Box<(Cost, MorphKind)>>,
    /// Evoke (CR 702.74): an alternative cost; an evoked permanent is
    /// sacrificed as it enters.
    pub evoke: Option<Box<ManaCost>>,
    /// Dash (CR 702.109): an alternative cost; a dashed permanent has
    /// haste and returns to its owner's hand at the next end step.
    pub dash: Option<Box<ManaCost>>,
    /// Warp (CR 702.185): cast from the hand for this cost instead; the
    /// permanent is exiled at the beginning of the next end step, and may
    /// be cast from exile on a later turn.
    #[serde(default)]
    pub warp: Option<Box<ManaCost>>,
    /// "Warp—{B}, Pay 2 life." (Timeline Culler; CR 702.185a, 119.4): life
    /// paid with the warp cost's mana.
    #[serde(default)]
    pub warp_life: u8,
    /// "You may cast this card from your graveyard using its warp
    /// ability." (Timeline Culler; CR 601.3): the warp cost may be paid to
    /// cast it from its owner's graveyard too, with its usual timing.
    #[serde(default)]
    pub warp_graveyard: bool,
    /// "You may cast this card from your graveyard using its blitz
    /// ability." (Tenacious Underdog; CR 601.3, 702.152a): the blitz cost
    /// (its alternative cost) may be paid to cast it from its owner's
    /// graveyard too, with its usual timing.
    #[serde(default)]
    pub blitz_graveyard: bool,
    /// Sneak (CR 702.190): during its controller's declare blockers step,
    /// cast for this cost, returning an unblocked attacker they control to
    /// its owner's hand, instead of its mana cost; the permanent enters
    /// tapped and attacking what that creature attacked.
    #[serde(default)]
    pub sneak: Option<Box<ManaCost>>,
    /// Web-slinging (CR 702.188): cast for this cost, returning a tapped
    /// creature its caster controls to its owner's hand, instead of its
    /// mana cost.
    #[serde(default)]
    pub web_slinging: Option<Box<ManaCost>>,
    /// Impending N—[cost] (CR 702.176): cast for this cost instead of its
    /// mana cost, the permanent enters with N time counters; it isn't a
    /// creature while it has one (an ordinary static ability with the
    /// condition `Impending`).
    #[serde(default)]
    pub impending: Option<Box<(u32, ManaCost)>>,
    /// Harmonize (CR 702.180): cast from the graveyard for this cost,
    /// tapping up to one untapped creature its caster controls to reduce
    /// the cost by that creature's power in generic mana; exiled as it
    /// leaves the stack.
    #[serde(default)]
    pub harmonize: Option<Box<ManaCost>>,
    /// Bestow (CR 702.103): an alternative cost; the spell is then an Aura
    /// with enchant creature (`bestow_face`), and the permanent becomes a
    /// creature again when it isn't attached.
    #[serde(default)]
    pub bestow: Option<Box<ManaCost>>,
    /// Filled in by `CardPool::add` for a creature with bestow: the Aura it
    /// is as a bestowed spell or permanent (CR 702.103b: no creature type
    /// or creature subtypes, Aura, enchant creature).
    #[serde(skip)]
    pub bestow_face: Option<CardRef>,
    /// Mutate (CR 702.140): an alternative cost; the spell is then a
    /// mutating creature spell (`mutate_face`) targeting a non-Human
    /// creature its owner owns, and merges with it as it resolves.
    #[serde(default)]
    pub mutate: Option<Box<ManaCost>>,
    /// "You may cast this card from your graveyard using its mutate
    /// ability." (Brokkos, Apex of Forever).
    #[serde(default)]
    pub mutate_graveyard: bool,
    /// Filled in by `CardPool::add` for a creature with mutate: the
    /// mutating creature spell it is when cast for its mutate cost (the
    /// card's characteristics, with the target of CR 702.140a).
    #[serde(skip)]
    pub mutate_face: Option<CardRef>,
    /// Set on a `mutate_face` only: its one target is "target non-Human
    /// creature you own" (CR 702.140a).
    #[serde(skip)]
    pub mutating: bool,
    /// Filled in by `CardPool::add` for an enchantment with
    /// `Effect::BecomeAura`: what it becomes, an Aura with enchant
    /// creature.
    #[serde(skip)]
    pub aura_face: Option<CardRef>,
    /// Conspire (CR 702.78): as it is cast, its caster may tap two
    /// untapped creatures they control that share a color with it; when
    /// they do, the spell is copied.
    #[serde(default)]
    pub conspire: bool,
    /// Compleated (CR 702.150a): it enters with two fewer loyalty counters
    /// for each Phyrexian mana symbol its caster paid with life.
    #[serde(default)]
    pub compleated: bool,
    /// Casualty N (CR 702.153): as it is cast, its caster may sacrifice a
    /// creature with power N or greater; when they do, the spell is
    /// copied. 0: none.
    #[serde(default)]
    pub casualty: u8,
    /// Storm (CR 702.40): "When you cast this spell, copy it for each spell
    /// cast before it this turn."
    #[serde(default)]
    pub storm: bool,
    /// Gravestorm (CR 702.69): "When you cast this spell, copy it for
    /// each permanent put into a graveyard this turn."
    #[serde(default)]
    pub gravestorm: bool,
    /// Dredge N (CR 702.52): "If you would draw a card, you may mill N
    /// cards instead. If you do, return this card from your graveyard to
    /// your hand." 0: none.
    #[serde(default)]
    pub dredge: u8,
    /// Disturb (CR 702.146): on a transforming card's front face, the card
    /// may be cast transformed from its owner's graveyard for this cost.
    #[serde(default)]
    pub disturb: Option<Box<ManaCost>>,
    /// "If this would be put into a graveyard from anywhere, exile it
    /// instead." (a disturb card's back face, CR 614.1a).
    #[serde(default)]
    pub graveyard_exile: bool,
    /// CR 607.2a: an ability of this card refers to the cards exiled with
    /// it ("cards exiled with this artifact"), so what its triggered and
    /// activated abilities exile is linked to it
    /// (`GameState::linked_exiles`).
    #[serde(default)]
    pub links_exile: bool,
    /// Multikicker (CR 702.33c): a kicker cost paid any number of times.
    #[serde(default)]
    pub multikicker: Option<Box<ManaCost>>,
    /// Replicate (CR 702.56): an additional cost paid any number of times;
    /// as the spell is cast, it is copied once for each time.
    #[serde(default)]
    pub replicate: Option<ManaCost>,
    /// "Replicate—Pay {E}{E}{E}." (Reiterating Bolt): the energy each
    /// replicate payment takes (`replicate` is then no mana).
    #[serde(default)]
    pub replicate_energy: u8,
    /// Teamwork N: "As an additional cost to cast this spell, you may tap
    /// any number of creatures you control with total power N or more."
    /// 0: none.
    #[serde(default)]
    pub teamwork: u8,
    /// "As an additional cost to cast this spell, you may collect evidence
    /// 6." / "... you may blight 1." (CR 601.2b): an optional additional
    /// cost without mana, chosen as the spell is cast; "if evidence was
    /// collected" and "if this spell's additional cost was paid" read it
    /// (`StaticCondition::OptionalCostPaid`).
    #[serde(default)]
    pub optional_cost: Option<Box<Cost>>,
    /// "As an additional cost to cast this spell, you may exile any number
    /// of white cards from your hand. This spell costs {2} less to cast
    /// for each card exiled this way." (the Kamigawa Marches, CR 601.2b,
    /// 601.2f): the cards matching the filter, chosen one at a time as the
    /// spell is cast (before X), each taking `less` generic mana off its
    /// total cost; they are exiled as the costs are paid.
    #[serde(default)]
    pub hand_exile_less: Option<Box<(ObjFilter, u8)>>,
    /// Ripple N (CR 702.60): as it is cast, its caster may reveal the top
    /// N cards of their library and cast those with the same name free.
    /// 0: none.
    #[serde(default)]
    pub ripple: u8,
    /// "Enchanted creature ... is goaded" (CR 701.15): the permanent's
    /// static ability grants "attacks each combat if able"; this marks
    /// that what it is attached to attacks a player other than the
    /// permanent's controller if able.
    #[serde(default)]
    pub goads: bool,
    /// Overload (CR 702.96): an alternative cost; an overloaded spell's
    /// text has "each" for "target" (`overload_face`).
    #[serde(default)]
    pub overload: Option<Box<ManaCost>>,
    /// Filled in by `CardPool::add` for a spell with overload: the spell
    /// as cast overloaded, without targets (CR 702.96b). It resolves once
    /// for each object or player the card's target spec matches.
    #[serde(skip)]
    pub overload_face: Option<CardRef>,
    /// Prototype (CR 702.160a, 718): the alternative mana cost, power,
    /// and toughness. Cast prototyped (the card's alternative cost, CR
    /// 118.9), the spell and its permanent are `prototype_face`: the card
    /// with those characteristics and the cost's colors (CR 718.3b).
    #[serde(default)]
    pub prototype: Option<Box<(ManaCost, i32, i32)>>,
    #[serde(default)]
    pub prototype_face: Option<CardRef>,
    /// Blitz (CR 702.152a): the card's alternative cost (`alt_cost`) is its
    /// blitz cost; cast for it, the permanent is `AltCast::Blitz`.
    #[serde(default)]
    pub blitz: bool,
    /// Haunt (CR 702.55): "When the creature it haunts dies, ...", the
    /// ability a card exiled haunting a creature has: a delayed trigger
    /// about that creature, created as the card is exiled
    /// (`Effect::ExileHaunting`), whose source is the card in exile.
    #[serde(default)]
    pub haunted: Option<AbilityId>,
    /// Reconfigure (CR 702.151): this Equipment creature may be attached
    /// to a creature (CR 301.5c), and isn't a creature while attached.
    #[serde(default)]
    pub reconfigure: bool,
    /// Read ahead (CR 702.155): a Saga entering with lore counters
    /// triggers only the chapter it starts at.
    #[serde(default)]
    pub read_ahead: bool,
    /// Haunt on an instant or sorcery (CR 702.55a): "When this spell is
    /// put into a graveyard during its resolution, exile it haunting
    /// target creature.", triggered as the resolved spell goes there.
    #[serde(default)]
    pub haunt_spell: Option<AbilityId>,
    /// Prowl (CR 702.76a): the card's alternative cost (`alt_cost`) is its
    /// prowl cost; cast for it, the permanent is `AltCast::Prowl`.
    #[serde(default)]
    pub prowl: bool,
    /// Emerge (CR 702.119a): the card's alternative cost (`alt_cost`) is
    /// its emerge cost with a creature sacrificed, reduced by that
    /// creature's mana value.
    #[serde(default)]
    pub emerge: bool,
    /// Offering (CR 702.48a): the card's alternative cost (`alt_cost`) is
    /// its mana cost with a permanent of the quality sacrificed, reduced
    /// by that permanent's mana cost (colored mana included, CR 702.48c),
    /// and the spell may then be cast any time its caster could cast an
    /// instant.
    #[serde(default)]
    pub offering: bool,
    /// Awaken N (CR 702.113): an alternative cost; cast for it, the spell
    /// also puts N +1/+1 counters on target land you control, which
    /// becomes a 0/0 Elemental creature with haste (`awaken_face`).
    #[serde(default)]
    pub awaken: Option<(u8, Box<ManaCost>)>,
    /// Filled in by `CardPool::add` for a spell with awaken: the spell as
    /// cast for its awaken cost, with the land target and the effects
    /// after its own (CR 702.113a).
    #[serde(skip)]
    pub awaken_face: Option<CardRef>,
    /// Cleave (CR 702.148): the spell ability with the bracketed words
    /// removed, cast for the card's alternative cost (`alt_cost`).
    #[serde(default)]
    pub cleaved: Option<Box<AbilityDef>>,
    /// Filled in by `CardPool::add` for a spell with cleave: the spell as
    /// cast for its cleave cost (CR 702.148a).
    #[serde(skip)]
    pub cleave_face: Option<CardRef>,
    /// Splice onto Arcane (CR 702.47): revealed from hand as an Arcane
    /// spell is cast, this cost paid on top, the card's effects (and
    /// targets) are added to that spell. Mana, or mana and a permanent
    /// chosen (sacrificed, returned, tapped) or cards exiled from the
    /// graveyard ("Splice onto Arcane—Sacrifice two Mountains.").
    #[serde(default)]
    pub splice: Option<Box<Cost>>,
    /// "Splice onto instant or sorcery" (CR 702.47a): `splice` is spliced
    /// onto an instant or sorcery spell rather than an Arcane one.
    #[serde(default)]
    pub splice_instant_sorcery: bool,
    /// "You may sacrifice a Mountain rather than pay this spell's mana
    /// cost." (CR 118.9): an alternative cost the card itself offers.
    pub alt_cost: Option<Box<AltCost>>,
    /// "This spell has flash as long as you control a Merfolk." (CR
    /// 702.8): the pool condition under which the card may be cast as
    /// though it had flash.
    pub flash_if: Option<u16>,
    /// "If this spell was kicked, it has split second." (Molten
    /// Disaster), "This spell has cascade as long as there are four or
    /// more card types among cards in your graveyard." (Bloodbraid
    /// Marauder): keywords the spell has on the stack if the pool
    /// condition holds as it becomes cast (CR 601.2i), judged once then.
    #[serde(default)]
    pub keywords_if: Option<(KeywordSet, u16)>,
    /// "You may cast this spell as though it had flash. If you cast it any
    /// time a sorcery couldn't have been cast, the controller of the
    /// permanent it becomes sacrifices it at the beginning of the next
    /// cleanup step." (Spider Climb).
    pub flash_cleanup: bool,
    /// "If a spell or ability an opponent controls causes you to discard
    /// this card, put it onto the battlefield instead of putting it into
    /// your graveyard." (Wilt-Leaf Liege, CR 701.9b, 614.1): a discard
    /// made by a resolving spell or ability another player controls.
    #[serde(default)]
    pub opponent_discard_enters: bool,
    /// "... put it onto the battlefield with two +1/+1 counters on it
    /// instead ..." (Dodecapod): the +1/+1 counters it enters with.
    #[serde(default)]
    pub opponent_discard_counters: u8,
    /// "secretly choose" (CR 607.2a, A Killer Among Us): the choices its
    /// `Effect::ChooseKept` keeps on the permanent are hidden from the
    /// other players (`OBJ_SECRET_CHOICE`).
    #[serde(default)]
    pub secret_choice: bool,
    /// "You may cast this spell as though it had flash if you behold a
    /// Dragon as an additional cost to cast it." (Molten Exhale): cast any
    /// time a sorcery couldn't have been, it takes the first of its two
    /// additional costs (the behold, not nothing; CR 601.2b).
    pub flash_with_additional: bool,
    /// How many of a spell's targets it has unless it was kicked: those
    /// after are declared by "If this spell was kicked, ..." and chosen
    /// only if it was (CR 601.2c, 702.33).
    pub unkicked_targets: Option<u8>,
    /// How many of a spell's first targets a kicked spell doesn't have:
    /// "If this spell was kicked, instead any number of target creatures
    /// you control gain indestructible" names its own targets, which
    /// replace the others (CR 601.2c); the kicked spell's targets are
    /// those after, numbered from 0.
    #[serde(default)]
    pub kicked_drops: Option<u8>,
    /// The pool condition an `AsCast` condition of the spell judges as it
    /// is cast.
    pub cast_snapshot: Option<u16>,
    /// "Cast this spell only during combat." / "... only if you control a
    /// creature." (CR 601.3): the pool condition the caster must meet to
    /// cast the card.
    pub cast_only: Option<u16>,
    /// Offspring (CR 702.175): an optional additional cost; if paid, a 1/1
    /// token copy is created as the permanent enters.
    pub offspring: Option<Box<ManaCost>>,
    /// Bargain (CR 702.166): "You may sacrifice an artifact, enchantment,
    /// or token as you cast this spell."
    pub bargain: bool,
    /// "This effect doesn't remove this Aura.": protection the Aura grants
    /// doesn't make it fall off (CR 702.16; the state-based check of CR
    /// 704.5m ignores protection for this Aura).
    pub aura_stays: bool,
    /// Strive (CR 207.2c): "This spell costs {2}{W} more to cast for each
    /// target beyond the first." Added as the total cost is determined
    /// (CR 601.2f), after the targets.
    pub strive: Option<Box<ManaCost>>,
    /// Madness (CR 702.35): cast for this cost as it's discarded.
    pub madness: Option<Box<ManaCost>>,
    /// Miracle (CR 702.94): cast for this cost as it's drawn, the first
    /// card its owner drew this turn.
    #[serde(default)]
    pub miracle: Option<Box<ManaCost>>,
    /// Foretell (CR 702.143): exiled from hand for {2}, cast later for
    /// this cost.
    pub foretell: Option<Box<ManaCost>>,
    /// "As this creature transforms into <this face>, ..." (Sephiroth,
    /// One-Winged Angel's Super Nova): effects applied as the permanent
    /// turns to this face, not a triggered ability (CR 614.1c-like: they
    /// use no stack); no targets.
    #[serde(default)]
    pub as_transforms: Option<Box<Vec<Effect>>>,
    /// Plot (CR 702.170): exiled from hand for this cost as a special
    /// action at sorcery speed; cast free as a sorcery on a later turn.
    #[serde(default)]
    pub plot: Option<Box<ManaCost>>,
    /// Suspend N—cost (CR 702.62).
    pub suspend: Option<Box<(u32, ManaCost)>>,
    /// Gift (CR 702.174): "As an additional cost to cast this spell, you
    /// may choose an opponent" (the game's opponent). A promised gift is
    /// kept as the spell's kicker flag (`CastInfo::kicked`), so the
    /// card's "if the gift was promised" sentences are its kicker
    /// conditions. These effects give the gift (to `EachOpponent`): an
    /// instant or sorcery applies them before its other effects as it
    /// resolves (CR 702.174j); a permanent has them as its own triggered
    /// ability ("When this permanent enters, if its gift cost was paid").
    #[serde(default)]
    pub gift: Option<Box<Vec<Effect>>>,
    /// Spree (CR 702.172): the additional cost of each of the spell's
    /// modes, in order. The modal ability's modes are then every nonempty
    /// set of them, the set with bits `b` at index `b - 1` (at most three
    /// modes: seven sets); the caster chooses one and pays its costs.
    #[serde(default)]
    pub spree: Vec<ManaCost>,
    /// Tiered (CR 702.183): the additional cost of each mode of the
    /// spell's "choose one" modal ability, in order; the caster chooses
    /// exactly one mode and pays its cost.
    #[serde(default)]
    pub tiered: Vec<ManaCost>,
    /// "Equip abilities you activate that target this creature cost {2}
    /// less to activate." (CR 601.2f by way of 602.2b): generic mana off
    /// any equip ability whose target is this permanent.
    #[serde(default)]
    pub equip_discount: u8,
    /// With `equip_discount`: "Activated abilities of Equipment you
    /// control that target this creature cost {1} less to activate."
    /// (Bladegraft Aspirant): the discount is off any activated ability
    /// of an Equipment, not only equip abilities.
    #[serde(default)]
    pub equipment_discount: bool,
    /// Entwine (CR 702.42): every mode of a "choose one" spell for this
    /// cost on top.
    pub entwine: Option<Box<ManaCost>>,
    /// Escalate (CR 702.120a) on a "choose one or more" spell: this cost
    /// for each mode chosen beyond the first. (On a "choose one or both"
    /// spell it is `entwine`.) The modes are the sets of modes as bits,
    /// mode index `bits - 1`.
    #[serde(default)]
    pub escalate: Option<Box<ManaCost>>,
    /// "Entwine—Sacrifice three lands.", "Escalate—Discard a card." (CR
    /// 702.42a, 702.120a): a mode cost that isn't mana alone, paid as an
    /// additional cost (`GameState::additional_of`).
    #[serde(default)]
    pub mode_cost: Option<Box<ModeCost>>,
    /// "Choose one. If this spell was cast using teamwork, choose both
    /// instead." (CR 700.2): a modal spell whose sets of more than one mode
    /// may be chosen only while the pooled condition holds as it is cast
    /// (judged for the spell); with `must`, only those sets then.
    #[serde(default)]
    pub modes_if: Option<ModesIf>,
    /// Escape—cost, exile N other cards from your graveyard (CR 702.138).
    pub escape: Option<Box<(ManaCost, u32)>>,
    /// Mayhem—cost: cast from the graveyard for this cost if its owner
    /// discarded it this turn.
    #[serde(default)]
    pub mayhem: Option<Box<ManaCost>>,
    /// Modular N (CR 702.43): enters with N +1/+1 counters (its dies
    /// trigger is an ordinary ability).
    pub modular: u32,
    /// Graft N (CR 702.58a): enters with N +1/+1 counters (its trigger is
    /// an ordinary ability).
    #[serde(default)]
    pub graft: u32,
    /// Vanishing N (CR 702.63a): enters with N time counters (its upkeep
    /// trigger is an ordinary ability).
    #[serde(default)]
    pub vanishing: u32,
    /// Fading N's entering fade counters (CR 702.32a).
    #[serde(default)]
    pub fading: u32,
    /// Flashback (CR 702.34): the spell may be cast from the graveyard for
    /// this cost instead of its mana cost, and is exiled as it leaves the
    /// stack.
    pub flashback: Option<Box<Cost>>,
    /// Retrace (CR 702.81): `flashback` is the card's mana cost and a land
    /// card discarded, and the spell isn't exiled as it leaves the stack.
    #[serde(default)]
    pub retrace: bool,
    /// Beam me up (Star Trek): `flashback` is the beam me up cost and
    /// "return a creature you control to its owner's hand" (a creature
    /// without "can't be beamed up", `Keyword::CantBeBeamedUp`); the spell
    /// is exiled as it leaves the stack, as with flashback.
    #[serde(default)]
    pub beam_me_up: bool,
    /// "You may cast this card from exile." (Khan, Vengeful Heart; CR
    /// 601.3): its owner may cast it from exile, face up, for its costs
    /// and with its usual timing (`PlayerState::exile_cast_cards`).
    #[serde(default)]
    pub exile_cast: bool,
    /// A triggered or activated ability that works while the card is in
    /// exile (`TriggeredAbility::from_exile`, `ActivatedAbility::from_exile`;
    /// CR 113.6, 702.62: a suspended card's "Whenever a time counter is
    /// removed from this card while it's exiled"): such cards are counted
    /// while there (`GameState::exile_works_cards`).
    #[serde(default)]
    pub exile_works: bool,
    /// A static ability that works while the card is in a graveyard: its
    /// condition asks for it there (`StaticCondition::SourceInGraveyard`;
    /// "As long as this card is in your graveyard and you control an
    /// Island, creatures you control have flying.", Wonder; CR 113.6b).
    /// Such cards are counted while there
    /// (`GameState::graveyard_static_cards`) and are sources in the layer
    /// system, never affected.
    #[serde(default)]
    pub graveyard_statics: bool,
    /// "You may cast this card from your graveyard [as long as ...] [by
    /// paying {2}{W} rather than paying its mana cost | by discarding a
    /// card in addition to paying its other costs]" (CR 601.3): `flashback`
    /// holds the cost and `retrace` is set (the card isn't exiled); this
    /// holds the condition and the wording.
    #[serde(default)]
    pub graveyard_cast: Option<Box<GraveyardCast>>,
    /// "If this card is in a graveyard, effects from spells named Flame
    /// Burst count it as a card named Flame Burst." (Pardic Firecat): a
    /// graveyard count of cards named this, for a spell of that name.
    #[serde(default)]
    pub graveyard_alias: Option<String>,
    /// Event kinds any of this definition's triggers (keyword triggers
    /// included) can fire on; see `TriggerSpec::watch_mask`.
    watch_mask: u32,
    /// The same for the abilities a copy exception adds.
    except_watch_mask: u32,
    /// Filled in by `CardPool::add`: the printed characteristics, ready to
    /// clone (CR 109.3 before any effect).
    #[serde(skip)]
    pub printed: Option<crate::state::Characteristics>,
    /// Filled in by `CardPool::add`; see `cast_targets()`.
    #[serde(skip)]
    cast_targets: Vec<TargetSpec>,
    /// Filled in by `CardPool::add`: facts the engine checks on hot paths.
    #[serde(skip)]
    flags: DefFlags,
    /// Filled in by `CardPool::add`: a static ability whose filter looks at
    /// attacking or blocking ("attacking creatures get +1/+0"), so combat
    /// changes must refresh the characteristics cache.
    #[serde(skip)]
    pub combat_static: bool,
    /// Filled in by `CardPool::add`: a static ability granting a
    /// player-level one ("Equipped creature has \"You can't lose the
    /// game ...\"", Cloudsteel Kirin), so `GameState::player_statics_of`
    /// looks at granted abilities while it is on the battlefield.
    #[serde(skip)]
    pub grants_player_static: bool,
    /// Filled in by `CardPool::add`: a static that counts cards in hand
    /// (Empyrial Armor), so hand changes refresh the cache.
    #[serde(skip)]
    pub hand_static: bool,
    /// Filled in by `CardPool::add`: `picks_many_cost`, asked for every
    /// object created (`GameState::pick_cost_cards`).
    #[serde(skip)]
    pub pick_cost: bool,
    /// Filled in by `CardPool::add`: has an `AbilityDef::TargetedLife`
    /// ("Spells your opponents cast that target this creature cost an
    /// additional 3 life"), so a targeting decision looks for one in play.
    #[serde(skip)]
    pub targeted_life: bool,
    /// Filled in by `CardPool::add`: `mana_cost.requirements(0)`, which
    /// the priority listing asks for each hand card.
    #[serde(skip)]
    pub mana_req: crate::mana::ManaRequirement,
    /// Filled in by `CardPool::add`: a static whose condition names a part
    /// of the turn, so step changes refresh the cache.
    #[serde(skip)]
    pub step_static: bool,
    /// Filled in by `CardPool::add`: it has a static ability
    /// (`has_static`), read by the layer pass's fast path for every
    /// permanent on every cache miss.
    #[serde(skip)]
    pub any_static: bool,
    /// Filled in by `CardPool::add`: a static whose condition reads a
    /// record of the turn that changes without a zone change ("as long as
    /// you gained life this turn", "an opponent was dealt damage this
    /// turn"), so the record's first entry each turn refreshes the cache.
    /// (Records kept as objects change zones or gain counters need no
    /// flag: those changes refresh it anyway.)
    #[serde(skip)]
    pub history_static: bool,
    /// Filled in by `CardPool::add`: any way to cast it from the hand
    /// besides its mana cost that the priority listing checks one by one
    /// (evoke, an alternative cost, dash, warp, sneak, web-slinging,
    /// impending, bestow, overload, awaken, face down, suspend, foretell,
    /// plot). Most cards have none, and the listing skips them all.
    #[serde(skip)]
    pub other_casts: bool,
    /// A nonland card with no mana cost (Ancestral Vision, Lotus Bloom):
    /// it can't be cast by paying its mana cost (CR 118.6, 202.1b), only
    /// by an alternative cost or without paying.
    #[serde(default)]
    pub no_mana_cost: bool,
    /// Filled in by `CardPool::add`: what its text asks about the mana
    /// spent to cast it.
    #[serde(skip)]
    pub spent: SpentUse,
    /// Filled in by `CardPool::add` from `AbilityDef::SpendOnlyFrom`: the
    /// permanents whose mana alone may pay for it, and whether only for
    /// its alternative cost.
    #[serde(skip)]
    pub spend_from: Option<(Box<ObjFilter>, bool)>,
    /// Filled in by `CardPool::add`: a Saga's final chapter number (CR
    /// 714.2d), the greatest among its chapter abilities; 0 without any.
    #[serde(skip)]
    pub final_chapter: u8,
}

/// A room of a dungeon card (CR 309.4): its name (flavor, CR 309.4b), the
/// rooms its arrows lead to by index (none for the bottommost room), and
/// its room ability, "When you move your venture marker into this room,
/// <effect>" (CR 309.4c), a triggered ability the engine queues itself.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct Room {
    pub name: String,
    pub next: Vec<u8>,
    pub ability: AbilityDef,
    /// Filled in by `CardPool::add`: `ability` registered.
    #[serde(skip)]
    pub id: AbilityId,
}

/// Abilities that act on a player's designations as the game goes:
/// ascend (CR 702.131b), start your engines! (CR 702.179a), "If it's
/// neither day nor night, it becomes day as this creature enters.", and
/// daybound and nightbound (CR 702.145).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct Marks(pub u8);

impl Marks {
    pub const NONE: Marks = Marks(0);
    pub const ASCEND: Marks = Marks(1);
    pub const ENGINES: Marks = Marks(2);
    pub const BECOMES_DAY: Marks = Marks(4);
    /// Daybound (CR 702.145b): on a transforming card's front face.
    pub const DAYBOUND: Marks = Marks(8);
    /// Nightbound (CR 702.145e): on its back face.
    pub const NIGHTBOUND: Marks = Marks(16);
    /// Storied (CR 702.195a): its controller gets an enduring story.
    pub const STORIED: Marks = Marks(32);
    /// "Damage isn't removed from this creature during cleanup steps."
    /// (Ancient Adamantoise, CR 514.2): kept by the card's definition,
    /// also while it has lost its abilities.
    pub const KEEPS_DAMAGE: Marks = Marks(64);

    pub const fn has(self, m: Marks) -> bool {
        self.0 & m.0 != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// A Room permanent's definitions (CR 709.5): a permanent with a shared
/// type line has the name, mana cost, and rules text of its unlocked
/// halves only, so each set of unlocked doors is a definition of its own:
/// the left half alone, the right half alone, both (`both`: the names,
/// costs, and abilities of the two), or neither (`none`: the shared type
/// line only). `root` is the split card itself.
#[derive(Clone, Copy, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct RoomDoors {
    pub root: CardRef,
    pub left: CardRef,
    pub right: CardRef,
    pub both: CardRef,
    pub none: CardRef,
}

impl RoomDoors {
    /// Which doors (left, right) a permanent with definition `def` has
    /// unlocked (CR 709.5c).
    pub fn unlocked(&self, def: CardRef) -> [bool; 2] {
        [
            def == self.left || def == self.both,
            def == self.right || def == self.both,
        ]
    }

    /// The definition for a set of unlocked doors.
    pub fn def_for(&self, unlocked: [bool; 2]) -> CardRef {
        match unlocked {
            [true, true] => self.both,
            [true, false] => self.left,
            [false, true] => self.right,
            [false, false] => self.none,
        }
    }

    /// A door's half (CR 709.5j).
    pub fn half(&self, door: u8) -> CardRef {
        if door == 0 { self.left } else { self.right }
    }
}

/// Precomputed facts about a definition (see `CardDef::has_triggers` and
/// friends).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default)]
pub struct DefFlags(u64);

impl DefFlags {
    const TRIGGERS: u64 = 1;
    const REPLACEMENTS: u64 = 2;
    const MODIFIES_ENTERING: u64 = 4;
    const ACTIVATED: u64 = 8;
    const CONTROL_STATIC: u64 = 16;
    const EQUIPMENT: u64 = 32;
    const MID_CHOICE: u64 = 64;
    /// A characteristic-defining ability that reads a life total (Ajani's
    /// Avatar): life changes must then invalidate the characteristics cache.
    const LIFE_CDA: u64 = 128;
    const CDA: u64 = 256;
    /// A static ability that changes what spells cost (CR 601.2f).
    const COST_CHANGE: u64 = 512;
    /// "Can't attack unless ..." (`AbilityDef::AttackUnless`).
    const ATTACK_RULE: u64 = 1024;
    /// A static ability that grants an ability ("Enchanted creature has
    /// '{T}: ...'"), so other objects may have abilities their definitions
    /// lack.
    const GRANTS: u64 = 2048;
    /// A static ability whose condition looks at tapped permanents ("as
    /// long as you control no untapped lands"): tapping must then
    /// invalidate the characteristics cache.
    const TAP_STATIC: u64 = 4096;
    /// "As this enters, choose ..." (`AbilityDef::AsEntersChoose`): a
    /// question as the permanent enters, however it does.
    const ENTERS_CHOICE: u64 = 8192;
    /// A mana ability whose mana is restricted (`AbilityDef::RestrictedMana`):
    /// payment then looks for such sources.
    const RESTRICTED_MANA: u64 = 16384;
    /// A static ability that reads this turn's history or step
    /// (`CardDef::hand_static`, `step_static`): casts and step changes then
    /// look for such permanents.
    const TURN_STATIC: u64 = 32768;
    /// An activated mana ability (CR 605.1a) that payment may activate
    /// (`AbilityDef::Activated` adding mana, not `TapForMana`): payment
    /// then looks for such abilities when plain sources fall short.
    const MANA_ABILITY: u64 = 65536;
    /// A condition on the mana spent to cast the spell that triggered an
    /// ability (`StaticCondition::ManaSpent` with `that`): casts then
    /// record what was spent.
    const SPENT_WATCH: u64 = 131_072;
    /// Valiant (`TriggerSpec::TargetedByYouFirstTime`): targeting then
    /// records which permanents their controllers targeted this turn.
    const VALIANT: u64 = 262_144;
    /// A triggered mana ability (`AbilityDef::ManaTrigger`, CR 605.1b):
    /// tapping for mana and payment then look for such sources.
    const MANA_TRIGGER: u64 = 524_288;
    /// A state trigger (`TriggerSpec::State`, CR 603.8): priority then
    /// checks its condition.
    const STATE_TRIGGER: u64 = 1_048_576;
    /// A triggered ability that works from the graveyard
    /// (`TriggeredAbility::from_graveyard`): cards with one are counted
    /// while there (`GameState::graveyard_trigger_cards`).
    const GRAVEYARD_TRIGGER: u64 = 2_097_152;
    /// Ascend, start your engines!, or becoming day as it enters
    /// (`CardDef::marks`): state-based actions and entering then look.
    const MARKS: u64 = 4_194_304;
    /// Banding (CR 702.22): combat then looks for bands.
    const BANDING: u64 = 8_388_608;
    /// A Room (`CardDef::doors`): priority then offers its locked doors.
    const ROOM: u64 = 16_777_216;
    /// A Saga with chapter abilities (`CardDef::final_chapter`, CR 714):
    /// the precombat main phase and state-based actions then look.
    const SAGA: u64 = 33_554_432;
    /// A player-level static ability (`AbilityDef::PlayerStatic`): land
    /// plays, player targeting, and casting then look for such sources.
    const PLAYER_STATIC: u64 = 67_108_864;
    /// Playing from or revealing the top of a library
    /// (`AbilityDef::PlayFromTop`, `TopRevealed`): priority then looks
    /// at the top card.
    const TOP_PLAY: u64 = 134_217_728;
    /// An activated ability another player may activate ("Any player may
    /// activate this ability."): priority then looks at other players'
    /// permanents.
    const FOREIGN_ACTIVATED: u64 = 268_435_456;
    /// Of `GRANTS`, a grant that could give a triggered ability: a granted
    /// ability that isn't an activated or plain mana ability, or a
    /// keyword that is a triggered ability (`CardPool::grants_triggers`).
    /// Trigger detection looks past definitions only while such a grant
    /// exists ("Enchanted land has '{T}, Pay 1 life: Draw a card.'" does
    /// not make every permanent a watcher).
    const TRIGGER_GRANTS: u64 = 536_870_912;
    /// A static ability whose condition or granted abilities read the top
    /// card of a library (`StaticCondition::TopCard`, `CountExpr::LibraryTop`):
    /// the characteristics cache then keys on the top cards.
    const TOP_STATIC: u64 = 1_073_741_824;
    /// A static ability whose condition or count reads cards in exile
    /// (`StaticCondition::reads_exile`, `CountExpr::reads_exile`): a card
    /// entering or leaving exile then bumps the characteristics cache.
    const EXILE_STATIC: u64 = 1 << 38;
    /// A static ability whose condition reads the number of cards in a
    /// library (`StaticCondition::reads_library`): a card entering or
    /// leaving a library then bumps the characteristics cache.
    const LIBRARY_STATIC: u64 = 1 << 59;
    /// A permission to play exiled cards by a counter on them rather than
    /// by a link (`PlayExiledMore::counter`, Tinybones, Bauble Burglar):
    /// offers then walk the exile zones (`GameState::counter_play_sources`).
    const COUNTER_PLAY: u64 = 1 << 40;
    /// A cast trigger "using mana produced by this" (`SpellFrom::
    /// ManaFromThis`): payment then records the permanents it taps
    /// (`GameState::cast_sources`), and casts record what was spent.
    const MANA_FROM_WATCH: u64 = 1 << 42;
    /// A check that the mana spent to cast a spell was less than its mana
    /// value (`StatusQuals::underpaid`, Unravel): the spell checked was
    /// cast before the card that checks it, so while such a card is in
    /// the game (`GameState::spent_watchers`, counted as it is made) every
    /// cast records what was spent.
    const UNDERPAID_WATCH: u64 = 1 << 44;
    /// A triggered ability with `Condition::FirstTime`: while one is on the
    /// battlefield, taps and counters put are counted per object
    /// (`GameState::object_events`).
    const OBJECT_FIRSTS: u64 = 1 << 32;
    /// A `TriggerSpec::TargetedByYourAbility` (or `YouOrYoursTargeted`,
    /// `YouTargeted`) trigger: while one is on the
    /// battlefield, players becoming targets are reported
    /// (`Event::PlayerTargeted`).
    const PLAYER_TARGETED: u64 = 1 << 33;
    /// "can't have counters put on it" (`Keyword::CantHaveCounters`), its
    /// own or granted by a static ability (Blossombind): putting counters
    /// checks the permanent's keywords only while one is on the battlefield.
    const NO_COUNTERS: u64 = 1 << 34;
    /// A static ability that names a permanent or makes it legendary
    /// (`Modification::SetName`, `AddSupertype`): names and the legend
    /// rule then read characteristics (`GameState::renamed`).
    const RENAMES: u64 = 1 << 50;
    /// A token-creation replacement that may ask its controller
    /// (`Replacement::CopiesOfAttached`): creating tokens then may need a
    /// mid-event decision (`GameState::token_copy_sources`).
    const TOKEN_COPIES: u64 = 1 << 51;
    /// "can't be sacrificed", had or granted (`AbilityDef::CantBeSacrificed`):
    /// sacrifices then check it (`GameState::cant_sac_sources`).
    const CANT_SAC: u64 = 1 << 52;
    /// An `Effect::Meld` (Graf Rats): a permanent whose card has one and
    /// whose definition isn't its card's may be melded (CR 712.8g; see
    /// `GameState::mana_value`).
    const MELDS: u64 = 1 << 57;
    /// A static ability with `Modification::OffBattlefieldToo`: cards and
    /// spells off the battlefield then gain types
    /// (`GameState::zone_type_sources`).
    const ZONE_TYPES: u64 = 1 << 58;
    /// A static ability with a type-, subtype- or color-changing part
    /// (layers 4 and 5): a permanent about to enter is then judged by the
    /// characteristics it would have on the battlefield (CR 614.12,
    /// `GameState::type_static_sources`).
    const TYPE_STATICS: u64 = 1 << 61;
    /// `CardDef::granted_once`: activations then check
    /// `GameState::once_granted`.
    const GRANTED_ONCE: u64 = 1 << 54;
    /// `MODIFIES_ENTERING`, for callers outside this module.
    pub const MODIFIES_ENTERING_FLAG: u64 = DefFlags::MODIFIES_ENTERING;

    pub const fn has(self, f: u64) -> bool {
        self.0 & f != 0
    }

    fn set(&mut self, f: u64, on: bool) {
        if on {
            self.0 |= f;
        }
    }

    #[must_use]
    pub const fn union(self, other: DefFlags) -> DefFlags {
        DefFlags(self.0 | other.0)
    }

    pub const fn has_triggers(self) -> bool {
        self.has(DefFlags::TRIGGERS)
    }

    pub const fn has_replacements(self) -> bool {
        self.has(DefFlags::REPLACEMENTS)
    }

    pub const fn has_activated(self) -> bool {
        self.has(DefFlags::ACTIVATED)
    }

    pub const fn has_control_static(self) -> bool {
        self.has(DefFlags::CONTROL_STATIC)
    }

    pub const fn has_mid_choice(self) -> bool {
        self.has(DefFlags::MID_CHOICE)
    }

    pub const fn has_enters_choice(self) -> bool {
        self.has(DefFlags::ENTERS_CHOICE)
    }

    pub const fn has_cda(self) -> bool {
        self.has(DefFlags::CDA)
    }

    pub const fn has_life_cda(self) -> bool {
        self.has(DefFlags::LIFE_CDA)
    }

    pub const fn has_turn_static(self) -> bool {
        self.has(DefFlags::TURN_STATIC)
    }

    pub const fn has_tap_static(self) -> bool {
        self.has(DefFlags::TAP_STATIC)
    }

    pub const fn has_cost_change(self) -> bool {
        self.has(DefFlags::COST_CHANGE)
    }

    pub const fn has_attack_rule(self) -> bool {
        self.has(DefFlags::ATTACK_RULE)
    }

    pub const fn grants_abilities(self) -> bool {
        self.has(DefFlags::GRANTS)
    }

    pub const fn grants_triggers(self) -> bool {
        self.has(DefFlags::TRIGGER_GRANTS)
    }

    pub const fn has_restricted_mana(self) -> bool {
        self.has(DefFlags::RESTRICTED_MANA)
    }

    pub const fn has_mana_ability(self) -> bool {
        self.has(DefFlags::MANA_ABILITY)
    }

    pub const fn watches_spent(self) -> bool {
        self.has(DefFlags::SPENT_WATCH)
    }

    pub const fn has_valiant(self) -> bool {
        self.has(DefFlags::VALIANT)
    }

    pub const fn has_mana_trigger(self) -> bool {
        self.has(DefFlags::MANA_TRIGGER)
    }

    pub const fn has_state_trigger(self) -> bool {
        self.has(DefFlags::STATE_TRIGGER)
    }

    pub const fn has_graveyard_trigger(self) -> bool {
        self.has(DefFlags::GRAVEYARD_TRIGGER)
    }

    pub const fn has_marks(self) -> bool {
        self.has(DefFlags::MARKS)
    }

    pub const fn has_banding(self) -> bool {
        self.has(DefFlags::BANDING)
    }

    pub const fn has_room(self) -> bool {
        self.has(DefFlags::ROOM)
    }

    pub const fn has_saga(self) -> bool {
        self.has(DefFlags::SAGA)
    }

    pub const fn has_player_static(self) -> bool {
        self.has(DefFlags::PLAYER_STATIC)
    }

    pub const fn has_top_play(self) -> bool {
        self.has(DefFlags::TOP_PLAY)
    }

    pub const fn has_foreign_activated(self) -> bool {
        self.has(DefFlags::FOREIGN_ACTIVATED)
    }

    pub const fn watches_mana_from(self) -> bool {
        self.has(DefFlags::MANA_FROM_WATCH)
    }

    pub const fn watches_underpaid(self) -> bool {
        self.has(DefFlags::UNDERPAID_WATCH)
    }

    pub const fn has_object_firsts(self) -> bool {
        self.has(DefFlags::OBJECT_FIRSTS)
    }

    pub const fn watches_player_targets(self) -> bool {
        self.has(DefFlags::PLAYER_TARGETED)
    }

    pub const fn denies_counters(self) -> bool {
        self.has(DefFlags::NO_COUNTERS)
    }

    pub const fn has_top_static(self) -> bool {
        self.has(DefFlags::TOP_STATIC)
    }

    pub const fn has_exile_static(self) -> bool {
        self.has(DefFlags::EXILE_STATIC)
    }

    pub const fn has_library_static(self) -> bool {
        self.has(DefFlags::LIBRARY_STATIC)
    }

    pub const fn has_counter_play(self) -> bool {
        self.has(DefFlags::COUNTER_PLAY)
    }

    pub const fn has_renames(self) -> bool {
        self.has(DefFlags::RENAMES)
    }

    pub const fn has_granted_once(self) -> bool {
        self.has(DefFlags::GRANTED_ONCE)
    }

    pub const fn has_token_copies(self) -> bool {
        self.has(DefFlags::TOKEN_COPIES)
    }

    pub const fn has_meld(self) -> bool {
        self.has(DefFlags::MELDS)
    }

    pub const fn has_zone_types(self) -> bool {
        self.has(DefFlags::ZONE_TYPES)
    }

    pub const fn has_type_statics(self) -> bool {
        self.has(DefFlags::TYPE_STATICS)
    }

    pub const fn has_cant_sac(self) -> bool {
        self.has(DefFlags::CANT_SAC)
    }

    /// Flags describing a list of abilities (and trigger keywords).
    #[allow(clippy::too_many_lines)] // one flag per hot-path fact
    fn of(abilities: &[AbilityDef], keywords: KeywordSet) -> DefFlags {
        let mut flags = DefFlags::default();
        flags.set(
            DefFlags::TRIGGERS,
            keywords.intersects(KeywordSet::TRIGGERED)
                || abilities
                    .iter()
                    .any(|a| matches!(a, AbilityDef::Triggered(t) if t.works_on_battlefield())),
        );
        flags.set(
            DefFlags::GRAVEYARD_TRIGGER,
            abilities
                .iter()
                .any(|a| matches!(a, AbilityDef::Triggered(t) if t.from_graveyard)),
        );
        flags.set(
            DefFlags::REPLACEMENTS,
            abilities.iter().any(
                |a| matches!(a, AbilityDef::Replacement(r) if !matches!(r.replaces, Replaces::Enters)),
            ),
        );
        flags.set(
            DefFlags::MODIFIES_ENTERING,
            abilities.iter().any(
                |a| matches!(a, AbilityDef::Replacement(r) if matches!(r.replaces, Replaces::Enters)),
            ),
        );
        flags.set(
            DefFlags::ACTIVATED,
            abilities
                .iter()
                .any(|a| matches!(a, AbilityDef::Activated(_))),
        );
        flags.set(
            DefFlags::CONTROL_STATIC,
            abilities.iter().any(
                |a| matches!(a, AbilityDef::Static(s) if s.parts.contains(&Modification::Control)),
            ),
        );
        flags.set(
            DefFlags::CDA,
            abilities.iter().any(
                |a| matches!(a, AbilityDef::Static(s) if s.parts.iter().any(Modification::is_cda)),
            ),
        );
        flags.set(
            DefFlags::LIFE_CDA,
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::Static(s) if s.parts.iter().any(|p| matches!(
                    p,
                    Modification::CdaPt { count, .. }
                        | Modification::ModifyPtPer { count, .. } if count.reads_life()
                )) || s.condition.as_ref().is_some_and(StaticCondition::reads_life))
            }),
        );
        flags.set(
            DefFlags::GRANTS,
            // A keyword with a triggered ability ("Equipped creature has
            // prowess") grants that ability too.
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::Static(s) if s.parts.iter().any(|m| match m {
                    Modification::AddAbility(_)
                    | Modification::AddActivatedOf(_)
                    | Modification::AddNonmanaActivatedOf(_) => true,
                    Modification::AddKeywords(ks) => [
                        Keyword::Prowess,
                        Keyword::Exalted,
                        Keyword::Persist,
                        Keyword::Undying,
                        Keyword::Flanking,
                        Keyword::Exploit,
                        Keyword::Decayed,
                    ]
                    .into_iter()
                    .any(|k| ks.contains(k))
                        || ks.intersects(KeywordSet::TRIGGERED),
                    _ => false,
                }))
            }),
        );
        flags.set(
            DefFlags::TOKEN_COPIES,
            abilities.iter().any(|a| {
                matches!(
                    a,
                    AbilityDef::Replacement(ReplacementAbility {
                        replacement: Replacement::CopiesOfAttached { .. },
                        ..
                    })
                )
            }),
        );
        flags.set(
            DefFlags::MELDS,
            abilities.iter().any(|a| {
                a.all_effects()
                    .iter()
                    .any(|e| matches!(e, Effect::Meld { .. }))
            }),
        );
        flags.set(
            DefFlags::ZONE_TYPES,
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::Static(s)
                    if s.parts.iter().any(|m| matches!(m, Modification::OffBattlefieldToo)))
            }),
        );
        flags.set(
            DefFlags::TYPE_STATICS,
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::Static(s)
                    if s.parts.iter().any(|m| matches!(m.layer(), Layer::L4Type | Layer::L5Color)))
            }),
        );
        flags.set(
            DefFlags::RENAMES,
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::Static(s) if s.parts.iter().any(|m| matches!(m,
                    Modification::SetName(_)
                        | Modification::AddSupertype(Supertype::Legendary)
                        // "Aeve isn't legendary if it's a token."
                        | Modification::RemoveSupertype(Supertype::Legendary))))
            }),
        );
        flags.set(
            DefFlags::STATE_TRIGGER,
            abilities.iter().any(
                |a| matches!(a, AbilityDef::Triggered(t) if matches!(t.trigger, TriggerSpec::State(_))),
            ),
        );
        flags.set(
            DefFlags::ATTACK_RULE,
            abilities.iter().any(|a| {
                matches!(
                    a,
                    AbilityDef::AttackUnless { .. } | AbilityDef::CombatTax(_)
                )
            }),
        );
        flags.set(
            DefFlags::TAP_STATIC,
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::Static(s) if matches!(&s.condition,
                Some(StaticCondition::YouControlNone(f)
                    | StaticCondition::SourceIs(f)
                    | StaticCondition::AttachedIs(f)
                    | StaticCondition::DefenderControls { filter: f, .. }) if f.tapped.is_some())
                // "Other tapped creatures you control have
                // deathtouch" (Saryth, the Viper's Fang): whom the
                // static affects changes as permanents tap.
                || s.affected.tapped.is_some()
                // "+1/+1 for each untapped permanent your opponents
                // control" (Copperhoof Vorrac).
                || s.parts.iter().any(|p| matches!(
                    p,
                    Modification::CdaPt { count, .. }
                        | Modification::ModifyPtPer { count, .. } if count.reads_tapped()
                )))
            }),
        );
        flags.set(
            DefFlags::COST_CHANGE,
            abilities
                .iter()
                .any(|a| matches!(a, AbilityDef::CostChange(_))),
        );
        flags.set(
            DefFlags::FOREIGN_ACTIVATED,
            abilities
                .iter()
                .any(|a| matches!(a, AbilityDef::Activated(ab) if ab.activators.is_some())),
        );
        flags.set(
            DefFlags::TOP_PLAY,
            abilities.iter().any(|a| {
                matches!(
                    a,
                    AbilityDef::PlayFromTop { .. } | AbilityDef::TopRevealed { .. }
                )
            }),
        );
        flags.set(
            DefFlags::COUNTER_PLAY,
            abilities.iter().any(
                |a| matches!(a, AbilityDef::PlayExiled { more, .. } if more.counter.is_some()),
            ),
        );
        flags.set(
            DefFlags::EXILE_STATIC,
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::Static(sa)
                    if sa.condition.as_ref().is_some_and(StaticCondition::reads_exile)
                        || sa.parts.iter().any(|m| matches!(m,
                            Modification::CdaPt { count, .. }
                                | Modification::ModifyPtPer { count, .. } if count.reads_exile())
                            || matches!(m, Modification::AddActivatedOf(c) if c.reads_exile())
                            || matches!(m, Modification::ExiledKeywords(_))))
            }),
        );
        flags.set(
            DefFlags::LIBRARY_STATIC,
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::Static(sa)
                    if sa.condition.as_ref().is_some_and(StaticCondition::reads_library))
            }),
        );
        flags.set(
            DefFlags::TOP_STATIC,
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::Static(sa)
                    if matches!(sa.condition, Some(StaticCondition::TopCard(_) | StaticCondition::UnspentMana(_)))
                        || sa.parts.iter().any(|m| matches!(m,
                            Modification::AddActivatedOf(f) if matches!(**f, CountExpr::LibraryTop)))
                        // "for each unspent green mana you have".
                        || sa.parts.iter().any(|m| matches!(m,
                            Modification::CdaPt { count, .. }
                                | Modification::ModifyPtPer { count, .. }
                                if matches!(count, CountExpr::UnspentMana(_)))))
            }),
        );
        // Two "enters" replacements of its own whose order matters: its
        // controller chooses the order as it enters (CR 616.1), with no
        // other replacement in play (`replace::commute` skips the rest).
        let enters: Vec<&Replacement> = abilities
            .iter()
            .filter_map(|a| match a {
                AbilityDef::Replacement(r) if matches!(r.replaces, Replaces::Enters) => {
                    Some(&r.replacement)
                }
                _ => None,
            })
            .collect();
        let orders_own_enters = enters.len() >= 2
            && enters.iter().any(|r| {
                !matches!(
                    r,
                    Replacement::EnterTapped
                        | Replacement::EnterTappedUnless(_)
                        | Replacement::EnterPrepared
                        | Replacement::EnterWithCounters { .. }
                        | Replacement::EnterWithCountersIf { .. }
                        | Replacement::EnterWithCountersMay { .. }
                )
            });
        // Cipher asks whether to encode as the spell resolves (CR 702.99a).
        flags.set(
            DefFlags::MID_CHOICE,
            orders_own_enters
                || keywords.contains(Keyword::Cipher)
                || abilities.iter().any(|a| {
                    matches!(
                        a,
                        AbilityDef::EntersAsCopy(..) | AbilityDef::AsEntersChoose(_)
                    ) || a.enters_may()
                        || a.all_effects().iter().any(|e| e.asks())
                }),
        );
        flags.set(
            DefFlags::MANA_ABILITY,
            abilities
                .iter()
                .any(|a| matches!(a, AbilityDef::Activated(ab) if ab.is_mana_ability())),
        );
        // A "whenever you tap this creature for mana" trigger counts too:
        // tapping for mana is reported (`Event::TappedForMana`) only while
        // a permanent with either is on the battlefield.
        flags.set(
            DefFlags::MANA_TRIGGER,
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::ManaTrigger { .. })
                    || matches!(a, AbilityDef::Triggered(t) if t.trigger.taps_for_mana())
                    || matches!(
                        a,
                        AbilityDef::Replacement(r)
                            if matches!(r.replaces, Replaces::TappedForMana { .. })
                    )
            }),
        );
        flags.set(
            DefFlags::RESTRICTED_MANA,
            abilities
                .iter()
                .any(|a| matches!(a, AbilityDef::RestrictedMana { .. })),
        );
        flags.set(
            DefFlags::ENTERS_CHOICE,
            abilities.iter().any(|a| {
                matches!(
                    a,
                    AbilityDef::AsEntersChoose(_) | AbilityDef::EntersAsCopy(..)
                ) || a.enters_may()
            }),
        );
        flags.set(
            DefFlags::VALIANT,
            abilities
                .iter()
                .any(|a| matches!(a, AbilityDef::Triggered(t) if t.trigger.is_valiant())),
        );
        flags.set(
            DefFlags::NO_COUNTERS,
            keywords.contains(Keyword::CantHaveCounters)
                || abilities.iter().any(|a| {
                    matches!(a, AbilityDef::Static(s) if s.parts.iter().any(|m| matches!(
                        m,
                        Modification::AddKeywords(ks) if ks.contains(Keyword::CantHaveCounters)
                    )))
                }),
        );
        flags.set(
            DefFlags::PLAYER_TARGETED,
            abilities.iter().any(|a| {
                matches!(a, AbilityDef::Triggered(t) if matches!(
                    t.trigger,
                    TriggerSpec::TargetedByYourAbility
                        | TriggerSpec::YouOrYoursTargeted { .. }
                        | TriggerSpec::YouTargeted { .. }
                ))
            }),
        );
        flags.set(
            DefFlags::OBJECT_FIRSTS,
            abilities.iter().any(|a| {
                matches!(
                    a,
                    AbilityDef::Triggered(TriggeredAbility {
                        condition: Some(Condition::FirstTime { .. }),
                        ..
                    })
                )
            }),
        );
        flags
    }
}

impl CardDef {
    /// Printed color (CR 202.2): the color indicator if any, else the mana
    /// cost's colors; none for devoid (CR 702.114a).
    pub fn colors(&self) -> ColorSet {
        if self.keywords.contains(Keyword::Devoid) {
            return ColorSet::default();
        }
        self.color_indicator
            .unwrap_or_else(|| self.mana_cost.colors())
    }

    pub fn is_aura(&self) -> bool {
        self.enchant().is_some()
    }

    /// The Aura's enchant requirement, if it has one.
    pub fn enchant(&self) -> Option<TargetSpec> {
        self.abilities.iter().find_map(|a| match a {
            AbilityDef::Enchant(t) => Some(*t),
            _ => None,
        })
    }

    /// Targets chosen when casting this card (CR 601.2c): a spell's
    /// targets, or an Aura's enchant target.
    pub fn cast_targets(&self) -> &[TargetSpec] {
        &self.cast_targets
    }

    /// The targets the spell needs to be cast at all: without those only
    /// a kicked spell has (CR 601.2c).
    /// The targets a kicked spell chooses (CR 601.2c): all of them, but
    /// for those an "instead" replaces (`kicked_drops`).
    pub fn kicked_cast_targets(&self) -> &[TargetSpec] {
        match self.kicked_drops {
            Some(n) => &self.cast_targets[usize::from(n).min(self.cast_targets.len())..],
            None => &self.cast_targets,
        }
    }

    pub fn unkicked_cast_targets(&self) -> &[TargetSpec] {
        match self.unkicked_targets {
            Some(n) => &self.cast_targets[..usize::from(n).min(self.cast_targets.len())],
            None => &self.cast_targets,
        }
    }

    /// Whether the card does something from its owner's graveyard
    /// (flashback, unearth): such cards are counted per player
    /// (`flashback_in_graveyard`) so listing options skips the graveyard
    /// otherwise.
    pub fn graveyard_active(&self) -> bool {
        self.flashback.is_some()
            || self.warp_graveyard
            || self.blitz_graveyard
            || self.keywords.contains(Keyword::Aftermath)
            || self.harmonize.is_some()
            || self.mutate_graveyard
            || self.disturb.is_some()
            || self.escape.is_some()
            || self.mayhem.is_some()
            || self
                .abilities
                .iter()
                .any(|a| matches!(a, AbilityDef::Activated(ab) if ab.from_graveyard))
    }

    /// Has a static ability (`AbilityDef::Static`): precomputed by
    /// `CardPool::add` (`any_static`).
    pub fn has_static(&self) -> bool {
        self.any_static
    }

    /// Has a printed triggered ability or a keyword that is one. Checked on
    /// every event, so precomputed.
    pub fn has_triggers(&self) -> bool {
        self.flags.has(DefFlags::TRIGGERS)
    }

    /// Has a printed replacement or prevention ability that works from the
    /// battlefield. Checked on every replaceable event, so precomputed.
    pub fn has_replacements(&self) -> bool {
        self.flags.has(DefFlags::REPLACEMENTS)
    }

    /// Has a printed "enters with" / "enters tapped" ability (CR 614.1c).
    pub fn modifies_entering(&self) -> bool {
        self.flags.has(DefFlags::MODIFIES_ENTERING)
    }

    /// Has a printed activated ability other than a mana ability.
    pub fn has_activated(&self) -> bool {
        self.flags.has(DefFlags::ACTIVATED)
    }

    /// Has a printed static ability that changes control of something
    /// (Control Magic).
    pub fn has_control_static(&self) -> bool {
        self.flags.has(DefFlags::CONTROL_STATIC)
    }

    /// Has the Equipment subtype (CR 301.5).
    pub fn is_equipment(&self) -> bool {
        self.flags.has(DefFlags::EQUIPMENT)
    }

    /// Resolving this (or an ability of it) may ask its controller a
    /// question in the middle of resolution: "you may", or which object
    /// to enter as a copy of.
    pub fn has_mid_choice(&self) -> bool {
        self.flags.has(DefFlags::MID_CHOICE)
    }

    /// Has a characteristic-defining ability (CR 604.3).
    pub fn has_cda(&self) -> bool {
        self.flags.has(DefFlags::CDA)
    }

    /// Casting this may take several permanents of the caster's choice
    /// for an additional or alternative cost (`Cost::picks_many`).
    pub fn picks_many_cost(&self) -> bool {
        let many = |c: &Option<Box<Cost>>| c.as_ref().is_some_and(|c| c.picks_many());
        self.additional.picks_many()
            || many(&self.additional_or)
            || many(&self.kicker_cost)
            || self.buyback_discard > 0
            || self
                .mode_cost
                .as_ref()
                .is_some_and(|m| m.costs.iter().any(Cost::picks_many))
            || many(&self.optional_cost)
            || many(&self.splice)
            || many(&self.flashback)
            || self.morph.as_ref().is_some_and(|m| m.0.picks_many())
            || self.alt_cost.as_ref().is_some_and(|a| {
                a.cost.picks_many()
                    || (a.count > 1 && matches!(a.cost.sacrifice, Some(SacCost::Filter(_))))
            })
    }

    /// The precomputed flags of the printed abilities.
    pub fn flags(&self) -> DefFlags {
        self.flags
    }

    /// The modes of a "choose one" spell, if it is one.
    pub fn modes(&self) -> Option<&[Mode]> {
        self.abilities.iter().find_map(|a| match a {
            AbilityDef::Modal(m) => Some(m.as_slice()),
            _ => None,
        })
    }

    /// What an "As this enters, choose ..." ability chooses, if it has
    /// one.
    pub fn enters_choice(&self) -> Option<ChoiceKind> {
        if !self.flags.has(DefFlags::ENTERS_CHOICE) {
            return None;
        }
        self.abilities.iter().find_map(|a| match a {
            AbilityDef::AsEntersChoose(k) => Some(*k),
            _ => None,
        })
    }

    /// The filter of an "enters as a copy" ability, if it has one, and
    /// how it copies.
    pub fn enters_as_copy(&self) -> Option<(&ObjFilter, EntersCopy)> {
        if !self.flags.has(DefFlags::ENTERS_CHOICE) {
            return None;
        }
        self.abilities.iter().find_map(|a| match a {
            AbilityDef::EntersAsCopy(f, way) => Some((f, *way)),
            _ => None,
        })
    }

    /// Each way of casting this as an instant or sorcery: the single spell
    /// ability, or one entry per mode.
    pub fn spell_variants(&self) -> Vec<(&[TargetSpec], &[Effect])> {
        if let Some(modes) = self.modes() {
            return modes
                .iter()
                .map(|m| (m.targets.as_slice(), m.effects.as_slice()))
                .collect();
        }
        self.spell_ability().into_iter().collect()
    }

    /// An Aura or Equipment: attaches to another permanent.
    pub fn attaches(&self) -> bool {
        self.is_aura() || self.is_equipment()
    }

    pub fn is_legendary(&self) -> bool {
        self.supertypes.contains(Supertype::Legendary)
    }

    /// Whether any printed triggered ability (or trigger keyword) could see
    /// `event`, by event kind. Current characteristics decide for real.
    pub fn may_watch(&self, event: &crate::event::Event) -> bool {
        self.watch_mask & event.watch_bit() != 0
    }

    /// The same for the abilities this card's copy effects add (CR 707.9b).
    pub fn except_may_watch(&self, event: &crate::event::Event) -> bool {
        self.except_watch_mask & event.watch_bit() != 0
    }

    /// `may_watch` and `except_may_watch` for an event's `watch_bit`
    /// worked out once (a scan over the battlefield asks for each object).
    pub fn may_watch_bit(&self, bit: u32, except: bool) -> bool {
        (if except {
            self.except_watch_mask
        } else {
            self.watch_mask
        }) & bit
            != 0
    }

    pub fn is_creature(&self) -> bool {
        self.types.contains(CardType::Creature)
    }

    pub fn is_land(&self) -> bool {
        self.types.contains(CardType::Land)
    }

    pub fn is_instant(&self) -> bool {
        self.types.contains(CardType::Instant)
    }

    pub fn is_sorcery(&self) -> bool {
        self.types.contains(CardType::Sorcery)
    }

    pub fn is_permanent_card(&self) -> bool {
        self.types.is_permanent_type()
    }

    pub fn spell_ability(&self) -> Option<(&[TargetSpec], &[Effect])> {
        self.abilities.iter().find_map(|a| match a {
            AbilityDef::Spell { targets, effects } => {
                Some((targets.as_slice(), effects.as_slice()))
            }
            _ => None,
        })
    }

    /// "with a morph ability" (CR 702.37): morph or megamorph (CR
    /// 702.37b), not disguise.
    pub fn has_morph(&self) -> bool {
        matches!(
            self.morph.as_deref(),
            Some((_, MorphKind::Morph | MorphKind::Megamorph))
        )
    }
}

/// All card definitions a game can use, with name lookup, plus the interned
/// subtypes and the registered abilities they refer to.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools)] // independent pool-wide flags
pub struct CardPool {
    defs: Vec<CardDef>,
    by_name: HashMap<String, CardRef>,
    /// Slots held for cards that an earlier card names and that are not
    /// compiled yet (`reserve`).
    reserved: HashMap<String, CardRef>,
    subtypes: Vec<String>,
    subtype_ids: HashMap<String, Subtype>,
    /// Names given by effects (`NameId`, from 1).
    names: Vec<String>,
    abilities: Vec<AbilityDef>,
    /// Filters behind `TargetSpec::Filtered`.
    filters: Vec<ObjFilter>,
    /// Specs behind `TargetSpec::UpTo`.
    up_to: Vec<TargetSpec>,
    /// Groups behind `TargetSpec::Many`.
    many: Vec<ManyTargets>,
    /// Conditions behind `Replacement::EnterTappedUnless`,
    /// `AbilityDef::AttackUnless`, and `Condition::Static`.
    conditions: Vec<StaticCondition>,
    /// Per ability: whether resolving it may ask its controller a
    /// question ("you may").
    asks: Vec<bool>,
    /// Per ability: the layers a static ability has parts in, one bit per
    /// `Layer` (`static_layers`); 0 for any other ability.
    static_layers: Vec<u16>,
    /// Per ability: whether resolving it may put a permanent onto the
    /// battlefield whose own entering replacement could meet another.
    enters: Vec<bool>,
    /// Per ability: the definition whose `counts` its `Num::Count`s
    /// index, when it was registered while compiling a card rather than
    /// printed on it (a granted ability, "has '...'", or a delayed
    /// trigger): the granting card's, not the permanent's that has it.
    counts_owner: Vec<Option<CardRef>>,
    /// Per ability: whether it names the Aura or Equipment granting it
    /// (`AbilityDef::names_granter`).
    names_granter: Vec<bool>,
    /// For each ability, whether it names its batch's objects
    /// (`ability_keeps_batch`).
    keeps_batch: Vec<bool>,
    /// Whether any ability does: until one is registered, nothing looks
    /// for granters.
    pub granter_abilities: bool,
    /// Which per-object histories the game keeps for the cards in the
    /// pool (`CardPool::HISTORY_COUNTERS`, `HISTORY_DAMAGE`).
    history: u8,
    /// Whether some card has `CardDef::equip_discount`, so equip
    /// abilities' costs depend on their targets (and, with
    /// `CardDef::equipment_discount`, any targeted ability of an
    /// Equipment's).
    pub equip_discounts: bool,
    /// Whether some card gives cards in a hand or graveyard a way to be
    /// cast or an ability (`AbilityDef::CardGrant`): until one is added,
    /// nothing looks for such grants.
    pub card_grants: bool,
    /// Whether some card replaces a draw with effects that may ask
    /// (`Replacement::DrawEffects`): a draw may then ask mid-event
    /// (`GameState::may_need_mid_decision`).
    pub draw_effects: bool,
    /// Whether some card has an optional ("you may") replacement
    /// (`ReplacementAbility::may`): any replaceable event may then ask
    /// mid-event (`GameState::may_need_mid_decision`).
    pub may_replacements: bool,
    /// Whether some card's static ability grants a player-level static
    /// ability to a permanent (Cloudsteel Kirin): the granted ones are
    /// then looked for (`GameState::player_statics_of`).
    pub static_player_grants: bool,
    /// Whether some card has "If you would flip a coin, instead flip two
    /// coins and ignore one." (Krark's Thumb): a coin flip may then ask
    /// which to ignore (`GameState::may_need_mid_decision`).
    pub coin_ignorers: bool,
    /// Whether some card lets cards be played from outside the game
    /// (`GraveRider::outside`): only then are sideboard cards made into
    /// objects as the game begins (`PlayerState::outside`).
    pub outside_play: bool,
    /// Whether some card lets mana be spent as though it were of any color
    /// for a class of spells (`SpellGrant::spend`).
    pub spend_grants: bool,
    /// Whether some card sets a least total cost for spells
    /// (`CostChange::floor`, Trinisphere).
    pub cost_floors: bool,
    /// Whether some card gives spells an alternative cost
    /// (`SpellGrant::alt`): until one is added, no cast offer looks for
    /// one.
    pub alt_grants: bool,
    /// Whether some card makes plotting cheaper (`AbilityDef::PlotLess`).
    pub plot_discounts: bool,
    /// Whether some card makes dash cheaper (`AbilityDef::DashLess`).
    pub dash_discounts: bool,
    /// Whether some card makes spells that target it cost life
    /// (`AbilityDef::TargetedLife`).
    pub targeted_life: bool,
    /// Whether some card changes the cost of spells by their targets
    /// (`CostChange::target`).
    pub target_cost_changes: bool,
    /// Whether some card's static ability grants other permanents a cost
    /// change by targets ("Creatures you control with flying have
    /// \"Spells your opponents cast that target this creature cost {2}
    /// more to cast.\"", Jubilant Skybonder): the bearers' abilities are
    /// looked at as well as the printed ones.
    pub granted_target_costs: bool,
    /// Whether some card lets mana in costs be paid with life
    /// (`CostChange::pay_life`).
    pub life_for_mana: bool,
    /// Whether some card gives spells on the stack a keyword that acts
    /// there ("Instant and sorcery spells you control have lifelink",
    /// "... split second"; `SpellGrant::keywords`).
    pub stack_grants: bool,
    /// Whether some card lets power-up abilities be activated an
    /// additional time (`AbilityDef::PowerUpAgain`).
    pub powerup_again: bool,
    /// Whether some card lets exhaust abilities be activated again
    /// (`AbilityDef::ExhaustAgain`).
    pub exhaust_again: bool,
    /// The triggered ability prowess stands for (CR 702.108a).
    prowess: AbilityId,
    /// Exalted, persist, and undying (CR 702.83a, 702.79a, 702.93a).
    exalted: AbilityId,
    persist: AbilityId,
    undying: AbilityId,
    flanking: AbilityId,
    evoke: AbilityId,
    exploit: AbilityId,
    /// Decayed's "When this creature attacks, sacrifice it at end of
    /// combat" (CR 702.147a).
    decayed: AbilityId,
    /// The mana abilities basic land types give (CR 305.6), "{T}: Add
    /// {W}" to "{T}: Add {G}" in `Color::ALL` order: not listed on a land,
    /// but granted with the rest of its activated abilities
    /// (`Modification::AddActivatedOf`).
    basic_mana: [AbilityId; 5],
    builtins: [AbilityId; 17],
    /// A face-down permanent's or spell's characteristics (CR 708.2a): a
    /// nameless, colorless 2/2 creature with no abilities; and the same
    /// with ward {2}, for disguise (CR 702.168b).
    face_down: CardRef,
    face_down_ward: CardRef,
    /// Dungeon cards (CR 309), in the order added.
    dungeons: Vec<CardRef>,
    /// The designations' built-in abilities and definitions.
    desig: DesigBuiltins,
    /// The Assassin creature type, once a card with freerunning is
    /// compiled (CR 702.173a): combat damage to players by Assassins is
    /// then recorded.
    assassin: Option<Subtype>,
    /// The creature types of the pool's prowl cards (CR 702.76a).
    prowl_types: Vec<Subtype>,
    /// Embalm as a grant gives it (CR 702.128a; `Effect::GrantFlashback`'s
    /// `embalm`): "Exile this card from your graveyard and pay its mana
    /// cost: Create a token that's a copy of it, except it's a white
    /// Zombie in addition to its other types and has no mana cost.
    /// Activate only as a sorcery." The exceptions are `embalm_except`'s.
    embalm_grant: AbilityId,
    embalm_except: CardRef,
}

/// The inherent triggered abilities of the monarch (CR 725.2), the
/// initiative (CR 726.2), speed (CR 702.179d), and The Ring emblem (CR
/// 701.54c), queued by the engine, and the definitions naming their
/// sources.
#[derive(Copy, Clone, Debug, Default)]
pub struct DesigBuiltins {
    /// "At the beginning of the monarch's end step, that player draws a
    /// card."
    pub monarch_draw: AbilityId,
    /// "Whenever a creature deals combat damage to the monarch, its
    /// controller becomes the monarch."
    pub monarch_steal: AbilityId,
    /// "At the beginning of the upkeep of the player who has the
    /// initiative, that player ventures into Undercity."
    pub initiative_upkeep: AbilityId,
    /// "Whenever one or more creatures a player controls deal combat
    /// damage to the player who has the initiative, the controller of
    /// those creatures takes the initiative."
    pub initiative_steal: AbilityId,
    /// "Whenever a player takes the initiative, that player ventures into
    /// Undercity."
    pub initiative_taken: AbilityId,
    /// "Whenever one or more opponents lose life during your turn, if your
    /// speed is less than 4, your speed increases by 1."
    pub speed_up: AbilityId,
    /// "Whenever your Ring-bearer attacks, draw a card, then discard a
    /// card."
    pub ring_loot: AbilityId,
    /// "Whenever your Ring-bearer becomes blocked by a creature, the
    /// blocking creature's controller sacrifices it at end of combat."
    pub ring_block: AbilityId,
    /// "Whenever your Ring-bearer deals combat damage to a player, each
    /// opponent loses 3 life."
    pub ring_damage: AbilityId,
    pub monarch: CardRef,
    pub initiative: CardRef,
    pub speed: CardRef,
    pub ring: CardRef,
}

impl Default for CardPool {
    fn default() -> Self {
        Self::new()
    }
}

impl CardPool {
    #[allow(clippy::too_many_lines)] // the built-in definitions
    pub fn new() -> Self {
        let mut pool = CardPool {
            defs: Vec::new(),
            by_name: HashMap::new(),
            reserved: HashMap::new(),
            subtypes: Vec::new(),
            subtype_ids: HashMap::new(),
            names: Vec::new(),
            abilities: Vec::new(),
            filters: Vec::new(),
            up_to: Vec::new(),
            many: Vec::new(),
            conditions: Vec::new(),
            asks: Vec::new(),
            static_layers: Vec::new(),
            enters: Vec::new(),
            counts_owner: Vec::new(),
            names_granter: Vec::new(),
            keeps_batch: Vec::new(),
            granter_abilities: false,
            history: 0,
            equip_discounts: false,
            card_grants: false,
            draw_effects: false,
            may_replacements: false,
            static_player_grants: false,
            coin_ignorers: false,
            outside_play: false,
            spend_grants: false,
            cost_floors: false,
            alt_grants: false,
            plot_discounts: false,
            dash_discounts: false,
            targeted_life: false,
            target_cost_changes: false,
            granted_target_costs: false,
            life_for_mana: false,
            stack_grants: false,
            powerup_again: false,
            exhaust_again: false,
            prowess: AbilityId(0),
            exalted: AbilityId(0),
            persist: AbilityId(0),
            undying: AbilityId(0),
            flanking: AbilityId(0),
            evoke: AbilityId(0),
            exploit: AbilityId(0),
            decayed: AbilityId(0),
            basic_mana: [AbilityId(0); 5],
            builtins: [AbilityId(0); 17],
            face_down: CardRef(0),
            face_down_ward: CardRef(0),
            dungeons: Vec::new(),
            desig: DesigBuiltins::default(),
            assassin: None,
            prowl_types: Vec::new(),
            embalm_grant: AbilityId(0),
            embalm_except: CardRef(0),
        };
        for c in Color::ALL {
            let id = pool.subtype(c.basic_land_type());
            debug_assert_eq!(id, Subtype::basic(c));
        }
        for name in NONCREATURE_SUBTYPES {
            pool.subtype(name);
        }
        debug_assert_eq!(pool.subtype("Equipment"), Subtype::EQUIPMENT);
        debug_assert_eq!(pool.subtype("Fortification"), Subtype::FORTIFICATION);
        debug_assert_eq!(pool.subtype("Role"), Subtype::ROLE);
        debug_assert_eq!(pool.subtype("Aura"), Subtype::AURA);
        debug_assert_eq!(pool.subtype("Saga"), Subtype::SAGA);
        pool.prowess = pool.register(AbilityDef::Triggered(TriggeredAbility {
            limit: crate::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: TriggerSpec::CastsSpell {
                whose: Who::You,
                noncreature: true,
                instant_or_sorcery: false,
                or_copy: false,
            },
            condition: None,
            targets: Vec::new(),
            effects: vec![Effect::Pump {
                power: 1,
                toughness: 1,
                to: Recipient::Source,
            }],
        }));
        pool.exalted = pool.register(AbilityDef::Triggered(TriggeredAbility {
            limit: crate::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: TriggerSpec::AttacksAlone(TriggerObj::Filter(
                ObjFilter::creatures().who(Who::You),
            )),
            condition: None,
            targets: Vec::new(),
            effects: vec![Effect::Pump {
                power: 1,
                toughness: 1,
                to: Recipient::TriggeringObject,
            }],
        }));
        // CR 702.25a: "Whenever a creature without flanking blocks this
        // creature, the blocking creature gets -1/-1 until end of turn."
        pool.flanking = pool.register(AbilityDef::Triggered(TriggeredAbility {
            limit: crate::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: TriggerSpec::BlockedBy(ObjFilter {
                not_keywords: KeywordSet::NONE.with(Keyword::Flanking),
                ..ObjFilter::creatures()
            }),
            condition: None,
            targets: Vec::new(),
            effects: vec![Effect::Pump {
                power: -1,
                toughness: -1,
                to: Recipient::TriggeringObject,
            }],
        }));
        // CR 702.74a: "When this permanent enters, if its evoke cost was
        // paid, its controller sacrifices it."
        pool.evoke = pool.register(AbilityDef::Triggered(TriggeredAbility {
            limit: crate::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: TriggerSpec::Enters(TriggerObj::This),
            condition: Some(Condition::Evoked),
            targets: Vec::new(),
            effects: vec![Effect::Sacrifice {
                what: Recipient::Source,
            }],
        }));
        pool.exploit = pool.register(AbilityDef::Triggered(TriggeredAbility {
            limit: crate::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: TriggerSpec::Enters(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: vec![Effect::Exploit],
        }));
        // CR 702.147a: "When this creature attacks, sacrifice it at end of
        // combat."
        let sac = pool.register(AbilityDef::Triggered(TriggeredAbility {
            limit: crate::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: TriggerSpec::BeginningOfStep {
                step: crate::turn::Step::EndOfCombat,
                whose: Who::Any,
            },
            condition: None,
            targets: Vec::new(),
            effects: vec![Effect::Sacrifice {
                what: Recipient::SameObject,
            }],
        }));
        pool.decayed = pool.register(AbilityDef::Triggered(TriggeredAbility {
            limit: crate::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: TriggerSpec::Attacks(TriggerObj::This),
            condition: None,
            targets: Vec::new(),
            effects: vec![Effect::Delayed {
                ability: sac,
                about: Recipient::Source,
                this_turn: false,
                watch_source: false,
            }],
        }));
        for (i, effect) in [
            Effect::CastExiled(ExileCast::Madness),
            Effect::SuspendTick,
            Effect::CastExiled(ExileCast::Free),
            Effect::Cascade,
        ]
        .into_iter()
        .enumerate()
        {
            let trigger = if i == 2 {
                // Delayed: matched at the next upkeep.
                TriggerSpec::BeginningOfStep {
                    step: crate::turn::Step::Upkeep,
                    whose: Who::You,
                }
            } else {
                TriggerSpec::Enters(TriggerObj::This)
            };
            pool.builtins[i] = pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger,
                condition: None,
                targets: Vec::new(),
                effects: vec![effect],
            }));
        }
        pool.builtins[Builtin::DashReturn as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::BeginningOfStep {
                    step: crate::turn::Step::End,
                    whose: Who::Any,
                },
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::ReturnToHand {
                    what: Recipient::SameObject,
                }],
            }));
        pool.builtins[Builtin::Cipher as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::Enters(TriggerObj::This),
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::CastCipherCopy],
            }));
        pool.builtins[Builtin::WarpExile as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::BeginningOfStep {
                    step: crate::turn::Step::End,
                    whose: Who::Any,
                },
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::WarpExile],
            }));
        pool.builtins[Builtin::Ripple as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::Reflexive,
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::Ripple],
            }));
        pool.builtins[Builtin::Conspire as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::Enters(TriggerObj::This),
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::CopySpell],
            }));
        pool.builtins[Builtin::SiegeDefeated as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::Reflexive,
                condition: None,
                targets: Vec::new(),
                effects: vec![
                    Effect::Exile {
                        what: Recipient::Source,
                    },
                    Effect::CastExiled(ExileCast::Transformed),
                ],
            }));
        pool.builtins[Builtin::Paradigm as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::BeginningOfStep {
                    step: crate::turn::Step::PrecombatMain,
                    whose: Who::You,
                },
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::CastParadigmCopy],
            }));
        pool.builtins[Builtin::Epic as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::BeginningOfStep {
                    step: crate::turn::Step::Upkeep,
                    whose: Who::You,
                },
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::EpicCopy],
            }));
        pool.builtins[Builtin::EarthbendReturn as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::DiesOrExiled(TriggerObj::This),
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::ReturnToBattlefield {
                    what: Recipient::TriggeringCard,
                    counters: None,
                    tapped: true,
                    under_you: true,
                    under_opponent: false,
                    attached: None,
                    more: None,
                    if_creature: false,
                    transformed: false,
                }],
            }));
        pool.builtins[Builtin::Miracle as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::Reflexive,
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::CastExiled(ExileCast::Miracle)],
            }));
        pool.builtins[Builtin::SuspendCast as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::Reflexive,
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::CastExiled(ExileCast::Suspend)],
            }));
        pool.builtins[Builtin::BlitzSacrifice as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::BeginningOfStep {
                    step: crate::turn::Step::End,
                    whose: Who::Any,
                },
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::Sacrifice {
                    what: Recipient::SameObject,
                }],
            }));
        pool.builtins[Builtin::CleanupSacrifice as usize] =
            pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::BeginningOfStep {
                    step: crate::turn::Step::Cleanup,
                    whose: Who::Any,
                },
                condition: None,
                targets: Vec::new(),
                effects: vec![Effect::Sacrifice {
                    what: Recipient::SameObject,
                }],
            }));
        pool.add_designations();
        // Named only for logs: a face-down permanent has no name.
        pool.face_down = pool.add(
            Builder::new("face-down creature", "")
                .types([CardType::Creature])
                .pt(2, 2)
                .build(),
        );
        let ward = AbilityDef::Triggered(TriggeredAbility {
            limit: crate::card::TurnLimit::None,
            from_graveyard: false,
            from_exile: false,
            trigger: TriggerSpec::TargetedByOpponent,
            condition: None,
            targets: Vec::new(),
            effects: vec![Effect::CounterUnlessPays {
                to: Recipient::TriggeringObject,
                mana: ManaCost::parse("{2}").expect("a mana cost"),
                x: Num::N(0),
                dest: CounteredTo::Graveyard,
                discard: 0,
            }],
        });
        pool.face_down_ward = pool.add(
            Builder::new("face-down creature", "")
                .types([CardType::Creature])
                .pt(2, 2)
                .ability(ward)
                .build(),
        );
        pool.add_embalm_grant();
        for (kind, slot) in [
            (CounterKind::MinusOneMinusOne, 0),
            (CounterKind::PlusOnePlusOne, 1),
        ] {
            let id = pool.register(AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                from_graveyard: false,
                from_exile: false,
                trigger: TriggerSpec::Dies(TriggerObj::This),
                condition: Some(Condition::HadNoCounters(kind)),
                targets: Vec::new(),
                effects: vec![Effect::ReturnToBattlefield {
                    what: Recipient::Source,
                    counters: Some((kind, 1)),
                    tapped: false,
                    under_you: false,
                    under_opponent: false,
                    attached: None,
                    more: None,
                    if_creature: false,
                    transformed: false,
                }],
            }));
            if slot == 0 {
                pool.persist = id;
            } else {
                pool.undying = id;
            }
        }
        for (i, c) in crate::mana::Color::ALL.into_iter().enumerate() {
            pool.basic_mana[i] = pool.register(AbilityDef::TapForMana(Mana::Colored(c)));
        }
        pool
    }

    /// The mana ability a basic land type gives (CR 305.6).
    pub fn basic_mana(&self, c: crate::mana::Color) -> AbilityId {
        self.basic_mana[c as usize]
    }

    /// Whether a static ability among `abilities` grants something that
    /// could be a triggered ability (`DefFlags::TRIGGER_GRANTS`): any
    /// granted ability but an activated or plain mana ability (a granted
    /// static could grant one in turn), or a keyword that triggers, as
    /// `DefFlags::GRANTS` counts them.
    fn grants_triggers(&self, abilities: &[AbilityDef]) -> bool {
        abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(s) if s.parts.iter().any(|m| match m {
                // Not registered yet: counted, to be safe.
                Modification::AddAbility(id) => !matches!(
                    self.abilities.get(id.0 as usize),
                    Some(
                        AbilityDef::Activated(_)
                            | AbilityDef::TapForMana(_)
                            | AbilityDef::SacForMana(_)
                    )
                ),
                Modification::AddActivatedOf(f) => matches!(**f, CountExpr::LastChosen),
                Modification::AddKeywords(ks) => [
                    Keyword::Prowess,
                    Keyword::Exalted,
                    Keyword::Persist,
                    Keyword::Undying,
                    Keyword::Flanking,
                    Keyword::Exploit,
                    Keyword::Decayed,
                ]
                .into_iter()
                .any(|k| ks.contains(k))
                    || ks.intersects(KeywordSet::TRIGGERED),
                _ => false,
            }))
        })
    }

    fn register(&mut self, a: AbilityDef) -> AbilityId {
        let id = AbilityId(u32::try_from(self.abilities.len()).expect("too many abilities"));
        let effects = a.all_effects();
        // A token that chooses as it enters ("create a 1/1 red and green
        // Dragon creature token with flying and devour 2", Dragon
        // Broodmother, CR 702.82a) asks as the ability resolves.
        self.asks.push(effects.iter().any(|e| {
            e.asks()
                || matches!(e, Effect::CreateToken { token, .. } if self
                    .defs
                    .get(token.0 as usize)
                    .is_some_and(|d| d.flags().has_enters_choice()))
        }));
        self.static_layers.push(match &a {
            AbilityDef::Static(sa) => sa.parts.iter().fold(0, |m, p| m | p.layer().bit()),
            _ => 0,
        });
        // What a token is known; what returns from exile or is copied is not.
        self.enters.push(effects.iter().any(|e| {
            match e {
                // What a permanent becomes a copy of may be legendary too
                // (Mirage Mirror copying a legend its controller has).
                // A card put onto the battlefield without a choice to ask
                // (ninjutsu's, CR 702.49a; a whole graveyard's; a flicker,
                // craft, meld) can meet its namesake (CR 704.5j) or a
                // replacement as it enters.
                Effect::ReturnToBattlefield { .. }
                | Effect::CreateTokenCopy { .. }
                | Effect::BecomeCopy { .. }
                | Effect::EnterAttacking
                | Effect::GraveyardToBattlefield { .. }
                | Effect::FlickerWith { .. }
                | Effect::ReturnTransformed
                | Effect::ReturnFaceDownTurnUp { .. }
                | Effect::RevealPutCreature { .. }
                | Effect::Meld { .. } => true,
                // A legendary token can meet its namesake (CR 704.5j).
                Effect::CreateToken { token, .. } => self
                    .defs
                    .get(token.0 as usize)
                    .is_none_or(|d| d.modifies_entering() || d.is_legendary()),
                _ => false,
            }
        }));
        // "When you do, Hankyu deals ...": a reflexive ability naming the
        // granter makes the ability that creates it name it too, so each
        // grant carries its granter to it.
        let granter = a.names_granter()
            || effects.iter().any(|e| {
                matches!(e, Effect::Reflexive(r)
                    if self.names_granter.get(r.0 as usize).copied().unwrap_or(false))
            });
        self.granter_abilities |= granter;
        self.names_granter.push(granter);
        self.keeps_batch
            .push(effects.iter().any(|e| e.names_batch()));
        self.abilities.push(a);
        self.counts_owner.push(None);
        id
    }

    /// Whether batched ability `id` names its batch's objects
    /// (`Effect::names_batch`): it keeps them as it triggers.
    pub fn ability_keeps_batch(&self, id: AbilityId) -> bool {
        self.keeps_batch[id.0 as usize]
    }

    /// Whether ability `id` names the Aura or Equipment granting it
    /// (`AbilityDef::names_granter`): each grant is its own instance.
    pub fn ability_names_granter(&self, id: AbilityId) -> bool {
        self.granter_abilities && self.names_granter[id.0 as usize]
    }

    /// The number of abilities registered so far, for
    /// `set_counts_owner`.
    pub fn ability_count(&self) -> u32 {
        u32::try_from(self.abilities.len()).expect("too many abilities")
    }

    /// Record that the abilities registered in `from..to` (while
    /// compiling card `r`) take their counts from `r`'s definition.
    pub fn set_counts_owner(&mut self, from: u32, to: u32, r: CardRef) {
        for o in &mut self.counts_owner[from as usize..to as usize] {
            *o = Some(r);
        }
    }

    /// The definition whose counts ability `id`'s `Num::Count`s index,
    /// when not its source's (see `counts_owner`).
    pub fn counts_owner(&self, id: AbilityId) -> Option<CardRef> {
        self.counts_owner.get(id.0 as usize).copied().flatten()
    }

    /// Whether resolving this ability may put onto the battlefield a
    /// permanent with its own entering replacement (CR 614.1c), which could
    /// meet another replacement effect and need an order chosen (CR 616.1).
    pub fn ability_enters(&self, id: AbilityId) -> bool {
        self.enters[id.0 as usize]
    }

    /// Whether resolving this ability may ask its controller a question
    /// in the middle of resolution ("you may").
    pub fn ability_asks(&self, id: AbilityId) -> bool {
        self.asks[id.0 as usize]
    }

    /// The layers static ability `id` has parts in (`Layer::bit`); 0 if it
    /// is not a static ability. The layer pass reads it for every ability
    /// of every object in every layer.
    #[inline]
    pub fn static_layers(&self, id: AbilityId) -> u16 {
        self.static_layers[id.0 as usize]
    }

    /// Register an ability that is not printed on a card: a delayed
    /// triggered ability an effect creates (CR 603.7).
    pub fn register_ability(&mut self, a: AbilityDef) -> AbilityId {
        self.register(a)
    }

    /// Intern a filter for `TargetSpec::Filtered`.
    pub fn intern_filter(&mut self, f: ObjFilter) -> u16 {
        if let Some(i) = self.filters.iter().position(|x| *x == f) {
            return u16::try_from(i).expect("few filters");
        }
        self.filters.push(f);
        u16::try_from(self.filters.len() - 1).expect("too many target filters")
    }

    pub fn filter(&self, i: u16) -> &ObjFilter {
        &self.filters[i as usize]
    }

    /// Intern an optional target spec for `TargetSpec::UpTo`.
    /// Intern a spec for `TargetSpec::Random` (the target chosen at
    /// random).
    pub fn intern_random(&mut self, spec: TargetSpec) -> TargetSpec {
        match self.intern_up_to(spec) {
            TargetSpec::UpTo(i) => TargetSpec::Random(i),
            s => s,
        }
    }

    pub fn intern_up_to(&mut self, spec: TargetSpec) -> TargetSpec {
        let i = if let Some(i) = self.up_to.iter().position(|x| *x == spec) {
            i
        } else {
            self.up_to.push(spec);
            self.up_to.len() - 1
        };
        TargetSpec::UpTo(u16::try_from(i).expect("few optional specs"))
    }

    /// Intern a variable target group for `TargetSpec::Many`.
    pub fn intern_many(&mut self, m: ManyTargets) -> TargetSpec {
        let i = if let Some(i) = self.many.iter().position(|x| *x == m) {
            i
        } else {
            self.many.push(m);
            self.many.len() - 1
        };
        TargetSpec::Many(u16::try_from(i).expect("few target groups"))
    }

    /// The variable target group behind `TargetSpec::Many(i)`.
    pub fn many(&self, i: u16) -> ManyTargets {
        self.many[i as usize]
    }

    /// Intern a condition for `Replacement::EnterTappedUnless` and friends.
    pub fn intern_condition(&mut self, c: StaticCondition) -> u16 {
        let i = if let Some(i) = self.conditions.iter().position(|x| *x == c) {
            i
        } else {
            self.conditions.push(c);
            self.conditions.len() - 1
        };
        u16::try_from(i).expect("few conditions")
    }

    pub fn condition(&self, i: u16) -> &StaticCondition {
        &self.conditions[i as usize]
    }

    /// Whether these abilities ask about the mana spent to cast the spell
    /// that triggered them.
    fn watches_spent(&self, abilities: &[AbilityDef]) -> bool {
        let that = |i: u16| {
            matches!(
                self.condition(i),
                StaticCondition::ManaSpent { that: true, .. }
                    | StaticCondition::ThatNoneSpent { .. }
            )
        };
        abilities.iter().any(|a| {
            // "Counter target spell if no mana was spent to cast it."
            // (Nix): the target spell's.
            if let AbilityDef::Spell { effects, .. } = a {
                return effects
                    .iter()
                    .any(|e| matches!(e, Effect::IfCondition(i, _) if that(*i)));
            }
            let AbilityDef::Triggered(t) = a else {
                return false;
            };
            matches!(t.condition, Some(Condition::Static(i)) if that(i))
                || t.condition == Some(Condition::Increments)
                || t.condition == Some(Condition::SpentOverPower)
                // "if none of them were cast or no mana was spent to cast
                // them" (Satoru, the Infiltrator): the other creatures'.
                || (matches!(t.trigger, TriggerSpec::EntersBatch(_))
                    && matches!(t.condition, Some(Condition::Static(i))
                        if *self.condition(i) == StaticCondition::NoManaSpent))
                || a.all_effects().iter().any(|e| {
                    matches!(
                        e,
                        Effect::IfCondition(i, _)
                            | Effect::Instead {
                                cond: EffectCond::Static(i),
                                ..
                            } if that(*i)
                    )
                })
        })
    }

    /// What `def`'s text asks about the mana spent to cast it (see
    /// `SpentUse`): its intervening "if"s, its "If {B} was spent ..."
    /// sentences, and its converge and Treasure counts.
    #[allow(clippy::too_many_lines)] // one arm per kind of spent mana read
    fn spent_use(&self, def: &CardDef) -> SpentUse {
        fn want(out: &mut SpentUse, c: &StaticCondition) {
            // "If {U}{B} was spent to cast this spell" (the Mythos cycle).
            if let StaticCondition::And(a, b) = c {
                want(out, a);
                want(out, b);
            }
            // "unless two or more colors of mana were spent" (Steel
            // Exemplar): read, but not wanted (the player prefers the
            // counters).
            if let StaticCondition::Not(a) = c
                && matches!(**a, StaticCondition::ManaSpent { that: false, .. })
            {
                out.record = true;
            }
            if *c == StaticCondition::NoManaSpent {
                out.record = true;
            }
            if let StaticCondition::ManaSpent {
                kind,
                at_least,
                that: false,
            } = *c
            {
                out.record = true;
                match kind {
                    SpentKind::Color(col) => {
                        let w = &mut out.colors[col as usize];
                        *w = (*w).max(at_least);
                    }
                    SpentKind::Treasure => out.treasure = out.treasure.max(1),
                    SpentKind::Snow => out.snow = true,
                    // As many colors as the payment can include.
                    SpentKind::Colors => out.converge = true,
                    SpentKind::Total
                    | SpentKind::Colorless
                    | SpentKind::SameColor
                    | SpentKind::Creature
                    | SpentKind::SnowOfItsColors => {}
                }
            }
        }
        let mut out = SpentUse::default();
        let mut converge = false;
        for a in &def.abilities {
            if let AbilityDef::Triggered(t) = a
                && let Some(Condition::Static(i)) = t.condition
            {
                want(&mut out, self.condition(i));
            }
            // Adamant: "If at least three white mana was spent to cast this
            // spell, this creature enters with a +1/+1 counter on it."
            if let AbilityDef::Replacement(ReplacementAbility {
                replacement: Replacement::EnterWithCountersIf { cond, .. },
                ..
            }) = a
            {
                want(&mut out, self.condition(*cond));
            }
            for e in a.all_effects() {
                match e {
                    Effect::IfCondition(i, _)
                    | Effect::Instead {
                        cond: EffectCond::Static(i),
                        ..
                    } => want(&mut out, self.condition(*i)),
                    // Converge in a target check: "if its mana value is
                    // less than or equal to the number of colors ...".
                    Effect::IfTarget { filter, .. } if filter.status.spent_colors => {
                        converge = true;
                    }
                    _ => {}
                }
            }
            // Converge in a target: "target nonland permanent ... with mana
            // value less than or equal to the number of colors ...".
            if a.targets().iter().any(|t| {
                matches!(self.base_spec(*t), TargetSpec::Filtered(f)
                    if self.filter(f).status.spent_colors)
            }) {
                converge = true;
            }
        }
        if converge {
            out.record = true;
            out.converge = true;
        }
        for c in &def.counts {
            // "two +1/+1 counters on it for each color of mana spent".
            let c = match c {
                CountExpr::Times(_, inner) => &**inner,
                c => c,
            };
            match c {
                CountExpr::SpentColors => {
                    out.record = true;
                    out.converge = true;
                }
                CountExpr::SpentTreasure => {
                    out.record = true;
                    out.treasure = u8::MAX;
                }
                CountExpr::SpentCave => {
                    out.record = true;
                    out.cave = true;
                }
                CountExpr::SpentSnow => {
                    out.record = true;
                    out.snow = true;
                }
                CountExpr::SpentTotal => out.record = true,
                // "for each {U}{U} spent": as much of that color as the
                // payment can include.
                CountExpr::SpentPairs(col) => {
                    out.record = true;
                    out.colors[*col as usize] = u8::MAX;
                }
                _ => {}
            }
        }
        out
    }

    /// The spec an optional target must meet; other specs are themselves.
    pub fn base_spec(&self, spec: TargetSpec) -> TargetSpec {
        match spec {
            TargetSpec::UpTo(i) | TargetSpec::Random(i) => self.up_to[i as usize],
            TargetSpec::Many(i) => self.many[i as usize].spec,
            s => s,
        }
    }

    /// Every interned filter, by index.
    pub fn filters(&self) -> &[ObjFilter] {
        &self.filters
    }

    /// The definition a face-down object has (CR 708.2a); with ward {2}
    /// for disguise.
    /// The embalm ability a grant gives a graveyard card (CR 702.128a).
    pub fn embalm_grant(&self) -> AbilityId {
        self.embalm_grant
    }

    /// The built-in embalm ability (`embalm_grant`) and the definition
    /// holding its token's exceptions (CR 702.128a, 707.9b).
    fn add_embalm_grant(&mut self) {
        let except = CopyExcept {
            subtypes: vec!["Zombie".to_string()],
            colors: crate::mana::ColorSet::default().with(Color::White),
            colors_exactly: true,
            no_mana_cost: true,
            ..CopyExcept::default()
        };
        // Named only for logs: it is never an object of its own.
        self.embalm_except = self.add(
            Builder::new("embalm token exceptions", "")
                .types([CardType::Creature])
                .copy_except(except)
                .build(),
        );
        self.embalm_grant = self.register(AbilityDef::Activated(ActivatedAbility {
            cost: Cost {
                exile_self: true,
                own_mana: true,
                ..Cost::default()
            },
            targets: Vec::new(),
            effects: vec![Effect::CreateTokenCopy {
                of: Recipient::Source,
                except: false,
                count: Num::N(1),
                tapped: false,
                who: None,
                except_from: Some(self.embalm_except),
            }],
            sorcery_speed: true,
            per_turn: 0,
            conditions: Vec::new(),
            once_ever: false,
            from_hand: false,
            cycling: false,
            from_graveyard: true,
            from_exile: false,
            keyword: None,
            text: "Embalm".to_string(),
            reduction: None,
            counted: false,
            activators: None,
        }));
    }

    pub fn face_down(&self, ward: bool) -> CardRef {
        if ward {
            self.face_down_ward
        } else {
            self.face_down
        }
    }

    /// A built-in triggered ability (madness, suspend, rebound, cascade).
    pub const fn builtin(&self, b: Builtin) -> AbilityId {
        self.builtins[b as usize]
    }

    /// The designations' built-in abilities and source definitions.
    pub const fn desig(&self) -> &DesigBuiltins {
        &self.desig
    }

    /// Dungeon cards (CR 309), in the order added.
    pub fn dungeons(&self) -> &[CardRef] {
        &self.dungeons
    }

    /// Register the designations' inherent abilities (`DesigBuiltins`).
    fn add_designations(&mut self) {
        let trig = |effects: Vec<Effect>| {
            AbilityDef::Triggered(TriggeredAbility {
                limit: crate::card::TurnLimit::None,
                trigger: TriggerSpec::Reflexive,
                condition: None,
                targets: Vec::new(),
                effects,
                from_graveyard: false,
                from_exile: false,
            })
        };
        let one = Num::N(1);
        let mut d = DesigBuiltins {
            monarch_draw: self.register(trig(vec![Effect::DrawCards {
                count: one,
                who: Recipient::You,
            }])),
            monarch_steal: self.register(trig(vec![Effect::BecomeMonarch {
                who: Recipient::TriggeringController,
            }])),
            initiative_upkeep: self.register(trig(vec![Effect::Venture { undercity: true }])),
            initiative_steal: self.register(trig(vec![Effect::TakeInitiative {
                who: Recipient::TriggeringPlayer,
            }])),
            initiative_taken: self.register(trig(vec![Effect::Venture { undercity: true }])),
            speed_up: self.register(trig(vec![Effect::IncreaseSpeed])),
            ring_loot: self.register(trig(vec![
                Effect::DrawCards {
                    count: one,
                    who: Recipient::You,
                },
                Effect::Discard {
                    count: one,
                    who: Recipient::You,
                },
            ])),
            ring_block: AbilityId(0),
            ring_damage: self.register(trig(vec![Effect::LoseLife {
                amount: Num::N(3),
                who: Recipient::EachOpponent,
            }])),
            ..DesigBuiltins::default()
        };
        // CR 603.7: "... sacrifices it at end of combat", a delayed
        // trigger about the blocking creature.
        let sac = self.register(AbilityDef::Triggered(TriggeredAbility {
            limit: crate::card::TurnLimit::None,
            trigger: TriggerSpec::BeginningOfStep {
                step: crate::turn::Step::EndOfCombat,
                whose: Who::Any,
            },
            condition: None,
            targets: Vec::new(),
            effects: vec![Effect::Sacrifice {
                what: Recipient::SameObject,
            }],
            from_graveyard: false,
            from_exile: false,
        }));
        d.ring_block = self.register(trig(vec![Effect::Delayed {
            ability: sac,
            about: Recipient::TriggeringObject,
            this_turn: false,
            watch_source: false,
        }]));
        d.monarch = self.add(Builder::new("The Monarch", "").emblem().build());
        d.initiative = self.add(Builder::new("The Initiative", "").emblem().build());
        d.speed = self.add(Builder::new("Speed", "").emblem().build());
        d.ring = self.add(Builder::new("The Ring", "").emblem().build());
        self.desig = d;
    }

    /// Whether a definition is a face-down one.
    pub fn is_face_down(&self, def: CardRef) -> bool {
        def == self.face_down || def == self.face_down_ward
    }

    /// The triggered ability a keyword stands for, for keywords that are
    /// triggered abilities (CR 702.108 prowess).
    pub fn keyword_trigger(&self, k: Keyword) -> Option<AbilityId> {
        match k {
            Keyword::Prowess => Some(self.prowess),
            Keyword::Exalted => Some(self.exalted),
            Keyword::Persist => Some(self.persist),
            Keyword::Undying => Some(self.undying),
            Keyword::Flanking => Some(self.flanking),
            Keyword::Evoke => Some(self.evoke),
            Keyword::Exploit => Some(self.exploit),
            Keyword::Decayed => Some(self.decayed),
            _ => None,
        }
    }

    #[allow(clippy::too_many_lines)] // one flag per kind of definition
    pub fn add(&mut self, mut def: CardDef) -> CardRef {
        // Taken before any face of this card is added: the slot is the
        // card's own.
        let slot = self.reserved.remove(&def.name);
        self.equip_discounts |= def.equip_discount > 0;
        self.card_grants |= def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::CardGrant(_)));
        self.may_replacements |= def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::Replacement(r) if r.may));
        self.draw_effects |= def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Replacement(r) if matches!(r.replacement, Replacement::DrawEffects { .. }))
        });
        self.coin_ignorers |= def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Replacement(r) if matches!(r.replacement, Replacement::FlipTwoIgnoreOne))
        });
        self.outside_play |= def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::CardGrant(g) if matches!(&g.grant, GrantedWay::Cast(r) if r.outside))
        });
        self.powerup_again |= def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::PowerUpAgain));
        self.exhaust_again |= def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::ExhaustAgain));
        self.spend_grants |= def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::CostChange(cc)
                if cc.grant.as_ref().is_some_and(|g| g.spend != SpendAs::Normal))
        });
        self.cost_floors |= def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::CostChange(cc) if cc.floor > 0));
        self.targeted_life |= def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::TargetedLife(_)));
        self.target_cost_changes |= def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::CostChange(cc) if cc.target.is_some()));
        let grants_target_cost = def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(sa) if sa.parts.iter().any(|m| matches!(m,
                Modification::AddAbility(id) if matches!(self.abilities.get(id.0 as usize),
                    Some(AbilityDef::CostChange(cc)) if cc.target.is_some()))))
        });
        self.granted_target_costs |= grants_target_cost;
        self.target_cost_changes |= grants_target_cost;
        self.life_for_mana |= def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::CostChange(cc) if !cc.pay_life.is_colorless()));
        self.plot_discounts |= def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::PlotLess(_)));
        self.dash_discounts |= def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::DashLess(_)));
        self.alt_grants |= def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::CostChange(cc)
                if cc.grant.as_ref().is_some_and(|g| g.alt.is_some()))
        });
        self.stack_grants |= def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::CostChange(cc)
            if cc.grant.as_ref().is_some_and(|g| g.keywords.intersects(KeywordSet::of([
                Keyword::Lifelink,
                Keyword::Deathtouch,
                Keyword::Wither,
                Keyword::SplitSecond,
                Keyword::Rebound,
            ]))))
        });
        // CR 702.103b: the Aura a bestowed spell is, registered first so
        // the card's own definition keeps its name.
        if def.bestow.is_some() && def.types.contains(CardType::Creature) {
            let face = bestowed_aura(&def);
            def.bestow_face = Some(self.add(face));
        }
        // CR 303.4: "it becomes an Aura with enchant creature" (Lightform).
        if def.aura_face.is_none()
            && !def.subtypes.iter().any(|s| s == "Aura")
            && def.abilities.iter().any(|a| {
                a.all_effects()
                    .iter()
                    .any(|e| matches!(e, Effect::BecomeAura))
            })
        {
            let mut face = def.clone();
            face.subtypes.push("Aura".to_string());
            face.abilities
                .insert(0, AbilityDef::Enchant(TargetSpec::Creature));
            face.printed = None;
            def.aura_face = Some(self.add(face));
        }
        // CR 702.140a: the mutating creature spell, registered first so
        // the card's own definition keeps its name.
        if def.mutate.is_some() && !def.mutating && def.types.contains(CardType::Creature) {
            let mut face = def.clone();
            face.mutating = true;
            face.printed = None;
            def.mutate_face = Some(self.add(face));
        }
        // CR 718.3b: a prototyped spell and its permanent have only the
        // alternative mana cost, power, and toughness, and that cost's
        // colors. Casting it so is the card's alternative cost (CR 118.9),
        // whose spell is this face.
        if let Some(p) = def.prototype.clone() {
            let (cost, power, toughness) = *p;
            let mut face = def.clone();
            face.mana_cost = cost.clone();
            face.power = Some(power);
            face.toughness = Some(toughness);
            face.prototype = None;
            face.alt_cost = None;
            face.printed = None;
            def.prototype_face = Some(self.add(face));
            def.alt_cost = Some(Box::new(AltCost {
                cost: Cost {
                    mana: cost,
                    ..Cost::default()
                },
                count: 1,
                condition: None,
                others_gain: 0,
                evoke: false,
            }));
        }
        // CR 702.148a: cast for its cleave cost, the spell is its text with
        // the bracketed words removed.
        if let Some(cleaved) = def.cleaved.take() {
            let mut face = def.clone();
            face.alt_cost = None;
            for a in &mut face.abilities {
                if matches!(a, AbilityDef::Spell { .. }) {
                    *a = (*cleaved).clone();
                }
            }
            def.cleave_face = Some(self.add(face));
            def.cleaved = Some(cleaved);
        }
        // CR 702.96b: the overloaded spell has no targets (and so is
        // not registered again).
        if def.overload.is_some() && def.spell_ability().is_some_and(|(t, _)| !t.is_empty()) {
            let mut face = def.clone();
            for a in &mut face.abilities {
                if let AbilityDef::Spell { targets, .. } = a {
                    targets.clear();
                }
            }
            face.overload_face = None;
            def.overload_face = Some(self.add(face));
        }
        // CR 702.113a: "If you cast this spell for [cost], also put N +1/+1
        // counters on target land you control and it becomes a 0/0
        // Elemental creature with haste. It's still a land."
        if let Some((n, _)) = &def.awaken {
            let mut face = def.clone();
            // Its cost is read from the card (`GameObject::card`).
            face.awaken = None;
            let mut lands = ObjFilter::default().who(Who::You);
            lands.types = TypeSet::of([CardType::Land]);
            let spec = TargetSpec::Filtered(self.intern_filter(lands));
            let elemental = self.subtype("Elemental");
            for a in &mut face.abilities {
                if let AbilityDef::Spell {
                    targets, effects, ..
                } = a
                {
                    let i = targets.len();
                    targets.push(spec);
                    effects.push(Effect::AddCounters {
                        kind: CounterKind::PlusOnePlusOne,
                        count: Num::N(u32::from(*n)),
                        to: Recipient::Target(i),
                    });
                    effects.push(Effect::Animate {
                        to: Recipient::Target(i),
                        types: TypeSet::of([CardType::Creature]),
                        subtypes: SubtypeSet::from_slice(&[elemental]),
                        pt: Some((0, 0)),
                        colors: None,
                        keywords: KeywordSet::NONE.with(Keyword::Haste),
                        indefinite: true,
                        loses_abilities: false,
                        in_addition: false,
                        supertype: None,
                        name: None,
                        size: None,
                    });
                    break;
                }
            }
            def.awaken_face = Some(self.add(face));
        }
        let r = slot.unwrap_or(CardRef(
            u32::try_from(self.defs.len()).expect("card pool too large"),
        ));
        def.subtype_ids = def
            .subtypes
            .clone()
            .iter()
            .map(|s| self.subtype(s))
            .collect();
        def.ability_ids = def
            .abilities
            .clone()
            .into_iter()
            .map(|a| self.register(a))
            .collect();
        // A printed ability's `Num::Count`s index its own card's counts,
        // also when another object has it ("has all activated abilities
        // of ...", `Modification::AddActivatedOf`).
        if !def.counts.is_empty() {
            for a in &def.ability_ids {
                self.counts_owner[a.0 as usize] = Some(r);
            }
        }
        for i in 0..def.rooms.len() {
            def.rooms[i].id = self.register(def.rooms[i].ability.clone());
        }
        if !def.rooms.is_empty() {
            self.dungeons.push(r);
        }
        if let Some(x) = def.copy_except.clone() {
            def.except_subtype_ids = x.subtypes.iter().map(|s| self.subtype(s)).collect();
            def.except_ability_ids = x.abilities.into_iter().map(|a| self.register(a)).collect();
            def.except_flags = DefFlags::of(
                def.copy_except
                    .as_ref()
                    .map_or(&[], |x| x.abilities.as_slice()),
                x.keywords,
            );
            let triggers = def.except_flags.grants_abilities()
                && def
                    .copy_except
                    .as_ref()
                    .is_some_and(|x| self.grants_triggers(&x.abilities));
            def.except_flags.set(DefFlags::TRIGGER_GRANTS, triggers);
            // "except it has 'This Equipment's equip abilities cost {2}
            // less to activate.'" (Firion, Wild Rose Warrior): counted
            // among the player statics.
            let player_static = def.copy_except.as_ref().is_some_and(|x| {
                x.abilities
                    .iter()
                    .any(|a| matches!(a, AbilityDef::PlayerStatic { .. }))
            });
            def.except_flags.set(DefFlags::PLAYER_STATIC, player_static);
        }
        let mask = |abilities: &[AbilityDef]| {
            abilities.iter().fold(0u32, |m, a| match a {
                AbilityDef::Triggered(t) => m | t.trigger.watch_mask(),
                _ => m,
            })
        };
        def.watch_mask = mask(&def.abilities)
            | def.keywords.iter().fold(0u32, |m, k| {
                m | self
                    .keyword_trigger(k)
                    .map_or(0, |id| match self.ability(id) {
                        AbilityDef::Triggered(t) => t.trigger.watch_mask(),
                        _ => 0,
                    })
            });
        def.except_watch_mask = def.copy_except.as_ref().map_or(0, |x| mask(&x.abilities));
        def.combat_static = def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(sa) if sa.affected.attacking
            || sa.affected.status.attacking_opponent
            || sa.affected.status.attacking_you_player
            || sa.affected.blocking
            || matches!(sa.condition, Some(
                StaticCondition::SourceAttacking
                    | StaticCondition::SourceAttackedBattle
                    | StaticCondition::SourceAttackingAlone
                    | StaticCondition::SourceAttackedOrBlocked
                    | StaticCondition::SourceBlocked
                    | StaticCondition::SourceBeingBlocked
                    | StaticCondition::DefenderControls { .. }
                    | StaticCondition::AttachedInCombatWith(_)
            ))
            // "As long as enchanted creature is attacking alone" (Security
            // Bypass).
            || matches!(&sa.condition, Some(StaticCondition::AttachedIs(f)) if f.status.attacking_alone))
        });
        let hand_reader = |a: &AbilityDef| {
            matches!(a, AbilityDef::Static(sa) if sa.parts.iter().any(|m| matches!(
                m,
                // Through a multiple ("twice the number of cards in your
                // hand", Masumaro, First to Live).
                Modification::ModifyPtPer { count, .. } | Modification::CdaPt { count, .. }
                    if count.reads_hand()
            )) || matches!(sa.condition, Some(
                StaticCondition::CardsInHand { .. }
                    | StaticCondition::HandExactly(_)
                    | StaticCondition::MoreCardsInHand
                    | StaticCondition::PlayerHand { .. }
                    | StaticCondition::PlayerMoreHand(_)
            )) || matches!(&sa.condition, Some(StaticCondition::Happened { count, .. })
                if count.kind.with_hand()))
        };
        // Its own statics, and those an ability of its grants ("until end
        // of turn, Ms. Marvel has base power equal to the number of cards
        // in your hand").
        def.hand_static = def.abilities.iter().any(|a| {
            hand_reader(a)
                || a.all_effects().iter().any(|e| {
                    matches!(e, Effect::GrantAbility { ability, .. }
                        if hand_reader(self.ability(*ability)))
                })
        });
        def.any_static = def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::Static(_)));
        def.step_static = def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(sa) if matches!(sa.condition, Some(StaticCondition::During(_))))
        });
        def.spent = self.spent_use(&def);
        def.spend_from = def.abilities.iter().find_map(|a| match a {
            AbilityDef::SpendOnlyFrom { from, this_way } => Some((from.clone(), *this_way)),
            _ => None,
        });
        def.cast_targets = match def.spell_ability() {
            // Targets only a kicked spell has aren't needed to cast it.
            Some((t, _)) => t[..def
                .kicker_targets
                .map_or(t.len(), |n| t.len().min(n.into()))]
                .to_vec(),
            // CR 702.140a: "target non-Human creature with the same owner
            // as this spell".
            None if def.mutating => {
                let human = self.subtype("Human");
                let mut f = ObjFilter {
                    types: TypeSet::default().with(CardType::Creature),
                    ..ObjFilter::default()
                };
                f.not_subtypes.push(human);
                f.status.you_own = true;
                vec![TargetSpec::Filtered(self.intern_filter(f))]
            }
            // "You can't choose an untapped creature as this spell's
            // target as you cast it." (CR 601.2c).
            None if def.cast_target_tapped => match def.enchant() {
                Some(TargetSpec::Creature) => vec![TargetSpec::TappedCreature],
                Some(_) => {
                    let f = ObjFilter {
                        tapped: Some(true),
                        ..ObjFilter::default()
                    };
                    vec![TargetSpec::Filtered(self.intern_filter(f))]
                }
                None => Vec::new(),
            },
            None => def.enchant().into_iter().collect(),
        };
        let mut flags = DefFlags::of(&def.abilities, def.keywords);
        flags.set(
            DefFlags::TRIGGER_GRANTS,
            flags.grants_abilities() && self.grants_triggers(&def.abilities),
        );
        // "can't be sacrificed", or a static granting it.
        flags.set(
            DefFlags::CANT_SAC,
            def.abilities.iter().any(|a| match a {
                AbilityDef::CantBeSacrificed => true,
                AbilityDef::Static(s) => s.parts.iter().any(|m| {
                    matches!(m, Modification::AddAbility(id)
                        if matches!(self.abilities.get(id.0 as usize), Some(AbilityDef::CantBeSacrificed)))
                }),
                _ => false,
            }),
        );
        flags.set(
            DefFlags::EQUIPMENT,
            def.subtypes.iter().any(|s| s == "Equipment"),
        );
        // CR 702.140c: a mutating creature spell's controller chooses, as
        // it resolves, whether it goes over or under.
        if def.mutating {
            flags.set(DefFlags::MID_CHOICE, true);
        }
        // "Enchant tapped creature" (Glimmerdust Nap): whether the Aura
        // is still legally attached changes as its permanent taps or
        // untaps (CR 704.5m), so a tap must mark the state-based check.
        flags.set(
            DefFlags::TAP_STATIC,
            match def.enchant().map(|t| self.base_spec(t)) {
                Some(TargetSpec::TappedCreature) => true,
                Some(TargetSpec::Filtered(f)) => self.filter(f).tapped.is_some(),
                _ => false,
            },
        );
        // A granted static that reads tapped state ("has hexproof as long
        // as it's untapped" given by Giant's Amulet) changes as its bearer
        // taps, like one of the card's own.
        flags.set(
            DefFlags::TAP_STATIC,
            def.abilities.iter().any(|a| {
                matches!(a, AbilityDef::Static(sa) if sa.parts.iter().any(|m| matches!(m,
                    Modification::AddAbility(id) if DefFlags::of(
                        std::slice::from_ref(self.ability(*id)),
                        KeywordSet::default(),
                    )
                    .has_tap_static())))
            }),
        );
        // A granted "spells ... that target this creature cost {2} more"
        // (Jubilant Skybonder): the granter counts as a cost changer, so
        // `GameState::cost_change_sources` turns the check on.
        if def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(sa) if sa.parts.iter().any(|m| matches!(m,
                Modification::AddAbility(id) if matches!(self.ability(*id),
                    AbilityDef::CostChange(cc) if cc.target.is_some()))))
        }) {
            flags.set(DefFlags::COST_CHANGE, true);
        }
        def.history_static = def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(sa)
                if sa.condition.as_ref().is_some_and(StaticCondition::refreshes_with_turn_log)
                || sa.parts.iter().any(|m| matches!(
                m,
                Modification::ModifyPtPer { count, .. } | Modification::CdaPt { count, .. }
                    if count.reads_history()
            )))
        });
        flags.set(
            DefFlags::TURN_STATIC,
            def.hand_static || def.step_static || def.history_static,
        );
        // "the amount of mana spent to cast that spell".
        let reads_that = def.counts.iter().any(|c| {
            let c = match c {
                CountExpr::Times(_, inner) => &**inner,
                c => c,
            };
            matches!(
                c,
                CountExpr::ThatSpellSpent | CountExpr::ThatSpellSpentColors
            )
        });
        let mana_from = def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Triggered(t) if matches!(t.trigger, TriggerSpec::CastsFiltered {
                from: SpellFrom::ManaFromThis,
                ..
            }))
        });
        flags.set(DefFlags::MANA_FROM_WATCH, mana_from);
        // "If the amount of mana spent to cast that spell was less than its
        // mana value": a target check, or a trigger condition about the
        // triggering spell.
        // "the amount of mana spent to cast that spell" about a target
        // spell (Mana Sculpt): cast before the card that reads it.
        let target_spent = def
            .counts
            .iter()
            .any(|c| matches!(c, CountExpr::TargetSpent(_)));
        let underpaid = target_spent || def.abilities.iter().any(|a| {
            a.all_effects().iter().any(
                |e| matches!(e, Effect::IfTarget { filter, .. } if filter.status.underpaid),
            ) || matches!(a, AbilityDef::Triggered(t)
                if matches!(t.condition, Some(Condition::Static(i))
                    if matches!(self.condition(i), StaticCondition::TriggerIs(f) if f.status.underpaid)))
        });
        flags.set(DefFlags::UNDERPAID_WATCH, underpaid);
        // "Other creatures you control enter with an additional +1/+1
        // counter on them for each mana from a Treasure spent to cast them."
        // (Kalain, Reclusive Painter): other spells' Treasure mana.
        let others_treasure = def
            .counts
            .iter()
            .any(|c| matches!(c, CountExpr::SpentTreasure))
            && def
                .abilities
                .iter()
                .any(|a| matches!(a, AbilityDef::Replacement(..)));
        flags.set(
            DefFlags::SPENT_WATCH,
            reads_that || mana_from || others_treasure || self.watches_spent(&def.abilities),
        );
        // "Creatures you control have '{T}: Add one mana of any color.
        // Spend this mana only to cast a creature spell.'" (Inga and
        // Esika): a granted restricted mana ability counts its granter in
        // `GameState::restricted_mana_sources`, and payment then looks at
        // every permanent's abilities while an ability granter is in play.
        if def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(s) if s.parts.iter().any(|m| matches!(m,
                Modification::AddAbility(id) if matches!(self.ability(*id), AbilityDef::RestrictedMana { .. }))))
        }) {
            flags.set(DefFlags::RESTRICTED_MANA, true);
        }
        // "Enchanted creature ... can only attack alone" (Errantry): a
        // granted attack restriction counts its source in
        // `GameState::attack_rule_sources` too.
        if def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(s) if s.parts.iter().any(|m| matches!(m,
                Modification::AddAbility(id) if matches!(self.ability(*id), AbilityDef::AttackUnless { .. }))))
        }) {
            flags.set(DefFlags::ATTACK_RULE, true);
        }
        // "All Sliver creatures have absorb 1": a granted replacement or
        // prevention ability counts its granter in
        // `GameState::replacement_sources`, so replacements are looked for.
        if def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(s) if s.parts.iter().any(|m| matches!(m,
                Modification::AddAbility(id) if matches!(self.ability(*id), AbilityDef::Replacement(r) if !matches!(r.replaces, Replaces::Enters)))))
        }) {
            flags.set(DefFlags::REPLACEMENTS, true);
        }
        flags.set(DefFlags::MARKS, !def.marks.is_empty());
        flags.set(DefFlags::GRANTED_ONCE, def.granted_once);
        flags.set(DefFlags::BANDING, def.keywords.contains(Keyword::Banding));
        // CR 714.2d: the final chapter number is the greatest among its
        // chapter abilities.
        def.final_chapter = def
            .abilities
            .iter()
            .filter_map(|a| match a {
                AbilityDef::Triggered(TriggeredAbility {
                    trigger: TriggerSpec::Chapter(mask),
                    ..
                }) if *mask != 0 => u8::try_from(15 - mask.leading_zeros()).ok(),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        flags.set(DefFlags::SAGA, def.final_chapter > 0);
        // "Equipped creature has ... \"You can't lose the game and your
        // opponents can't win the game.\"" (Cloudsteel Kirin): a static
        // ability granting a player-level one.
        let grants_player_static = def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(sa) if sa.parts.iter().any(|m| {
                matches!(m, Modification::AddAbility(x)
                    if matches!(self.ability(*x), AbilityDef::PlayerStatic { .. }))
            }))
        });
        self.static_player_grants |= grants_player_static;
        def.grants_player_static = grants_player_static;
        flags.set(
            DefFlags::PLAYER_STATIC,
            grants_player_static
                || def.abilities.iter().any(|a| {
                    matches!(
                        a,
                        AbilityDef::PlayerStatic { .. }
                            | AbilityDef::TriggerAgain { .. }
                            | AbilityDef::CastFree { .. }
                            | AbilityDef::CardGrant(_)
                    )
                }),
        );
        def.flags = flags;
        def.exile_works = def.abilities.iter().any(|a| match a {
            AbilityDef::Triggered(t) => t.from_exile,
            AbilityDef::Activated(ab) => ab.from_exile,
            _ => false,
        });
        def.graveyard_statics = def.abilities.iter().any(|a| {
            matches!(a, AbilityDef::Static(sa)
                if sa.condition.as_ref().is_some_and(StaticCondition::asks_graveyard))
        });
        def.other_casts = def.evoke.is_some()
            || def.alt_cost.is_some()
            || def.dash.is_some()
            || def.warp.is_some()
            || def.sneak.is_some()
            || def.web_slinging.is_some()
            || def.impending.is_some()
            || def.bestow_face.is_some()
            || def.mutate_face.is_some()
            || def.overload_face.is_some()
            || def.awaken_face.is_some()
            || def.morph.is_some()
            || def.suspend.is_some()
            || def.foretell.is_some()
            || def.plot.is_some();
        def.pick_cost = def.picks_many_cost();
        def.mana_req = def.mana_cost.requirements(0);
        def.targeted_life = def
            .abilities
            .iter()
            .any(|a| matches!(a, AbilityDef::TargetedLife(_)));
        def.printed = Some(crate::state::Characteristics {
            def: r,
            colors: def.colors(),
            supertypes: def.supertypes,
            types: def.types,
            subtypes: def.subtype_ids,
            power: crate::state::pt16(def.power.unwrap_or(0)),
            toughness: crate::state::pt16(def.toughness.unwrap_or(0)),
            keywords: def.keywords,
            abilities: def.ability_ids,
            name: None,
        });
        self.by_name.insert(def.name.clone(), r);
        if slot.is_some() {
            self.defs[r.0 as usize] = def;
        } else {
            self.defs.push(def);
        }
        r
    }

    /// The definition a card not yet compiled will have, for a card that
    /// names it ("if you control a creature named Tower Worker" on Power
    /// Plant Worker, compiled first): a slot `add` fills when that card
    /// arrives. Without it the name stood for no card, and the condition
    /// was never true. Nothing while the pool is empty.
    pub fn reserve(&mut self, name: &str) -> Option<CardRef> {
        if let Some(r) = self.reserved.get(name) {
            return Some(*r);
        }
        let mut hold = self.defs.first()?.clone();
        hold.name = name.to_string();
        let r = CardRef(u32::try_from(self.defs.len()).expect("card pool too large"));
        self.defs.push(hold);
        self.reserved.insert(name.to_string(), r);
        Some(r)
    }

    /// A name reserved and never defined, if any: an error in the caller.
    pub fn unfilled_reservation(&self) -> Option<&str> {
        self.reserved.keys().next().map(String::as_str)
    }

    /// Link a Class's levels or a Case's states (`CardDef::stages`), the
    /// card itself first.
    pub fn set_stages(&mut self, stages: &[CardRef]) {
        for r in stages {
            self.defs[r.0 as usize].stages = stages.to_vec();
        }
    }

    /// Make `r` findable by `key` as well as its name.
    pub fn alias(&mut self, key: &str, r: CardRef) {
        self.by_name.insert(key.to_string(), r);
    }

    pub fn get(&self, r: CardRef) -> &CardDef {
        &self.defs[r.0 as usize]
    }

    pub fn lookup(&self, name: &str) -> Option<CardRef> {
        self.by_name.get(name).copied()
    }

    /// Every key that finds a token definition named `name`, in order:
    /// the name itself and each definition's own key ("Illusion" and
    /// "1/1 blue Illusion creature"), for a caller that has a token's
    /// name and must tell the definitions that share it apart.
    pub fn token_keys(&self, name: &str) -> Vec<&str> {
        let mut keys: Vec<&str> = self
            .by_name
            .iter()
            .filter(|(_, r)| {
                let d = self.get(**r);
                d.token && d.name == name
            })
            .map(|(k, _)| k.as_str())
            .collect();
        keys.sort_unstable();
        keys
    }

    /// Link a definition to its other faces after both are in the pool (a
    /// double-faced card's faces name each other).
    pub fn set_faces(&mut self, r: CardRef, layout: Layout, faces: Vec<CardRef>) {
        let d = &mut self.defs[r.0 as usize];
        d.layout = layout;
        d.faces = faces;
    }

    /// CR 702.102: the fused split spell of a split card whose halves
    /// `left` and `right` both have fuse: the halves' combined
    /// characteristics (CR 702.102b, c), and one spell ability that does
    /// the left half's instructions and then the right half's (702.102d),
    /// each half's targets its own (`CardDef::fused`). Nothing when a half
    /// isn't a plain spell, or both read counts of their own.
    pub fn add_fused(&mut self, name: &str, left: CardRef, right: CardRef) -> Option<CardRef> {
        let (l, r) = (self.get(left), self.get(right));
        if !l.counts.is_empty() && !r.counts.is_empty() {
            return None;
        }
        let spell = |d: &CardDef| match d.abilities.as_slice() {
            [AbilityDef::Spell { targets, effects }] => Some((targets.clone(), effects.clone())),
            _ => None,
        };
        let ((mut targets, mut effects), (rt, re)) = (spell(l)?, spell(r)?);
        let split = (
            u16::try_from(effects.len()).ok()?,
            u16::try_from(targets.len()).ok()?,
        );
        targets.extend(rt);
        effects.extend(re);
        let mut fused = l.clone();
        fused.name = name.to_string();
        fused.mana_cost =
            ManaCost::parse(&format!("{}{}", l.mana_cost, r.mana_cost)).unwrap_or_default();
        fused.types = l.types.union(r.types);
        fused.keywords = l
            .keywords
            .union(r.keywords)
            .difference(KeywordSet::NONE.with(Keyword::Fuse));
        fused.abilities = vec![AbilityDef::Spell { targets, effects }];
        fused.oracle_text = format!("{}\n{}", l.oracle_text, r.oracle_text);
        if fused.counts.is_empty() {
            fused.counts.clone_from(&r.counts);
        }
        fused.fused = Some(split);
        fused.faces = Vec::new();
        let keep = self.by_name.clone();
        let from = self.ability_count();
        let f = self.add(fused);
        let to = self.ability_count();
        self.set_counts_owner(from, to, f);
        self.by_name = keep;
        Some(f)
    }

    /// A split card whose halves are permanents (a Room, CR 709.5): adds
    /// the definitions of its fully locked and fully unlocked states and
    /// links all five (`CardDef::doors`). Each half's "When you unlock
    /// this door" learns which door it is. Nothing for other cards.
    pub fn add_room_doors(&mut self, root: CardRef) {
        let d = self.get(root);
        let (&[left, right], Layout::Split) = (d.faces.as_slice(), d.layout) else {
            return;
        };
        if !self.get(left).types.is_permanent_type() {
            return;
        }
        let root_name = d.name.clone();
        for (half, door) in [(left, 0u8), (right, 1u8)] {
            for id in self
                .get(half)
                .ability_ids
                .iter()
                .copied()
                .collect::<Vec<_>>()
            {
                if let AbilityDef::Triggered(t) = &mut self.abilities[id.0 as usize]
                    && let TriggerSpec::UnlocksDoor { door: d } = &mut t.trigger
                {
                    *d = door;
                }
            }
        }
        let (l, r) = (self.get(left).clone(), self.get(right).clone());
        // Both unlocked: both names, costs, and rules texts (CR 709.5).
        let mut both = l.clone();
        both.name.clone_from(&root_name);
        both.mana_cost =
            ManaCost::parse(&format!("{}{}", l.mana_cost, r.mana_cost)).unwrap_or_default();
        both.abilities.extend(r.abilities.iter().cloned());
        both.keywords = l.keywords.union(r.keywords);
        both.oracle_text = format!("{}\n{}", l.oracle_text, r.oracle_text);
        // Neither: the shared type line only.
        let mut none = l.clone();
        none.name = String::new();
        none.mana_cost = ManaCost::default();
        none.abilities.clear();
        none.keywords = KeywordSet::NONE;
        none.oracle_text = String::new();
        let keep = self.by_name.clone();
        let both = self.add(both);
        let none = self.add(none);
        self.by_name = keep;
        // The halves' abilities themselves, so a door's triggers are the
        // ones its half registered.
        let ids: AbilitySet = l
            .ability_ids
            .iter()
            .chain(r.ability_ids.iter())
            .copied()
            .collect();
        let b = &mut self.defs[both.0 as usize];
        b.ability_ids = ids;
        if let Some(p) = &mut b.printed {
            p.abilities = ids;
        }
        let doors = RoomDoors {
            root,
            left,
            right,
            both,
            none,
        };
        for x in [root, left, right, both, none] {
            let d = &mut self.defs[x.0 as usize];
            d.doors = Some(Box::new(doors));
            if x != root {
                d.flags.set(DefFlags::ROOM, true);
            }
        }
    }

    /// Intern a name an effect gives an object.
    pub fn name_id(&mut self, name: &str) -> NameId {
        let i = if let Some(i) = self.names.iter().position(|n| n == name) {
            i
        } else {
            self.names.push(name.to_string());
            self.names.len() - 1
        };
        let n = u16::try_from(i + 1).expect("too many names");
        NameId(std::num::NonZeroU16::new(n).expect("from 1"))
    }

    pub fn name_text(&self, n: NameId) -> &str {
        &self.names[usize::from(n.0.get()) - 1]
    }

    /// Intern a subtype name.
    pub fn subtype(&mut self, name: &str) -> Subtype {
        if let Some(id) = self.subtype_ids.get(name) {
            return *id;
        }
        let id = Subtype(u16::try_from(self.subtypes.len()).expect("too many subtypes"));
        self.subtypes.push(name.to_string());
        self.subtype_ids.insert(name.to_string(), id);
        id
    }

    /// A card with freerunning is in the pool (CR 702.173a): record
    /// combat damage that Assassins deal to players.
    pub fn note_freerunning(&mut self) {
        if self.assassin.is_none() {
            self.assassin = Some(self.subtype("Assassin"));
        }
    }

    /// A card with prowl is in the pool (CR 702.76a): record combat damage
    /// to players by creatures of these types.
    pub fn note_prowl(&mut self, types: &[Subtype]) {
        for t in types {
            if !self.prowl_types.contains(t) {
                self.prowl_types.push(*t);
            }
        }
    }

    /// The creature types prowl cards in the pool watch.
    pub fn prowl_types(&self) -> &[Subtype] {
        &self.prowl_types
    }

    /// Counters put on permanents this turn, by whom
    /// (`GameState::counters_put_this_turn`).
    pub const HISTORY_COUNTERS: u8 = 1;
    /// Damage each source has dealt (`GameState::dealt_damage_ever`).
    pub const HISTORY_DAMAGE: u8 = 2;
    /// Excess damage dealt to each player's creatures and planeswalkers
    /// this turn (`TurnEvent::ExcessDamaged`).
    pub const HISTORY_EXCESS: u8 = 4;
    /// The spells each player cast this game (`GameState::cast_this_game`).
    pub const HISTORY_CAST_NAMES: u8 = 8;

    /// A card in the pool reads a per-object history: the game keeps it.
    pub fn note_history(&mut self, h: u8) {
        self.history |= h;
    }

    /// Whether the game keeps a per-object history.
    #[must_use]
    pub const fn history(&self, h: u8) -> bool {
        self.history & h != 0
    }

    /// The Assassin type, if a card with freerunning is in the pool.
    pub fn assassin(&self) -> Option<Subtype> {
        self.assassin
    }

    pub fn subtype_lookup(&self, name: &str) -> Option<Subtype> {
        self.subtype_ids.get(name).copied()
    }

    /// How many subtypes are interned (`Subtype(0)` up to this).
    pub fn subtype_count(&self) -> usize {
        self.subtypes.len()
    }

    pub fn subtype_name(&self, s: Subtype) -> &str {
        if s == Subtype::ALL_CREATURE_TYPES {
            return "(every creature type)";
        }
        self.subtypes.get(s.0 as usize).map_or("?", String::as_str)
    }

    /// Every registered ability's id.
    pub fn ability_ids(&self) -> impl Iterator<Item = AbilityId> + '_ {
        (0..self.abilities.len()).map(|i| AbilityId(u32::try_from(i).expect("few abilities")))
    }

    pub fn ability(&self, id: AbilityId) -> &AbilityDef {
        &self.abilities[id.0 as usize]
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (CardRef, &CardDef)> {
        self.defs
            .iter()
            .enumerate()
            .map(|(i, d)| (CardRef(u32::try_from(i).unwrap_or(u32::MAX)), d))
    }
}

/// CR 702.103b: what a creature card with bestow is as a bestowed Aura
/// spell or permanent: an Aura enchantment with enchant creature, no
/// longer a creature, without its creature types (these are copiable
/// values); everything else (name, mana cost, abilities) as printed.
fn bestowed_aura(def: &CardDef) -> CardDef {
    let mut face = def.clone();
    face.types = def
        .types
        .without(CardType::Creature)
        .with(CardType::Enchantment);
    face.subtypes = vec!["Aura".to_string()];
    face.power = None;
    face.toughness = None;
    face.abilities
        .insert(0, AbilityDef::Enchant(TargetSpec::Creature));
    face.bestow_face = None;
    face
}

/// Builder for M1 card definitions.
pub struct Builder(CardDef);

impl Builder {
    #[allow(clippy::too_many_lines)] // one line per field
    pub fn new(name: &str, cost: &str) -> Self {
        Builder(CardDef {
            hand_static: false,
            pick_cost: false,
            targeted_life: false,
            mana_req: crate::mana::ManaRequirement::default(),
            spent: SpentUse::default(),
            spend_from: None,
            step_static: false,
            any_static: false,
            history_static: false,
            other_casts: false,
            no_mana_cost: false,
            counts: Vec::new(),
            combat_static: false,
            grants_player_static: false,
            layout: Layout::Normal,
            faces: Vec::new(),
            name: name.to_string(),
            mana_cost: ManaCost::parse(cost).unwrap_or_else(|e| panic!("{name}: {e}")),
            color_indicator: None,
            supertypes: SupertypeSet::default(),
            types: TypeSet::default(),
            subtypes: Vec::new(),
            power: None,
            toughness: None,
            keywords: KeywordSet::NONE,
            abilities: Vec::new(),
            oracle_text: String::new(),
            token: false,
            emblem: false,
            loyalty: 0,
            defense: 0,
            rooms: Vec::new(),
            doors: None,
            fused: None,
            stages: Vec::new(),
            marks: Marks::NONE,
            copy_except: None,
            subtype_ids: SubtypeSet::new(),
            ability_ids: AbilitySet::new(),
            except_subtype_ids: SubtypeSet::new(),
            except_ability_ids: AbilitySet::new(),
            except_flags: DefFlags::default(),
            additional: Cost::default(),
            kicker: None,
            kicker2: None,
            kicker_cost: None,
            kicker_targets: None,
            self_cost: None,
            morph_less: None,
            buyback: None,
            buyback_sacrifice: None,
            buyback_discard: 0,
            morph: None,
            evoke: None,
            dash: None,
            warp: None,
            warp_life: 0,
            warp_graveyard: false,
            blitz_graveyard: false,
            sneak: None,
            web_slinging: None,
            impending: None,
            harmonize: None,
            bestow: None,
            bestow_face: None,
            mutate: None,
            mutate_graveyard: false,
            mutate_face: None,
            mutating: false,
            aura_face: None,
            overload: None,
            overload_face: None,
            prototype: None,
            prototype_face: None,
            blitz: false,
            haunted: None,
            haunt_spell: None,
            reconfigure: false,
            read_ahead: false,
            cleaved: None,
            cleave_face: None,
            prowl: false,
            emerge: false,
            offering: false,
            miracle: None,
            awaken: None,
            awaken_face: None,
            goads: false,
            conspire: false,
            compleated: false,
            casualty: 0,
            storm: false,
            dredge: 0,
            replicate: None,
            replicate_energy: 0,
            multikicker: None,
            disturb: None,
            graveyard_exile: false,
            links_exile: false,
            teamwork: 0,
            optional_cost: None,
            hand_exile_less: None,
            ripple: 0,
            gravestorm: false,
            splice: None,
            splice_instant_sorcery: false,
            alt_cost: None,
            additional_or: None,
            flash_if: None,
            keywords_if: None,
            flash_cleanup: false,
            opponent_discard_enters: false,
            opponent_discard_counters: 0,
            secret_choice: false,
            flash_with_additional: false,
            unkicked_targets: None,
            kicked_drops: None,
            cast_snapshot: None,
            cast_only: None,
            offspring: None,
            bargain: false,
            aura_stays: false,
            strive: None,
            target_cost: None,
            target_cost_colors: crate::mana::ColorSet::default(),
            uncounterable: false,
            cast_target_tapped: false,
            grave_more: None,
            uncopyable: false,
            x_max_players: false,
            uncounterable_if: None,
            cond_cost: None,
            cond_cost2: None,
            less_colors: [0; 5],
            granted_once: false,
            madness: None,
            foretell: None,
            as_transforms: None,
            plot: None,
            suspend: None,
            spree: Vec::new(),
            tiered: Vec::new(),
            equip_discount: 0,
            equipment_discount: false,
            gift: None,
            entwine: None,
            escalate: None,
            mode_cost: None,
            modes_if: None,
            escape: None,
            mayhem: None,
            modular: 0,
            graft: 0,
            vanishing: 0,
            fading: 0,
            flashback: None,
            retrace: false,
            beam_me_up: false,
            exile_cast: false,
            exile_works: false,
            graveyard_statics: false,
            graveyard_cast: None,
            graveyard_alias: None,
            watch_mask: 0,
            except_watch_mask: 0,
            printed: None,
            cast_targets: Vec::new(),
            flags: DefFlags::default(),
            final_chapter: 0,
        })
    }

    /// What this card's copy effects add to what they copy (CR 707.9b).
    #[must_use]
    pub fn copy_except(mut self, x: CopyExcept) -> Self {
        self.0.copy_except = Some(x);
        self
    }

    /// Mark this as a token definition (CR 111).
    #[must_use]
    pub fn token(mut self) -> Self {
        self.0.token = true;
        self
    }

    /// The card's variable amounts (`Num::Count`).
    #[must_use]
    pub fn counts(mut self, counts: Vec<CountExpr>) -> Self {
        self.0.counts = counts;
        self
    }

    /// The card's layout and its other faces (already in the pool).
    #[must_use]
    pub fn faces(mut self, layout: Layout, faces: Vec<CardRef>) -> Self {
        self.0.layout = layout;
        self.0.faces = faces;
        self
    }

    #[must_use]
    pub fn emblem(mut self) -> Self {
        self.0.emblem = true;
        self
    }

    /// A dungeon card's next room (CR 309.4).
    #[must_use]
    pub fn room(mut self, room: Room) -> Self {
        self.0.rooms.push(room);
        self
    }

    #[must_use]
    pub fn marks(mut self, m: Marks) -> Self {
        self.0.marks = Marks(self.0.marks.0 | m.0);
        self
    }

    #[must_use]
    pub fn loyalty(mut self, n: u32) -> Self {
        self.0.loyalty = n;
        self
    }

    #[must_use]
    pub fn defense(mut self, n: u32) -> Self {
        self.0.defense = n;
        self
    }

    #[must_use]
    pub fn color_indicator(mut self, c: impl IntoIterator<Item = Color>) -> Self {
        self.0.color_indicator = Some(ColorSet::of(c));
        self
    }

    #[must_use]
    pub fn types(mut self, types: impl IntoIterator<Item = CardType>) -> Self {
        self.0.types = TypeSet::of(types);
        self
    }

    #[must_use]
    pub fn supertypes(mut self, s: impl IntoIterator<Item = Supertype>) -> Self {
        self.0.supertypes = SupertypeSet::of(s);
        self
    }

    #[must_use]
    pub fn subtypes(mut self, s: &[&str]) -> Self {
        self.0.subtypes = s.iter().map(|x| (*x).to_string()).collect();
        self
    }

    #[must_use]
    pub fn pt(mut self, power: i32, toughness: i32) -> Self {
        self.0.power = Some(power);
        self.0.toughness = Some(toughness);
        self
    }

    #[must_use]
    pub fn keywords(mut self, k: impl IntoIterator<Item = Keyword>) -> Self {
        self.0.keywords = KeywordSet::of(k);
        self
    }

    #[must_use]
    pub fn additional_cost(mut self, cost: Cost) -> Self {
        self.0.additional = cost;
        self
    }

    /// The other of two additional costs ("... or pay {3}").
    #[must_use]
    pub fn additional_or(mut self, cost: Cost) -> Self {
        self.0.additional_or = Some(Box::new(cost));
        self
    }

    /// Kicker (CR 702.33).
    #[must_use]
    pub fn kicker(mut self, cost: ManaCost) -> Self {
        self.0.kicker = Some(Box::new(cost));
        self
    }

    /// "Kicker {R} and/or {W}": the second kicker (CR 702.33f).
    #[must_use]
    pub fn kicker2(mut self, cost: ManaCost) -> Self {
        self.0.kicker2 = Some(Box::new(cost));
        self
    }

    /// A kicker cost other than mana ("Kicker—Sacrifice a creature.").
    #[must_use]
    pub fn kicker_cost(mut self, cost: Cost) -> Self {
        self.0.kicker = Some(Box::new(cost.mana.clone()));
        self.0.kicker_cost = Some(Box::new(cost));
        self
    }

    /// What the card's text takes off its morph or disguise cost.
    #[must_use]
    pub fn morph_less(mut self, less: SelfCost) -> Self {
        self.0.morph_less = Some(less);
        self
    }

    /// Morph, megamorph, or disguise (CR 702.37, 702.168).
    #[must_use]
    pub fn morph(mut self, cost: ManaCost, kind: MorphKind) -> Self {
        self.0.morph = Some(Box::new((
            Cost {
                mana: cost,
                ..Cost::default()
            },
            kind,
        )));
        self
    }

    /// Morph with a cost other than mana ("Morph—Pay 5 life.").
    #[must_use]
    pub fn morph_cost(mut self, cost: Cost) -> Self {
        self.0.morph = Some(Box::new((cost, MorphKind::Morph)));
        self
    }

    /// Evoke (CR 702.74).
    #[must_use]
    pub fn evoke(mut self, cost: ManaCost) -> Self {
        self.0.evoke = Some(Box::new(cost));
        self
    }

    /// "You may cast this spell as though it had flash. If you cast it
    /// any time a sorcery couldn't have been cast, ..." (Spider Climb).
    #[must_use]
    pub fn flash_cleanup(mut self) -> Self {
        self.0.flash_cleanup = true;
        self
    }

    /// "If a spell or ability an opponent controls causes you to discard
    /// this card, put it onto the battlefield instead ...".
    #[must_use]
    pub fn opponent_discard_enters(mut self) -> Self {
        self.0.opponent_discard_enters = true;
        self
    }

    /// "... onto the battlefield with two +1/+1 counters on it instead
    /// ..." (Dodecapod).
    #[must_use]
    pub fn opponent_discard_counters(mut self, n: u8) -> Self {
        self.0.opponent_discard_counters = n;
        self
    }

    /// "secretly choose": the kept choices are hidden.
    #[must_use]
    pub fn secret_choice(mut self) -> Self {
        self.0.secret_choice = true;
        self
    }

    /// `CardDef::flash_with_additional`.
    #[must_use]
    pub fn flash_with_additional(mut self) -> Self {
        self.0.flash_with_additional = true;
        self
    }

    /// The condition judged as the spell is cast (`AsCast`).
    #[must_use]
    pub fn cast_snapshot(mut self, condition: u16) -> Self {
        self.0.cast_snapshot = Some(condition);
        self
    }

    /// A kicked spell doesn't have its first `n` targets (CR 601.2c).
    #[must_use]
    pub fn kicked_drops(mut self, n: u8) -> Self {
        self.0.kicked_drops = Some(n);
        self
    }

    /// Targets declared after this many only if kicked (CR 601.2c).
    #[must_use]
    pub fn unkicked_targets(mut self, n: u8) -> Self {
        self.0.unkicked_targets = Some(n);
        self
    }

    /// Sneak (CR 702.190).
    #[must_use]
    pub fn sneak(mut self, cost: ManaCost) -> Self {
        self.0.sneak = Some(Box::new(cost));
        self
    }

    /// Impending N (CR 702.176).
    #[must_use]
    pub fn impending(mut self, n: u32, cost: ManaCost) -> Self {
        self.0.impending = Some(Box::new((n, cost)));
        self
    }

    /// Web-slinging (CR 702.188).
    #[must_use]
    pub fn web_slinging(mut self, cost: ManaCost) -> Self {
        self.0.web_slinging = Some(Box::new(cost));
        self
    }

    /// Harmonize (CR 702.180).
    #[must_use]
    pub fn harmonize(mut self, cost: ManaCost) -> Self {
        self.0.harmonize = Some(Box::new(cost));
        self
    }

    /// Warp (CR 702.185).
    #[must_use]
    pub fn warp(mut self, cost: ManaCost) -> Self {
        self.0.warp = Some(Box::new(cost));
        self
    }

    /// "Warp—{B}, Pay 2 life.": life paid with the warp cost.
    #[must_use]
    pub fn warp_life(mut self, life: u8) -> Self {
        self.0.warp_life = life;
        self
    }

    /// "You may cast this card from your graveyard using its warp
    /// ability."
    #[must_use]
    pub fn warp_graveyard(mut self) -> Self {
        self.0.warp_graveyard = true;
        self
    }

    /// "You may cast this card from your graveyard using its blitz
    /// ability."
    #[must_use]
    pub fn blitz_graveyard(mut self) -> Self {
        self.0.blitz_graveyard = true;
        self
    }

    /// Prowl (CR 702.76a): the alternative cost, and its condition.
    #[must_use]
    pub fn prowl(mut self, cost: ManaCost, condition: u16) -> Self {
        self.0.alt_cost = Some(Box::new(AltCost {
            cost: Cost {
                mana: cost,
                ..Cost::default()
            },
            count: 1,
            condition: Some(condition),
            others_gain: 0,
            evoke: false,
        }));
        self.0.prowl = true;
        self
    }

    /// Emerge (CR 702.119a): "You may cast this spell by sacrificing a
    /// creature and paying the emerge cost reduced by that creature's mana
    /// value."
    #[must_use]
    pub fn emerge(mut self, cost: ManaCost) -> Self {
        self.0.alt_cost = Some(Box::new(AltCost {
            cost: Cost {
                mana: cost,
                sacrifice: Some(SacCost::Filter(ObjFilter::creatures())),
                ..Cost::default()
            },
            count: 1,
            condition: None,
            others_gain: 0,
            evoke: false,
        }));
        self.0.emerge = true;
        self
    }

    /// Offering (CR 702.48a): "[Quality] offering": "you may sacrifice a
    /// [quality] permanent. If you chose to pay the additional cost, this
    /// spell's total cost is reduced by the sacrificed permanent's mana
    /// cost, and you may cast this spell any time you could cast an
    /// instant." Modeled as an alternative cost of the card's own mana
    /// cost with the sacrifice (the card has no other alternative cost).
    #[must_use]
    pub fn offering(mut self, quality: ObjFilter) -> Self {
        self.0.alt_cost = Some(Box::new(AltCost {
            cost: Cost {
                mana: self.0.mana_cost.clone(),
                sacrifice: Some(SacCost::Filter(quality)),
                ..Cost::default()
            },
            count: 1,
            condition: None,
            others_gain: 0,
            evoke: false,
        }));
        self.0.offering = true;
        self
    }

    /// Cleave (CR 702.148a): the alternative cost, and the spell ability
    /// without the bracketed words.
    #[must_use]
    pub fn cleave(mut self, cost: ManaCost, cleaved: AbilityDef) -> Self {
        self.0.alt_cost = Some(Box::new(AltCost {
            cost: Cost {
                mana: cost,
                ..Cost::default()
            },
            count: 1,
            condition: None,
            others_gain: 0,
            evoke: false,
        }));
        self.0.cleaved = Some(Box::new(cleaved));
        self
    }

    /// Read ahead (CR 702.155a): its entering choice, and its chapters.
    #[must_use]
    pub fn read_ahead(mut self) -> Self {
        self.0.read_ahead = true;
        self.0
            .abilities
            .push(AbilityDef::Replacement(ReplacementAbility {
                replaces: Replaces::Enters,
                replacement: Replacement::EnterReadAhead,
                then: Vec::new(),
                condition: None,
                joined: false,
                may: false,
            }));
        self
    }

    /// Reconfigure (CR 702.151): an Equipment creature that may equip.
    #[must_use]
    pub fn reconfigure(mut self) -> Self {
        self.0.reconfigure = true;
        self
    }

    /// Haunt (CR 702.55): the haunted creature's dies ability, and an
    /// instant's or sorcery's trigger as it goes to the graveyard.
    #[must_use]
    pub fn haunt(mut self, haunted: Option<AbilityId>, spell: Option<AbilityId>) -> Self {
        self.0.haunted = haunted;
        self.0.haunt_spell = spell;
        self
    }

    /// Blitz (CR 702.152a): the alternative cost is a blitz cost.
    #[must_use]
    pub fn blitz(mut self, cost: Cost) -> Self {
        self.0.alt_cost = Some(Box::new(AltCost {
            cost,
            count: 1,
            condition: None,
            others_gain: 0,
            evoke: false,
        }));
        self.0.blitz = true;
        self
    }

    /// Prototype (CR 702.160a): the alternative mana cost, power, and
    /// toughness.
    #[must_use]
    pub fn prototype(mut self, cost: ManaCost, power: i32, toughness: i32) -> Self {
        self.0.prototype = Some(Box::new((cost, power, toughness)));
        self
    }

    /// Dash (CR 702.109).
    #[must_use]
    pub fn dash(mut self, cost: ManaCost) -> Self {
        self.0.dash = Some(Box::new(cost));
        self
    }

    /// Bestow (CR 702.103).
    #[must_use]
    pub fn bestow(mut self, cost: ManaCost) -> Self {
        self.0.bestow = Some(Box::new(cost));
        self
    }

    /// Mutate (CR 702.140).
    #[must_use]
    pub fn mutate(mut self, cost: ManaCost) -> Self {
        self.0.mutate = Some(Box::new(cost));
        self
    }

    /// "You may cast this card from your graveyard using its mutate
    /// ability." (CR 601.3).
    #[must_use]
    pub fn mutate_graveyard(mut self) -> Self {
        self.0.mutate_graveyard = true;
        self
    }

    /// Conspire (CR 702.78).
    #[must_use]
    pub fn conspire(mut self) -> Self {
        self.0.conspire = true;
        self
    }

    /// Compleated (CR 702.150).
    #[must_use]
    pub fn compleated(mut self) -> Self {
        self.0.compleated = true;
        self
    }

    /// Dredge N (CR 702.52).
    #[must_use]
    pub fn dredge(mut self, n: u8) -> Self {
        self.0.dredge = n;
        self
    }

    /// Awaken N (CR 702.113).
    #[must_use]
    pub fn awaken(mut self, n: u8, cost: ManaCost) -> Self {
        self.0.awaken = Some((n, Box::new(cost)));
        self
    }

    /// Storm (CR 702.40).
    #[must_use]
    pub fn storm(mut self) -> Self {
        self.0.storm = true;
        self
    }

    /// Gravestorm (CR 702.69).
    #[must_use]
    pub fn gravestorm(mut self) -> Self {
        self.0.gravestorm = true;
        self
    }

    /// Disturb (CR 702.146).
    #[must_use]
    pub fn disturb(mut self, cost: ManaCost) -> Self {
        self.0.disturb = Some(Box::new(cost));
        self
    }

    /// "If this would be put into a graveyard from anywhere, exile it
    /// instead."
    #[must_use]
    pub fn graveyard_exile(mut self) -> Self {
        self.0.graveyard_exile = true;
        self
    }

    /// Multikicker (CR 702.33c).
    #[must_use]
    pub fn multikicker(mut self, cost: ManaCost) -> Self {
        self.0.multikicker = Some(Box::new(cost));
        self
    }

    /// Replicate (CR 702.56).
    #[must_use]
    pub fn replicate(mut self, cost: ManaCost) -> Self {
        self.0.replicate = Some(cost);
        self
    }

    /// "Replicate—Pay {E}{E}{E}." (`CardDef::replicate_energy`).
    #[must_use]
    pub fn replicate_energy(mut self, n: u8) -> Self {
        self.0.replicate = Some(ManaCost::default());
        self.0.replicate_energy = n;
        self
    }

    /// Casualty N (CR 702.153).
    #[must_use]
    pub fn casualty(mut self, n: u8) -> Self {
        self.0.casualty = n;
        self
    }

    /// Ripple N (CR 702.60).
    #[must_use]
    pub fn ripple(mut self, n: u8) -> Self {
        self.0.ripple = n;
        self
    }

    /// Teamwork N.
    #[must_use]
    pub fn teamwork(mut self, n: u8) -> Self {
        self.0.teamwork = n;
        self
    }

    /// "you may exile any number of white cards from your hand. This
    /// spell costs {2} less to cast for each card exiled this way."
    #[must_use]
    pub fn hand_exile_less(mut self, filter: ObjFilter, less: u8) -> Self {
        self.0.hand_exile_less = Some(Box::new((filter, less)));
        self
    }

    /// An optional additional cost ("you may collect evidence 6").
    #[must_use]
    pub fn optional_cost(mut self, c: Cost) -> Self {
        self.0.optional_cost = Some(Box::new(c));
        self
    }

    /// "Enchanted creature is goaded" (CR 701.15).
    #[must_use]
    pub fn goads(mut self) -> Self {
        self.0.goads = true;
        self
    }

    /// Overload (CR 702.96).
    #[must_use]
    pub fn overload(mut self, cost: ManaCost) -> Self {
        self.0.overload = Some(Box::new(cost));
        self
    }

    /// Splice onto Arcane (CR 702.47).
    #[must_use]
    pub fn splice(mut self, cost: Cost) -> Self {
        self.0.splice = Some(Box::new(cost));
        self
    }

    /// Splice onto instant or sorcery (CR 702.47a).
    #[must_use]
    pub fn splice_instant_sorcery(mut self, cost: Cost) -> Self {
        self.0.splice = Some(Box::new(cost));
        self.0.splice_instant_sorcery = true;
        self
    }

    /// `CardDef::keywords_if`.
    #[must_use]
    pub fn keywords_if(mut self, keywords: KeywordSet, condition: u16) -> Self {
        self.0.keywords_if = Some((keywords, condition));
        self
    }

    /// "This spell has flash as long as ..." (CR 702.8).
    #[must_use]
    pub fn flash_if(mut self, condition: u16) -> Self {
        self.0.flash_if = Some(condition);
        self
    }

    /// "Cast this spell only ..." (CR 601.3).
    #[must_use]
    pub fn cast_only(mut self, condition: u16) -> Self {
        self.0.cast_only = Some(condition);
        self
    }

    /// An alternative cost of the card's own (CR 118.9).
    #[must_use]
    pub fn alt_cost(mut self, alt: AltCost) -> Self {
        self.0.alt_cost = Some(Box::new(alt));
        self
    }

    /// Offspring (CR 702.175).
    #[must_use]
    pub fn offspring(mut self, cost: ManaCost) -> Self {
        self.0.offspring = Some(Box::new(cost));
        self
    }

    /// Bargain (CR 702.166).
    #[must_use]
    pub fn strive(mut self, cost: ManaCost) -> Self {
        self.0.strive = Some(Box::new(cost));
        self
    }

    #[must_use]
    pub fn aura_stays(mut self) -> Self {
        self.0.aura_stays = true;
        self
    }

    #[must_use]
    pub fn bargain(mut self) -> Self {
        self.0.bargain = true;
        self
    }

    /// The colored part of the spell's own reduction (see
    /// `CardDef::less_colors`).
    #[must_use]
    pub fn less_colors(mut self, n: [u8; 5]) -> Self {
        self.0.less_colors = n;
        self
    }

    /// Its granted craft-material abilities once each turn (see
    /// `CardDef::granted_once`).
    #[must_use]
    pub fn granted_once(mut self) -> Self {
        self.0.granted_once = true;
        self
    }

    /// "This spell costs {3} less to cast if a creature died this turn"
    /// (`CardDef::cond_cost`).
    #[must_use]
    pub fn cond_cost(mut self, delta: i32, cond: u16) -> Self {
        if self.0.cond_cost.is_none() {
            self.0.cond_cost = Some((delta, cond));
        } else {
            self.0.cond_cost2 = Some((delta, cond));
        }
        self
    }

    /// "This spell can't be countered."
    #[must_use]
    pub fn uncounterable(mut self) -> Self {
        self.0.uncounterable = true;
        self
    }

    /// "This spell can't be copied."
    /// "You can't choose an untapped creature as this spell's target as
    /// you cast it." (CR 601.2c).
    #[must_use]
    pub fn cast_target_tapped(mut self) -> Self {
        self.0.cast_target_tapped = true;
        self
    }

    #[must_use]
    pub fn uncopyable(mut self) -> Self {
        self.0.uncopyable = true;
        self
    }

    /// "X can't be greater than the number of players in the game."
    #[must_use]
    pub fn x_max_players(mut self) -> Self {
        self.0.x_max_players = true;
        self
    }

    /// "As this creature transforms into <this face>, ..." (see
    /// `CardDef::as_transforms`).
    #[must_use]
    pub fn as_transforms(mut self, effects: Vec<Effect>) -> Self {
        self.0.as_transforms = Some(Box::new(effects));
        self
    }

    /// "If <condition>, this spell can't be countered [and the damage
    /// can't be prevented]." (see `CardDef::uncounterable_if`).
    #[must_use]
    pub fn uncounterable_if(mut self, cond: u16, unpreventable: bool) -> Self {
        self.0.uncounterable_if = Some((cond, unpreventable));
        self
    }

    /// Targets chosen only if the spell is kicked (see
    /// `CardDef::kicker_targets`).
    #[must_use]
    pub fn kicker_targets(mut self, from: u8) -> Self {
        self.0.kicker_targets = Some(from);
        self
    }

    /// A cost change by the first target (see `CardDef::target_cost`).
    #[must_use]
    pub fn target_cost(mut self, delta: i32, filter: ObjFilter) -> Self {
        self.0.target_cost = Some(Box::new((delta, filter)));
        self
    }

    /// The colored part of a target cost reduction (see
    /// `CardDef::target_cost_colors`).
    #[must_use]
    pub fn target_cost_colors(mut self, colors: crate::mana::ColorSet) -> Self {
        self.0.target_cost_colors = colors;
        self
    }

    /// Madness (CR 702.35).
    #[must_use]
    pub fn madness(mut self, cost: ManaCost) -> Self {
        self.0.madness = Some(Box::new(cost));
        self
    }

    /// Miracle (CR 702.94).
    #[must_use]
    pub fn miracle(mut self, cost: ManaCost) -> Self {
        self.0.miracle = Some(Box::new(cost));
        self
    }

    /// Foretell (CR 702.143).
    #[must_use]
    pub fn foretell(mut self, cost: ManaCost) -> Self {
        self.0.foretell = Some(Box::new(cost));
        self
    }

    /// Plot (CR 702.170).
    #[must_use]
    pub fn plot(mut self, cost: ManaCost) -> Self {
        self.0.plot = Some(Box::new(cost));
        self
    }

    /// Modular N's entering counters (CR 702.43).
    #[must_use]
    pub fn modular(mut self, n: u32) -> Self {
        self.0.modular = n;
        self
    }

    /// Gift (CR 702.174): the gift's effects.
    #[must_use]
    pub fn gift(mut self, effects: Vec<Effect>) -> Self {
        self.0.gift = Some(Box::new(effects));
        self
    }

    /// Spree (CR 702.172): each mode's additional cost.
    #[must_use]
    pub fn spree(mut self, costs: Vec<ManaCost>) -> Self {
        self.0.spree = costs;
        self
    }

    /// Tiered (CR 702.183): each mode's additional cost.
    #[must_use]
    pub fn tiered(mut self, costs: Vec<ManaCost>) -> Self {
        self.0.tiered = costs;
        self
    }

    /// "Equip abilities you activate that target this creature cost {N}
    /// less to activate."
    #[must_use]
    pub fn equip_discount(mut self, n: u8) -> Self {
        self.0.equip_discount = n;
        self
    }

    /// "Activated abilities of Equipment you control that target this
    /// creature cost {N} less to activate."
    #[must_use]
    pub fn equipment_discount(mut self, n: u8) -> Self {
        self.0.equip_discount = n;
        self.0.equipment_discount = true;
        self
    }

    /// Graft N's entering counters (CR 702.58a).
    #[must_use]
    pub fn graft(mut self, n: u32) -> Self {
        self.0.graft = n;
        self
    }

    /// Vanishing N's entering time counters (CR 702.63a).
    #[must_use]
    pub fn vanishing(mut self, n: u32) -> Self {
        self.0.vanishing = n;
        self
    }

    /// Fading N's entering fade counters (CR 702.32a).
    #[must_use]
    pub fn fading(mut self, n: u32) -> Self {
        self.0.fading = n;
        self
    }

    /// Entwine (CR 702.42).
    #[must_use]
    pub fn entwine(mut self, cost: ManaCost) -> Self {
        self.0.entwine = Some(Box::new(cost));
        self
    }

    /// An entwine or escalate cost that isn't mana alone
    /// (`CardDef::mode_cost`).
    #[must_use]
    pub fn mode_cost(mut self, cost: ModeCost) -> Self {
        self.0.mode_cost = Some(Box::new(cost));
        self
    }

    /// "Choose one. If ..., choose both instead." (`CardDef::modes_if`).
    #[must_use]
    pub fn modes_if(mut self, m: ModesIf) -> Self {
        self.0.modes_if = Some(m);
        self
    }

    /// Escalate (CR 702.120a) on a "choose one or more" spell.
    #[must_use]
    pub fn escalate(mut self, cost: ManaCost) -> Self {
        self.0.escalate = Some(Box::new(cost));
        self
    }

    /// Mayhem: cast from the graveyard for `cost` the turn it was
    /// discarded.
    #[must_use]
    pub fn mayhem(mut self, cost: ManaCost) -> Self {
        self.0.mayhem = Some(Box::new(cost));
        self
    }

    /// Escape (CR 702.138).
    #[must_use]
    pub fn escape(mut self, cost: ManaCost, exile: u32) -> Self {
        self.0.escape = Some(Box::new((cost, exile)));
        self
    }

    /// Suspend N—cost (CR 702.62).
    #[must_use]
    pub fn suspend(mut self, n: u32, cost: ManaCost) -> Self {
        self.0.suspend = Some(Box::new((n, cost)));
        self
    }

    /// Buyback (CR 702.27).
    #[must_use]
    pub fn buyback(mut self, cost: ManaCost) -> Self {
        self.0.buyback = Some(Box::new(cost));
        self
    }

    /// "Buyback—Sacrifice a land." (CR 702.27a).
    #[must_use]
    pub fn buyback_sacrifice(mut self, filter: ObjFilter) -> Self {
        self.0.buyback = Some(Box::default());
        self.0.buyback_sacrifice = Some(Box::new(filter));
        self
    }

    /// "Buyback—Discard two cards." (`CardDef::buyback_discard`).
    #[must_use]
    pub fn buyback_discard(mut self, n: u8) -> Self {
        self.0.buyback = Some(Box::default());
        self.0.buyback_discard = n;
        self
    }

    /// "This spell costs {1} less to cast for each ..." (affinity).
    /// "... if you pay {1} more to cast it for each other creature card in
    /// your graveyard" (Risen Executioner).
    #[must_use]
    pub fn grave_more(mut self, per: u32, times: Num) -> Self {
        self.0.grave_more = Some((per, times));
        self
    }

    #[must_use]
    pub fn self_cost(mut self, c: SelfCost) -> Self {
        self.0.self_cost = Some(c);
        self
    }

    /// Flashback (CR 702.34).
    #[must_use]
    pub fn flashback(mut self, cost: Cost) -> Self {
        self.0.flashback = Some(Box::new(cost));
        self
    }

    /// "If this card is in a graveyard, effects from spells named X count
    /// it as a card named X."
    #[must_use]
    pub fn graveyard_alias(mut self, name: String) -> Self {
        self.0.graveyard_alias = Some(name);
        self
    }

    /// "You may cast this card from your graveyard ..." (CR 601.3): for
    /// `cost` (the mana cost and other parts unless `alt_mana`), not
    /// exiled as it leaves the stack.
    #[must_use]
    pub fn graveyard_cast(mut self, cost: Cost, how: GraveyardCast) -> Self {
        self.0.flashback = Some(Box::new(cost));
        self.0.retrace = !how.exile;
        self.0.graveyard_cast = Some(Box::new(how));
        self
    }

    /// "You may cast this card from exile." (CR 601.3).
    #[must_use]
    pub fn exile_cast(mut self) -> Self {
        self.0.exile_cast = true;
        self
    }

    /// Beam me up (Star Trek): "You may cast this card from your graveyard
    /// for [cost] if you also return a creature you control to its owner's
    /// hand. Then exile this spell." Flashback's casting and exile.
    #[must_use]
    pub fn beam_me_up(mut self, mana: ManaCost) -> Self {
        self.0.flashback = Some(Box::new(Cost {
            mana,
            ..beam_me_up_cost()
        }));
        self.0.beam_me_up = true;
        self
    }

    /// Retrace (CR 702.81a): cast from the graveyard for its mana cost and
    /// a land card discarded; it isn't exiled.
    #[must_use]
    pub fn retrace(mut self, land: ObjFilter) -> Self {
        let mana = self.0.mana_cost.clone();
        self.0.flashback = Some(Box::new(Cost {
            mana,
            discard: 1,
            discard_filter: Some(land),
            ..Cost::default()
        }));
        self.0.retrace = true;
        self
    }

    #[must_use]
    pub fn ability(mut self, a: AbilityDef) -> Self {
        self.0.abilities.push(a);
        self
    }

    #[must_use]
    pub fn text(mut self, t: &str) -> Self {
        self.0.oracle_text = t.to_string();
        self
    }

    pub fn build(self) -> CardDef {
        self.0
    }
}

/// A small pool for this crate's own tests: basic lands, a few vanilla and
/// keyword creatures, and two spells. The real corpus is the DSL card files
/// compiled by `antikythera_dsl::builtin_pool`.
#[cfg(test)]
pub(crate) fn test_pool() -> CardPool {
    use CardType::{Creature, Instant, Land};
    let mut pool = CardPool::new();
    for c in Color::ALL {
        pool.add(
            Builder::new(c.basic_land_type(), "")
                .supertypes([Supertype::Basic])
                .types([Land])
                .subtypes(&[c.basic_land_type()])
                .build(),
        );
    }
    let creature = |name: &str, cost: &str, sub: &[&str], p: i32, t: i32, kw: &[Keyword]| {
        Builder::new(name, cost)
            .types([Creature])
            .subtypes(sub)
            .pt(p, t)
            .keywords(kw.iter().copied())
            .build()
    };
    pool.add(creature("Grizzly Bears", "{1}{G}", &["Bear"], 2, 2, &[]));
    pool.add(creature(
        "Raging Goblin",
        "{R}",
        &["Goblin", "Berserker"],
        1,
        1,
        &[Keyword::Haste],
    ));
    pool.add(creature(
        "Vampire Nighthawk",
        "{1}{B}{B}",
        &["Vampire", "Shaman"],
        2,
        3,
        &[Keyword::Flying, Keyword::Deathtouch, Keyword::Lifelink],
    ));
    pool.add(
        Builder::new("Lightning Bolt", "{R}")
            .types([Instant])
            .ability(AbilityDef::Spell {
                targets: vec![TargetSpec::Any],
                effects: vec![Effect::DealDamage {
                    amount: Num::N(3),
                    to: Recipient::Target(0),
                }],
            })
            .text("Lightning Bolt deals 3 damage to any target.")
            .build(),
    );
    pool.add(
        Builder::new("Giant Growth", "{G}")
            .types([Instant])
            .ability(AbilityDef::Spell {
                targets: vec![TargetSpec::Creature],
                effects: vec![Effect::Pump {
                    power: 3,
                    toughness: 3,
                    to: Recipient::Target(0),
                }],
            })
            .text("Target creature gets +3/+3 until end of turn.")
            .build(),
    );
    pool
}

#[cfg(test)]
mod tests {
    use super::*;

    /// More than eight abilities spill to an interned list and read back
    /// whole, in order; equal lists compare equal however built.
    #[test]
    fn ability_set_spills_past_eight() {
        let ids: Vec<AbilityId> = (0..13).map(AbilityId).collect();
        for n in [0, 1, 7, 8, 9, 12, 13] {
            let s = AbilitySet::from_slice(&ids[..n]);
            assert_eq!(s.len(), n);
            assert_eq!(s.to_vec(), ids[..n].to_vec());
            assert_eq!(s.is_empty(), n == 0);
            let mut t = AbilitySet::new();
            for i in &ids[..n] {
                t.push(*i);
            }
            assert_eq!(s, t);
            assert!(ids[..n].iter().all(|i| s.contains(i)));
            assert!(!s.contains(&AbilityId(99)));
        }
        let mut s = AbilitySet::from_slice(&ids);
        s.retain(|a| a.0 % 2 == 0);
        assert_eq!(
            s.to_vec(),
            ids.iter()
                .copied()
                .filter(|a| a.0 % 2 == 0)
                .collect::<Vec<_>>()
        );
        assert_eq!(s, AbilitySet::from_slice(&s.to_vec()));
    }

    #[test]
    fn keyword_set_iterates_in_all_order() {
        // Sets of one, of each pair, and of everything: `iter` yields what
        // filtering `Keyword::ALL` by `contains` does, in that order.
        let check = |s: KeywordSet| {
            let want: Vec<Keyword> = Keyword::ALL
                .into_iter()
                .filter(|k| s.contains(*k))
                .collect();
            assert_eq!(s.iter().collect::<Vec<_>>(), want);
        };
        check(KeywordSet::NONE);
        check(KeywordSet::of(Keyword::ALL));
        for a in Keyword::ALL {
            for b in Keyword::ALL {
                check(KeywordSet::of([a, b]));
            }
        }
    }

    #[test]
    fn triggered_keywords_are_those_with_an_ability() {
        // Trigger detection walks a watcher's keywords only when they meet
        // `KeywordSet::TRIGGERED`.
        let pool = test_pool();
        for k in Keyword::ALL {
            assert_eq!(
                pool.keyword_trigger(k).is_some(),
                KeywordSet::TRIGGERED.contains(k),
                "{k:?}"
            );
        }
    }

    #[test]
    fn pool_lookup_and_characteristics() {
        let pool = test_pool();
        let bears = pool.get(pool.lookup("Grizzly Bears").unwrap());
        assert!(bears.is_creature());
        assert_eq!((bears.power, bears.toughness), (Some(2), Some(2)));
        assert_eq!(bears.colors(), ColorSet::of([Color::Green]));
        assert_eq!(bears.mana_cost.mana_value(), 2);

        let forest = pool.get(pool.lookup("Forest").unwrap());
        assert!(forest.is_land());
        assert!(forest.supertypes.contains(Supertype::Basic));
        assert!(forest.colors().is_colorless());

        let nighthawk = pool.get(pool.lookup("Vampire Nighthawk").unwrap());
        assert!(nighthawk.keywords.contains(Keyword::Deathtouch));
        assert!(nighthawk.keywords.contains(Keyword::Lifelink));
        assert!(!nighthawk.keywords.contains(Keyword::Haste));

        let bolt = pool.get(pool.lookup("Lightning Bolt").unwrap());
        let (targets, effects) = bolt.spell_ability().unwrap();
        assert_eq!(targets, &[TargetSpec::Any]);
        assert_eq!(effects.len(), 1);
        assert!(pool.lookup("Black Lotus").is_none());
    }

    #[test]
    fn type_sets() {
        let t = TypeSet::of([CardType::Creature, CardType::Artifact]);
        assert!(t.contains(CardType::Creature));
        assert!(!t.contains(CardType::Land));
        assert!(t.is_permanent_type());
        assert!(!TypeSet::of([CardType::Instant]).is_permanent_type());
        assert_eq!(format!("{t:?}"), "Artifact Creature");
    }
}
