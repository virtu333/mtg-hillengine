//! The card DSL's syntax tree. It mirrors `antikythera_core::card` closely but keeps
//! names where the engine keeps interned ids (subtypes, tokens, emblems),
//! keeps the author's order and sentence structure for the Oracle-text
//! printer, and knows nothing about a card pool.

use antikythera_core::card::{
    CardType, Condition, CounterKind, Keyword, Num, PtValue, Relation, Replacement as Outcome,
    RuleKind, Supertype, TargetSpec, Who,
};
pub use antikythera_core::card::{CounteredTo, LibraryPlace};

/// One choice of `Ability::BecomesChoice`: "a 1/6 Wall artifact creature
/// with defender".
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct ChoiceForm {
    pub power: i32,
    pub toughness: i32,
    pub subtypes: Vec<String>,
    pub types: Vec<antikythera_core::card::CardType>,
    pub keywords: Vec<antikythera_core::card::Keyword>,
}

/// What a permission to play or cast a card adds (`antikythera_core::card::CastRider`),
/// with its wording: `any type` (", and mana of any type can be spent to
/// cast that spell"), `any type it` ("... to cast it"), `spend any color`
/// (", and you may spend mana as though it were mana of any color to cast
/// that spell"), `spend any type this way` (". If you cast a spell this
/// way, you may spend mana as though it were mana of any type to cast
/// it"), `costs {2} more` (". A spell cast this way costs {2} more to
/// cast"; `costs {2} more opponent`: "A spell cast by an opponent this way
/// ...", only for an owner who is an opponent).
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // each is one printed rider
pub struct Rider {
    pub spend: antikythera_core::card::SpendAs,
    pub wording: SpendWording,
    pub more: u8,
    pub more_opponents: bool,
    /// `exile instead`: ". If that spell would be put into a graveyard,
    /// exile it instead".
    pub exile: bool,
    /// `exile instead your`: "... into your graveyard ..." (Vohar,
    /// Vodalian Desecrator); `exile instead this way`: "If a spell cast
    /// this way would be put into your graveyard, exile it instead."
    /// (Radiant Scrollwielder). Wording only: 0, 1, 2.
    pub exile_words: u8,
    /// `pay life`: ". If you cast a spell this way, pay life equal to its
    /// mana value rather than pay its mana cost".
    pub life: bool,
    /// `costs {1} more each`: ". Each spell cast this way costs {1} more
    /// to cast" (wording only).
    pub each: bool,
    /// `lands tapped`: ". Each land played this way enters tapped".
    pub land_tapped: bool,
    /// `waterbend`: " by waterbending {X} rather than paying its mana
    /// cost, where X is its mana value" (`CastRider::waterbend`).
    pub waterbend: bool,
    /// `during your turn`: " during your turn" (`CastRider::your_turn`).
    pub your_turn: bool,
    /// `free equipment`: ". You may cast Equipment spells this way without
    /// paying their mana costs" (`CastRider::free_equipment`).
    pub free_equipment: bool,
}

/// How a `Rider` words its spending.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum SpendWording {
    /// "mana of any type can be spent to cast that spell" (or "them").
    #[default]
    CanBeSpent,
    /// "... can be spent to cast it".
    CanBeSpentIt,
    /// "you may spend mana as though it were mana of any color to cast
    /// that spell".
    AsThough,
    /// `spend any color bare`: " and you may spend mana as though it were
    /// mana of any color to cast that spell" (no comma, Daxos of Meletis).
    AsThoughBare,
    /// `spend any color it`: "..., and you may spend mana as though it
    /// were mana of any color to cast it" (You Find Some Prisoners).
    AsThoughIt,
    /// "If you cast a spell this way, you may spend mana as though it
    /// were mana of any type to cast it."
    ThisWay,
    /// `any type bare`: " and mana of any type can be spent to cast that
    /// spell" (no comma, Black Widow, Super Spy).
    Bare,
    /// `any type those spells`: ", and mana of any type can be spent to
    /// cast those spells".
    ThoseSpells,
    /// `any type spells this way`: ". Mana of any type can be spent to
    /// cast spells this way."
    SpellsThisWay,
    /// `any type a spell this way`: ". Mana of any type can be spent to
    /// cast a spell this way."
    ASpellThisWay,
    /// `any type if this way`: ". If you cast a spell this way, mana of
    /// any type can be spent to cast it." (Bloodsoaked Insight).
    IfThisWay,
}

/// How `Effect::IfTarget` words its check.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // each is one printed wording
pub struct TargetCheck {
    pub tense: TargetTense,
    /// `also` after the comma: "it also gains lifelink".
    pub also: bool,
    /// Written after the sentence: `put 1 +1/+1 counter on target creature
    /// you control if target 1 is legendary` ("... if it's legendary").
    pub after: bool,
    /// `... then destroy the chosen target 1 if target 1 last is ...`:
    /// with `after`, the check covers only the sentence's last clause
    /// ("Mill two cards, then destroy the chosen permanent if its mana
    /// value is ...", Quag Feast).
    pub last: bool,
    /// `if target 1 isnt creature` ("If it isn't a creature") and `if
    /// target 1 is not creature` ("If it's not a creature"): the check is
    /// the filter with those types negated (`noncreature`). Wording only.
    pub not: Option<NotWording>,
    /// `if target 1 wasnt attacking` ("If it wasn't attacking"), `if that
    /// target 1 wasnt damaged` ("If that creature wasn't dealt damage this
    /// turn"): the sentence happens if the target doesn't match.
    pub negated: bool,
    /// `if that land is Mountain` about the triggering object
    /// (`IT_TRIGGER`): the noun printed after "that".
    pub noun: Option<&'static str>,
    /// `if the creature had with power 4 or greater` about the triggering
    /// object: "the" before the noun in place of "that" ("If the creature
    /// had power 4 or greater, ...", Anax). Wording only.
    pub the: bool,
    /// `if it was Soldier` after a target: "If it was a Soldier" (Zephyr
    /// Sentinel) for `if target 1 was`'s "If that creature was". Wording
    /// only; the check is `Was` on the last object target.
    pub it: bool,
    /// `... if target 1 is artifact creature card`: "if it's an artifact
    /// creature card" (Brilliance Unleashed, a card in a graveyard).
    /// Wording only.
    pub card: bool,
    /// `if target attacking creature token is of chosen type, ...`: the
    /// check declares its target ("If target attacking creature token is
    /// the chosen type, ...", A Killer Among Us).
    pub declared: bool,
    /// `if it is Saga spell, ...`: "If it's a Saga spell, ..." (Dathon,
    /// His Heart Open: the triggering spell). Wording only.
    pub spell: bool,
}

/// `Effect::IfTarget`'s index for a check of the triggering object, not a
/// target: `if it is Spider, ...` ("If it's a Spider, ..."), `if that land
/// is Mountain, ...`, `draw 1 card if it was attacking`.
pub const IT_TRIGGER: usize = usize::MAX;

/// How a negated target check prints its "not".
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum NotWording {
    /// `isnt`: "isn't".
    Isnt,
    /// `is not`: "'s not".
    IsNot,
}

#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum TargetTense {
    /// `if target 1 was`: "If that creature was ...".
    #[default]
    Was,
    /// `if target 1 is`: "If it's ...".
    Is,
    /// `if that target 1 is`: "If that creature is ...".
    ThatIs,
    /// `if that target 1 was with mana value 2 or less`: "If that spell's
    /// mana value was 2 or less", as it last existed, like `Was`.
    ThatWas,
    /// `if target 1 had with mana value 3 or less`: "If it had mana value 3
    /// or less", as it last existed, like `Was`.
    Had,
    /// `if that target 1 had with mana value 3 or less`: "If that
    /// permanent had mana value 3 or less" (Serum Snare), as `Had`.
    ThatHad,
    /// `if the full target 1 is that entered this turn`: "If the creature
    /// you control entered this turn", as it is now, like `Is`.
    TheFullIs,
}

/// How `Effect::DiscardChosen` words what happens to the chosen card
/// (wording only).
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum HandWords {
    #[default]
    Plain,
    /// `exiling ... split they exile`: "That player exiles that card."
    TheyExile,
    /// `discarding ... joined`: "..., you choose ... from it, then that
    /// player discards that card." (one sentence).
    Joined,
    /// `reveals hand battlefield may creature card`: "You may put a
    /// creature card from it onto the battlefield under your control."
    /// (Treacherous Urge; not wording only: the card enters).
    Battlefield,
    /// `look at hand of target player topping 2 card`: "Look at target
    /// player's hand and choose two cards from it. Put them on top of that
    /// player's library in any order." (Agonizing Memories; two cards
    /// chosen, not wording only).
    TopTwo,
    /// `target player reveals hand discarding 2 card joined`: "... reveals
    /// their hand, you choose two cards from it, then that player discards
    /// those cards." (Gruesome Discovery; two cards chosen, not wording
    /// only).
    JoinedTwo,
}

/// How `Effect::IfYouDont` words what didn't happen.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum DontWords {
    /// `if you dont, ...`: "If you don't, ...".
    #[default]
    Plain,
    /// `if you dont draw this way, ...`: "If you don't draw a card this
    /// way, ..." (Trade Route Envoy).
    Draw,
    /// `if you dont put into hand this way, ...`: "If you don't put a card
    /// into your hand this way, ..." (Courier of Comestibles).
    PutHand,
    /// `if you didnt put into hand this way, ...`: "If you didn't put a
    /// card into your hand this way, ..." (Contagious Vorrac).
    DidntPutHand,
    /// `if you cant sacrifice creature, ...`: "If you can't sacrifice a
    /// creature, ..." (Xathrid Demon), `if you cant, ...` in meaning.
    CantSacrificeCreature,
    /// `if the player doesnt, ...` after another player's "may": "If the
    /// player doesn't, ..." (Smothering Tithe), `if they dont, ...` in
    /// meaning.
    ThePlayer,
    /// `if that player doesnt, ...`: "If that player doesn't, ..." (Risk
    /// Factor), `if they dont, ...` in meaning.
    ThatPlayer,
}

/// How `Effect::PutCard` names the cards it moves.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum CardWords {
    /// `it`: "it".
    It,
    /// `that card`: "that card".
    ThatCard,
    /// `all revealed`: "all cards revealed this way".
    AllRevealed,
    /// `those revealed`: "those cards".
    Those,
    /// `the revealed`: "the revealed cards".
    TheRevealed,
    /// `the rest`: "the rest" (Part in Friendship's "Put the rest on the
    /// bottom of your library in a random order."), the same cards.
    TheRest,
    /// `all other revealed`: "all other cards revealed this way".
    OtherRevealed,
    /// `all noncreature revealed`: "all noncreature cards revealed this
    /// way" after a reveal until a creature card (Telemin Performance):
    /// the same cards as `all other revealed`.
    NoncreatureRevealed,
    /// `the nonland card`: "the nonland card" (Explosive Revelation), the
    /// card revealed until; as `that card`.
    TheNonland,
    /// `the creature card`: "the creature card" (Telemin Performance), as
    /// `that card`.
    TheCreature,
    /// `the revealed card`: "the revealed card" (Lost in the Woods), the
    /// one card revealed; as `that card`.
    TheRevealedCard,
    /// `put exiled card into hand unless cast`: "Put the exiled card into
    /// your hand if it wasn't cast this way."
    ExiledUnlessCast,
    /// `put exiled card into hand if not cast`: "If you don't, put that
    /// card into your hand." (Discover the Impossible), the same.
    ExiledIfNotCast,
    /// `put exiled card into hand otherwise`: "Otherwise, put it into
    /// your hand." (Bre of Clan Stoutarm), the same.
    ExiledOtherwise,
    /// `put exiled card into hand if not cast this way`: "If you don't
    /// cast that card this way, put it into your hand." (Solstice
    /// Revelations), the same.
    ExiledIfNotCastThisWay,
    /// `put rest of exiled cards into hand`: "put the rest of the exiled
    /// cards into your hand" (Portent of Calamity): the cards the
    /// resolution exiled, still there, but those chosen to be cast.
    RestOfExiled,
    /// `put exiled cards not cast this way on bottom of library random`:
    /// "Put the exiled cards not cast this way on the bottom of your
    /// library in a random order." (Collected Conjuring): the same cards.
    NotCastThisWay,
    /// `all revealed not cast this way`: "all revealed cards not cast this
    /// way" (Treasure Keeper): the revealed cards still in the library,
    /// as `all revealed` (a card cast has left it).
    RevealedNotCast,
}

/// How `Effect::CastFree`'s "exile it instead" is worded (wording only).
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum CastExileWords {
    /// `exile instead`: "If that spell would be put into your graveyard,
    /// exile it instead."
    #[default]
    Your,
    /// `exile instead a`: "If that spell would be put into a graveyard,
    /// exile it instead."
    A,
    /// `exile instead this way`: "If a spell cast this way would be put
    /// into a graveyard, exile it instead." (Jetsam).
    ThisWay,
}

/// How `Effect::CastAmong` names the cards it may cast.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum AmongWords {
    /// `it`: "it" (the resolution's card).
    It,
    /// `that card`: "that card".
    ThatCard,
    /// `exiled card`: "the exiled card".
    ExiledCard,
    /// `discarded card`: "the discarded card" (the card the resolution
    /// discarded, in the graveyard).
    DiscardedCard,
    /// `from among them`: "from among them" (the cards exiled).
    Them,
    /// `cast free all instant or sorcery spell from among them`: "You may
    /// cast instant and sorcery spells ... from among them" (Epic
    /// Experiment): `Them` without "any number of". Wording only.
    ThemAll,
    /// `from among those cards`: "from among those cards".
    Those,
    /// `from among exiled cards`: "from among the exiled cards".
    TheExiled,
    /// `from among cards exiled this way`: "from among cards exiled this
    /// way" (Hellcarver Demon).
    ThisWay,
    /// `a spell from among exiled cards`: "a spell from among the exiled
    /// cards" (Portent of Calamity): one of the cards exiled.
    AExiled,
    /// `card from your graveyard`: "Cast any number of red instant and/or
    /// sorcery cards from your graveyard without paying their mana
    /// costs." (Chandra Ablaze): the controller's graveyard cards.
    YourGraveyard,
}

impl AmongWords {
    /// Whether these words name the cards exiled, not the one card.
    pub const fn many(self) -> bool {
        matches!(
            self,
            Self::Them
                | Self::ThemAll
                | Self::Those
                | Self::TheExiled
                | Self::ThisWay
                | Self::AExiled
                | Self::YourGraveyard
        )
    }
}

/// How a library placement is worded (`Effect::PutInLibrary`).
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum LibraryWording {
    /// `put ...`: "Put target creature on top of its owner's library",
    /// "Shuffle enchanted creature into its owner's library".
    Put,
    /// `owner puts ...`: "Target creature's owner puts it ...".
    Owner,
    /// `owner of ... puts it ...`: "The owner of target nonland permanent
    /// puts it ...".
    OwnerOf,
    /// `owners of those targets shuffle them into library`: "The owners of
    /// those cards shuffle them into their libraries." (Those Old
    /// Scientists, after "Choose up to two target cards in graveyards.").
    Owners,
    /// `target player shuffles up to 3 target card from their graveyard
    /// into library`: "Target player shuffles up to three target cards
    /// from their graveyard into their library" (the player names the
    /// cards' owner; wording only).
    By(Recipient),
    /// `shuffle this and target creature into library topped`: "Put this
    /// creature and target creature on top of their owners' libraries,
    /// then those players shuffle their libraries." (Void Stalker; the
    /// same as shuffling them in, wording only).
    Topped,
    /// `put this and each <filter> on top of library then those players
    /// shuffle`: "Put this creature and each creature it's blocking on top
    /// of their owners' libraries, then those players shuffle." (Gomazoa,
    /// Vortex Elemental): each shuffled into its owner's library (the
    /// place is `Shuffle`; what is `SourceAnd`).
    TopThenShuffle,
}
use antikythera_core::mana::{Color, Mana, ManaCost};
use antikythera_core::turn::Step;

/// What a definition is.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum Kind {
    Card,
    /// A token definition (CR 111): created by effects, never in a deck.
    Token,
    /// An emblem definition (CR 114).
    Emblem,
}

/// What restricted mana may be spent on (CR 106.6); see
/// `antikythera_core::card::ManaRestriction`.
#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::struct_excessive_bools)] // independent permissions and wordings
pub struct ManaRestriction {
    pub spells: Option<Filter>,
    pub abilities: bool,
    /// `activate of artifact`: "activate an ability of an artifact
    /// source".
    pub ability_source: Option<Filter>,
    /// `only to foretell or cast ...`: "foretell a card from your hand".
    pub foretell: bool,
    /// `only to pay disturb or cast ...`: "pay a disturb cost".
    pub disturb: bool,
    pub wording: antikythera_core::card::SpendWording,
    /// `spells`, `abilities`: the plural wording; `joined and`.
    pub plural: antikythera_core::card::SpendPlural,
    /// `of artifact bare`: "abilities of artifacts", without "sources".
    pub bare: bool,
    /// `plus unlock`, `plus face up`, `from exile`, `uncounterable`, ...:
    /// see `antikythera_core::card::SpendWays`.
    pub ways: antikythera_core::card::SpendWays,
    /// `or x spells`: "or spells with {X} in their mana costs".
    pub x_spells: Option<Box<Filter>>,
}

/// The pronoun a character's text uses for it after its name: `pronoun
/// he` ("He fights up to one target creature", "shuffles him into their
/// library"), `pronoun she`. Wording only.
#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub enum Pronoun {
    He,
    She,
    /// `pronoun they`: a plural name ("Whenever Bebop & Rocksteady
    /// attack or block").
    They,
}

/// One definition: a `card`, `token`, or `emblem` block.
#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::struct_excessive_bools)] // each is one printed wording
pub struct Card {
    pub kind: Kind,
    pub name: String,
    /// A token's in-game name when its block name is a key that tells
    /// apart tokens of the same name (`token "1/1 white Soldier creature"
    /// { name "Soldier" ... }`).
    pub display_name: Option<String>,
    /// Scryfall `oracle_id` the card was authored against.
    pub oracle_id: Option<String>,
    pub cost: ManaCost,
    pub color_indicator: Option<Vec<Color>>,
    pub supertypes: Vec<Supertype>,
    pub types: Vec<CardType>,
    pub subtypes: Vec<String>,
    pub pt: Option<(i32, i32)>,
    pub loyalty: Option<u32>,
    /// A battle's printed defense (CR 310.4a): `defense 5`.
    pub defense: Option<u32>,
    /// In the order written, which is the order printed.
    pub keywords: Vec<Keyword>,
    /// "As an additional cost to cast this spell, ..." (CR 601.2b).
    pub additional: Option<Cost>,
    /// `additional cost or {3}`: the other of two additional costs, after
    /// "or" ("sacrifice a creature or pay {3}").
    pub additional_or: Option<Cost>,
    /// `additional cost may collect evidence 6`: "As an additional cost to
    /// cast this spell, you may collect evidence 6." (CR 601.2b).
    pub optional_cost: Option<Cost>,
    /// `additional cost may exile any number white cards from hand less
    /// {2} each`: "As an additional cost to cast this spell, you may exile
    /// any number of white cards from your hand. This spell costs {2} less
    /// to cast for each card exiled this way." (the Kamigawa Marches).
    pub hand_exile_less: Option<(Filter, u8)>,
    /// `alternative cost sacrifice Mountain`: "You may sacrifice a
    /// Mountain rather than pay this spell's mana cost." (CR 118.9).
    pub alt_cost: Option<AltCost>,
    /// `flash as long as you control Merfolk`: "This spell has flash as
    /// long as you control a Merfolk." (CR 702.8).
    pub flash_if: Option<StaticCond>,
    /// `flash if you control Human`: the same, printed "You may cast this
    /// spell as though it had flash if you control a Human."
    /// `flash named as long as you control Desert`: "Colossal Rattlewurm
    /// has flash as long as you control a Desert." (the card's name, not
    /// "This spell"); wording only. With `flash_if_may` (`flash first if
    /// ...`): the condition first, "If ..., you may cast this spell as
    /// though it had flash." (Serpent of the Pass).
    pub flash_if_named: bool,
    pub flash_if_may: bool,
    /// `flash first as long as <condition>`: "As long as you control a
    /// green or blue permanent, you may cast this spell as though it had
    /// flash." (Hungering Yeti); with `flash_if_may` and `flash_if_named`,
    /// wording only.
    pub flash_if_long: bool,
    /// `label "Spell mastery" flash first if ...`: the ability word before
    /// the flash permission ("Spell mastery — If there are two or more
    /// instant and/or sorcery cards in your graveyard, you may cast this
    /// spell as though it had flash.", Swift Reckoning; wording only).
    pub flash_label: Option<String>,
    /// `spell has split second if kicked`: "If this spell was kicked, it
    /// has split second." (Molten Disaster); `spell has cascade as long as
    /// <condition>`: "This spell has cascade as long as ..." (Bloodbraid
    /// Marauder). Judged once, as the spell becomes cast
    /// (`CardDef::keywords_if`); the wording follows the condition.
    pub keywords_if: Option<(Vec<Keyword>, StaticCond)>,
    /// `label "Delirium" spell has ...`: the ability word before it.
    pub keywords_if_label: Option<String>,
    /// `label "From the Future" cast only not early turn`: the ability
    /// word before the casting restriction ("From the Future — You can't
    /// cast Spider-Man 2099 during ...", wording only).
    pub cast_only_label: Option<String>,
    /// `flash with cleanup sacrifice`: "You may cast this spell as though
    /// it had flash. If you cast it any time a sorcery couldn't have been
    /// cast, the controller of the permanent it becomes sacrifices it at
    /// the beginning of the next cleanup step."
    pub flash_cleanup: bool,
    /// `discarded by opponent enters`: "If a spell or ability an opponent
    /// controls causes you to discard this card, put it onto the
    /// battlefield instead of putting it into your graveyard."
    pub opponent_discard_enters: bool,
    /// `discarded by opponent enters with 2 +1/+1 counters` (Dodecapod).
    pub opponent_discard_counters: u8,
    /// `pronoun he`: how the text refers to the card after naming it.
    pub pronoun: Option<Pronoun>,
    /// `noun permanent`: the noun the card's text calls itself by ("When
    /// this permanent becomes the target ...", a bestow creature, Crystalline
    /// Nautilus; `render::self_noun`). Wording only.
    pub self_noun: Option<String>,
    /// `short_name "Ajani"`: the name a legendary card's text uses for
    /// itself when it isn't the part before a comma ("put a loyalty
    /// counter on Ajani" on Ajani Resolute; CR 201.5).
    pub short_name: Option<String>,
    /// Derived as a spell is parsed: how many of its targets come before
    /// those an "if kicked" sentence declares (Orim's Thunder's "target
    /// creature" is chosen only if the spell is kicked, CR 601.2c).
    pub unkicked_targets: Option<usize>,
    /// Derived likewise: how many targets come before those an "if kicked,
    /// instead ..." sentence declares, which a kicked spell has in their
    /// place (Divine Resilience, CR 601.2c).
    pub kicked_drops: Option<usize>,
    /// `cast only during combat`, `cast only if you control creature`:
    /// "Cast this spell only during combat." (CR 601.3).
    pub cast_only: Option<StaticCond>,
    /// `cast only unless threshold`: "Threshold — You can't cast this
    /// spell unless there are seven or more cards in your graveyard."
    /// (Proft, Sinister Mastermind); wording only.
    pub cast_only_cant: bool,
    /// `kicker {R}` (CR 702.33).
    pub kicker: Option<ManaCost>,
    /// `kicker {R} and {W}`: "Kicker {R} and/or {W}" (CR 702.33f), the
    /// second.
    pub kicker2: Option<ManaCost>,
    /// `kicker sacrifice 2 land`: "Kicker—Sacrifice two lands." (CR
    /// 702.33a), a kicker cost other than mana.
    pub kicker_cost: Option<Cost>,
    /// The spell's targets from this index on are declared in its `if
    /// kicked, ...` and chosen only if it is kicked (CR 601.2c); set by
    /// the parser, never written.
    pub kicker_targets: Option<u8>,
    /// `flashback {4}{R}` or `flashback {1}{U}, pay 3 life` (CR 702.34).
    pub flashback: Option<Cost>,
    /// `cast from graveyard ...`: "You may cast this card from your
    /// graveyard ..." (CR 601.3).
    pub graveyard_cast: Option<GraveyardCast>,
    /// `cast from exile`: "You may cast this card from exile." (Khan,
    /// Vengeful Heart; CR 601.3).
    pub exile_cast: bool,
    /// `cast from exile first`: the sentence printed before the other
    /// abilities (Eternal Scourge); wording only.
    pub exile_cast_first: bool,
    /// `counts as named "Flame Burst" in graveyard`: "If this card is in a
    /// graveyard, effects from spells named Flame Burst count it as a card
    /// named Flame Burst."
    pub graveyard_alias: Option<String>,
    /// Filters behind `Recipient::Group`, in order of first mention.
    pub groups: Vec<Filter>,
    pub abilities: Vec<Ability>,
    /// What this card's copy effects add to what they copy (CR 707.9b).
    pub except: Option<Except>,
    /// `except alt { ... }`: a second set, for the copy effects written
    /// `with exceptions alt` (Ember Island Production: one per mode).
    pub except_alt: Option<Except>,
    /// Why the rendered text is allowed to differ from the Oracle text.
    pub mismatch: Option<String>,
    /// Variable amounts (`count ...` in a number's place), indexed by
    /// `Num::Count`.
    pub counts: Vec<Count>,
    /// `layout adventure` / `omen` / `transform` / `split`: how `faces`
    /// relate to this block (CR 709, 712, 715).
    pub layout: antikythera_core::card::Layout,
    /// `face "Stomp" { ... }`: the card's other faces, each its own block
    /// of header and ability lines. A split card's two halves are both
    /// faces and the block itself has no characteristics.
    pub faces: Vec<Card>,
    /// Line of the block's opening, for error messages.
    pub line: usize,
}

impl Card {
    /// A block with this one's kind and nothing else, for a face.
    #[must_use]
    pub fn blank(&self) -> Card {
        Card {
            kind: self.kind,
            name: String::new(),
            display_name: None,
            oracle_id: None,
            cost: ManaCost::default(),
            color_indicator: None,
            supertypes: Vec::new(),
            types: Vec::new(),
            subtypes: Vec::new(),
            pt: None,
            loyalty: None,
            defense: None,
            keywords: Vec::new(),
            additional: None,
            additional_or: None,
            optional_cost: None,
            hand_exile_less: None,
            alt_cost: None,
            flash_if: None,
            flash_if_may: false,
            flash_if_named: false,
            flash_if_long: false,
            flash_label: None,
            keywords_if: None,
            keywords_if_label: None,
            cast_only_label: None,
            flash_cleanup: false,
            opponent_discard_enters: false,
            opponent_discard_counters: 0,
            pronoun: None,
            self_noun: None,
            short_name: None,
            unkicked_targets: None,
            kicked_drops: None,
            cast_only: None,
            cast_only_cant: false,
            kicker: None,
            kicker2: None,
            kicker_cost: None,
            kicker_targets: None,
            flashback: None,
            graveyard_cast: None,
            exile_cast: false,
            exile_cast_first: false,
            graveyard_alias: None,
            groups: Vec::new(),
            abilities: Vec::new(),
            // A granted ability's copy keeps the card's exceptions
            // (Splinter Twin: "..., except it has haste.").
            except: self.except.clone(),
            except_alt: None,
            mismatch: None,
            line: self.line,
            layout: antikythera_core::card::Layout::Normal,
            faces: Vec::new(),
            counts: Vec::new(),
        }
    }
}

/// A variable amount and how Oracle words it.
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct Count {
    pub expr: CountExpr,
    pub style: CountStyle,
}

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum CountStyle {
    /// `count where ...`: "X ..., where X is the number of ...".
    Where,
    /// `count equal ...`: "... equal to the number of ...".
    Equal,
    /// `count each ...`: "... for each ...".
    Each,
    /// `count eachfirst ...`: "... for each ..." before the clause's
    /// duration: "gets +1/+0 for each card in your hand until end of
    /// turn" (Ral's Staticaster). Wording only.
    EachFirst,
    /// `count foreach ...`: "For each ..., <clause>" (Brass's Bounty:
    /// "For each land you control, create a Treasure token.").
    ForEach,
    /// `count that many ...`: "draw that many cards".
    ThatMany,
    /// `count counted ...` after `life total becomes`: "count the number
    /// of permanents you control. Your life total becomes that number."
    /// (Touch of the Eternal); wording only, as `equal`.
    Counted,
    /// `deal damage equal <expr> to <what>`: "deals damage equal to ... to
    /// <what>", the amount before the recipient.
    EqualBefore,
    /// `sacrifices half up creature`, `discards half up hand`, `mills half
    /// down library`, `loses half down life`: "half the creatures they
    /// control of their choice, rounded up", "half the cards in their
    /// hand", "half their library", "half their life", written right after
    /// a per-player verb (a `Divided` by 2 of the acting player's count).
    Half,
}

/// How a count names the card revealed before (`CountExpr::CardManaValue`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CardWord {
    /// "that card's".
    ThatCard,
    /// "the card's".
    TheCard,
    /// "its".
    Its,
    /// `mana value of that card short`: "its", where `its` alone isn't
    /// the card (no reveal before it).
    ItsShort,
}

#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::large_enum_variant)] // a syntax tree, not a hot structure
pub enum CountExpr {
    /// A filter: "creatures you control"; written with `on battlefield`
    /// when it names no controller.
    Permanents(Filter),
    /// `total power those creatures`: "the total power of those creatures"
    /// in a `whenever one or more ... die` trigger (The Skullspore Nexus):
    /// the batch's amount, counted by power.
    BatchPower,
    Domain,
    CardsInHand,
    CardsInGraveyard(Option<Filter>),
    SourcePower,
    /// `power of target 1` ("its power"), `toughness of that target 1`
    /// ("that creature's toughness").
    TargetStat {
        n: usize,
        toughness: bool,
        that: bool,
    },
    Life,
    /// `speed`: "your speed" (CR 702.179).
    Speed,
    /// `count each 2 creature you control`: "2 life for each creature
    /// you control".
    Times(u32, Box<CountExpr>),
    /// `those cards still exiled`: "of those cards that are still exiled"
    /// ("for each of those cards that are still exiled", in a delayed
    /// trigger: the cards the resolution that created it exiled,
    /// Dragonhawk, Fate's Tempest).
    ThoseStillExiled,
    /// `half down <count>`, `half up <count>`: "half the number of
    /// artifacts you control, rounded down"; `every 7 <count>`: "for every
    /// seven cards in your graveyard" (rounded down).
    Divided {
        by: u32,
        up: bool,
        inner: Box<CountExpr>,
    },
    /// `all graveyards [<filter>]` / `each graveyard [<filter>]`: cards in
    /// all graveyards, "in all graveyards" or "in each graveyard".
    CardsInGraveyards {
        filter: Option<Filter>,
        each: bool,
    },
    /// `plus 2 <expr>`: "2 plus the number of ..."; `plus one <expr>`
    /// spells the number ("one plus ..."); `plus one after <expr>` prints
    /// it last ("the number of cards in your hand plus one", Sea Gate
    /// Restoration).
    Plus {
        n: u32,
        word: bool,
        after: bool,
        inner: Box<CountExpr>,
    },
    /// `difference 10 hand`: `n` minus the count, at least 0, printed
    /// "the difference" (after "if you have fewer than ten cards in hand").
    Difference {
        n: u32,
        inner: Box<CountExpr>,
    },
    /// `enchantment destroyed this way`, `discarded this way`: what the
    /// resolution did (CR 608.2c).
    ThisWay {
        verb: antikythera_core::card::ThisWay,
        filter: Option<Filter>,
    },
    /// `creature card exiled this way`: the same count of exiled cards,
    /// printed "creature card exiled this way" (Midnight Ritual: cards
    /// exiled from a graveyard or library, not permanents).
    CardsExiledThisWay(Filter),
    /// `Mountain or red card in it`: the cards revealed this way matching
    /// the filter, printed "Mountain and red card in it" after "reveals
    /// their hand" (Baleful Stare).
    RevealedInIt(Filter),
    /// `life lost this way`: "the life lost this way".
    LifeLostThisWay,
    /// `chosen number`: "the chosen number" (`choose number between 0
    /// and 10`).
    ChosenNumber,
    /// `votes for sprout`: the votes the ability's vote gave that choice
    /// ("for each sprout vote"), `index` its place among the choices.
    Votes {
        index: u8,
        word: String,
    },
    /// `creature blocking it [beyond first]`: "for each creature blocking
    /// it [beyond the first]".
    BlockingIt {
        beyond: u32,
    },
    /// `greatest power creature you control`: "the greatest power among
    /// creatures you control".
    GreatestPower(Filter),
    /// `differently named land you control`: "the number of differently
    /// named lands you control".
    DifferentlyNamed(Filter),
    /// `most same named artifact you control`: the most of them sharing
    /// one name (Mechanized Production: `count 8 most same named artifact
    /// you control`, "you control eight or more artifacts with the same
    /// name as one another").
    MostSameNamed(Filter),
    /// `creature it devoured`: "for each creature it devoured", "the
    /// number of Goblins it devoured" (CR 702.82c).
    Devoured(Filter),
    /// `creature that convoked it`: the creatures tapped to convoke the
    /// source's spell (CR 702.51c).
    Convoked,
    /// `party`: "creatures in your party" (CR 700.8).
    Party,
    /// `greatest mana value`: "the greatest mana value among permanents you
    /// control".
    GreatestManaValue,
    /// `drawn this turn`: "cards you've drawn this turn".
    CardsDrawnThisTurn,
    /// `spells cast this turn` ("spells you've cast this turn"), `other
    /// spells cast this turn` ("other spells you've cast this turn").
    SpellsCastThisTurn {
        other: bool,
    },
    /// `other spells cast this turn by anyone`: "for each other spell
    /// cast this turn" (Storm Entity), every player's spells.
    AnySpellsCastThisTurn {
        other: bool,
    },
    /// `other instant and sorcery spells cast this turn` ("other instant
    /// and sorcery spell you've cast this turn"); `other instant and
    /// sorcery spells cast before it this turn` ("... you've cast before
    /// it this turn").
    OtherInstantSorceryCast {
        before: bool,
    },
    /// `instant and sorcery spells cast this turn`: "instant and sorcery
    /// spell you've cast this turn" (Demilich).
    InstantSorceryCastThisTurn,
    /// `toughness`: the source's, "its toughness".
    SourceToughness,
    /// `mana value of target 1` ("its mana value"), `mana value of that
    /// target 1` ("that creature's mana value"), `mana value of the
    /// spell target 1` ("the spell's mana value").
    TargetManaValue {
        n: usize,
        that: bool,
        the_spell: bool,
    },
    /// `mana value of that card`: "that card's mana value", the card
    /// revealed before; `mana value of the card`: "the card's mana
    /// value"; `its mana value`: "its mana value".
    CardManaValue(CardWord),
    /// `mana value of exiled card`: "the mana value of the exiled card"
    /// (the source's linked exiled card, CR 607.2a).
    ExiledCardManaValue,
    /// `power of exiled card`, `toughness of exiled card`: "the power of
    /// the exiled card" (Bishop of Binding), the source's linked exiled
    /// card still in exile (the core `ExiledStat`, CR 607.2a).
    ExiledCardStat(antikythera_core::card::Stat),
    /// `power of exiled creature card`: `ExiledCardStat` printed "the
    /// exiled creature card's power" (Phyrexian Ingester).
    ExiledCreatureCardStat(antikythera_core::card::Stat),
    /// `power of the card you exiled`: "the power of the card you exiled"
    /// (Flesh // Blood), the card this resolution exiled (the core
    /// `MovedStat`, as `power of the exiled card`; wording only).
    CardYouExiledStat(antikythera_core::card::Stat),
    /// `mana value of exiled card used to craft`: the same, printed "the
    /// mana value of the exiled card used to craft it" (CR 702.167c: the
    /// craft ability's material, linked to the permanent it returned).
    CraftCardManaValue,
    /// `total power of exiled cards used to craft`: "the total power of
    /// the exiled cards used to craft it" (the core `ExiledStat`).
    CraftTotal(antikythera_core::card::Stat),
    /// `colors among exiled cards used to craft`: "the number of colors
    /// among the exiled cards used to craft it" (the core `ExiledColors`).
    CraftColors,
    /// `colors among permanents`: "colors among permanents you control".
    ColorsAmongPermanents,
    /// `colors spent` (converge): "colors of mana spent to cast this
    /// spell" (CR 601.2h). `colors spent spell` and `colors spent
    /// creature` print "this spell" and "this creature" where the default
    /// would be "it" (wording only).
    SpentColors(SpentOf),
    /// `times kicked`: "time(s) it was kicked" (multikicker, CR 702.33d).
    /// `times mutated`: "the number of times this creature has
    /// mutated" (CR 702.140d).
    TimesMutated,
    TimesKicked,
    /// `times that spell kicked`: "the number of times that spell was
    /// kicked", the triggering spell's (Rumbling Aftershocks).
    ThatSpellKicks,
    /// `energy paid`: "{E} paid this way" (after `pay any energy`).
    EnergyPaid,
    /// `treasure spent`: "mana from a Treasure spent to cast it".
    SpentTreasure,
    /// `cave spent`: "mana from a Cave spent to cast it".
    SpentCave,
    /// `snow spent`: "the amount of {S} spent to cast this spell", "for
    /// each {S} spent to cast this spell" (CR 107.4h).
    SpentSnow,
    /// `blue pairs spent`: "{U}{U} spent to cast it" ("for each {U}{U}
    /// spent to cast it", Bladecoil Serpent); `... creature` "this
    /// creature", `... spell` "this spell".
    SpentPairs {
        color: antikythera_core::mana::Color,
        of: SpentOf,
    },
    /// `devotion chosen`: "your devotion to that color" (Nykthos).
    DevotionChosen,
    /// `unspent mana`: "the amount of unspent mana you have"; `unspent
    /// green mana`: "unspent green mana you have" ("for each ...").
    UnspentMana(Option<antikythera_core::mana::Color>),
    /// `mana spent`: "the amount of mana spent to cast it"; `mana spent
    /// that spell`: "... to cast that spell", the spell that triggered the
    /// ability (CR 601.2h).
    ManaSpent {
        that: bool,
    },
    /// `x of that spell`: the triggering spell's X, printed "X" ("look at
    /// the top X cards", Geometer's Arthropod).
    ThatSpellX,
    /// `modes of that spell`: "the number of times you chose a mode for
    /// that spell" (Riku of Many Paths).
    ModesChosen,
    /// `times resolved this turn`: "the number of times this ability has
    /// resolved this turn" (Bronze Cudgels), this time included.
    TimesResolved,
    /// `blue symbols of that spell`: the triggering spell's blue mana
    /// symbols, printed "that many" (Namor the Sub-Mariner).
    ThatSpellSymbols(antikythera_core::mana::Color),
    /// `mana spent this`: "the amount of mana spent to cast this
    /// creature" (Astelli Reclaimer), the same count as `mana spent`.
    ManaSpentThis,
    /// `mana spent target 1`: "the amount of mana spent to cast that
    /// spell" about a target spell (Mana Sculpt, CR 601.2h).
    ManaSpentTarget(usize),
    /// `opponents graveyards [<filter>]`: "cards in your opponents'
    /// graveyards".
    CardsInOpponentsGraveyards(Option<Filter>),
    /// `exiled with this [<filter>]`: "cards exiled with this
    /// enchantment" (CR 607.2a).
    ExiledWith(Option<Filter>),
    /// `last chosen card` in `has all activated and triggered abilities of
    /// the last chosen card` (Koh, the Face Stealer).
    LastChosen,
    /// `exile [<filter>]`: "cards you own in exile"; `exile and graveyard
    /// [<filter>]`: "... you own in exile and in your graveyard" ("the
    /// total number of ..." as a number).
    CardsInExile {
        filter: Option<Filter>,
        graveyard: bool,
        /// `total mana value exile`: "the total mana value of cards you
        /// own in exile".
        mana_value: bool,
    },
    /// `opponents attacked`: "opponents you're attacking".
    OpponentsAttacked,
    /// `opponents you have`: "the number of opponents you have", "for
    /// each opponent you have"; `players`: "for each player", "the number
    /// of players" (CR 102.2: those still in the game).
    Players {
        opponents: bool,
    },
    /// `your library`: "the number of cards in your library".
    CardsInLibrary,
    /// `poison counters opponents have`: "for each poison counter your
    /// opponents have".
    OpponentsPoison,
    /// `its colors`: "for each of its colors" (each affected creature's
    /// own, in a static ability over a group or an attached one).
    ItsColors,
    /// `its mana value`: "where X is its mana value" (each affected
    /// creature's own, as `ItsColors`).
    ItsManaValue,
    /// `slime counters on them`: "for each slime counter on them" (each
    /// affected creature's own, as `ItsColors`; Toxrill, the Corrosive).
    ItsCounters(antikythera_core::card::CounterKind),
    /// `its white mana symbols`: "for each white mana symbol in its mana
    /// cost" (as `ItsColors`).
    ItsSymbols(antikythera_core::mana::Color),
    /// `sharing type with it <filter>`: "for each other creature you
    /// control that shares a creature type with it"; `sharing at least
    /// one type with it <filter>`: "... that shares at least one creature
    /// type with it" (each affected creature's own, as `ItsColors`; in a
    /// triggered ability the triggering creature's).
    SharesTypeWithIt {
        filter: Filter,
        at_least_one: bool,
    },
    /// `total life opponents lost this turn` (`life opponents lost this
    /// turn` is `Tally::OpponentsLifeLost`): "the total life lost by your
    /// opponents this turn"; `life all players lost this turn`: "the
    /// total life lost by all players this turn".
    LifeLostBy {
        all: bool,
    },
    /// `damage to opponents this turn`: "the damage dealt to your
    /// opponents this turn".
    DamageToOpponentsThisTurn,
    /// `noncombat damage to opponents this turn`: "the total amount of
    /// noncombat damage dealt to your opponents this turn" (Chandra's
    /// Incinerator; CR 120.2: all damage less combat damage).
    NoncombatDamageToOpponentsThisTurn,
    /// `damage to target opponent this turn` (declares the target): "the
    /// damage dealt to target opponent this turn"; `damage to target 1
    /// this turn`: "the damage already dealt to that player this turn".
    DamageToTarget {
        n: usize,
        declared: bool,
    },
    /// `attacked with this turn`: "creatures you attacked with this turn".
    AttackedWithThisTurn,
    /// `andor <expr>`: the same count, its two types joined "and/or"
    /// ("artifact and/or creature card", "Merfolk and/or Faeries").
    AndOr(Box<CountExpr>),
    /// `Zubera died this turn`: "Zubera that died this turn" (creatures
    /// put into a graveyard from the battlefield this turn).
    DiedThisTurn(Filter),
    /// `greatest power graveyard creature`: "the greatest power among
    /// creature cards in your graveyard".
    GreatestPowerInGraveyard(Filter),
    /// `toughness of it` ("its toughness"), `power of that creature`
    /// ("that creature's power"): the triggering object's, as it last
    /// existed. `mana value of that spell` (`spell`): "that spell's mana
    /// value", the spell whose casting triggered (Thor, God of Thunder).
    TriggerStat {
        stat: antikythera_core::card::Stat,
        that: bool,
        spell: bool,
    },
    /// `mana value of the spell`: "the spell's mana value", the triggering
    /// spell's as `TriggerStat` with `spell` (Dovescape).
    TheSpellStat(antikythera_core::card::Stat),
    /// `power of attached`: what the source enchants or equips, "its
    /// power".
    AttachedStat(antikythera_core::card::Stat),
    /// `toughness of the sacrificed creature` ("the sacrificed creature's
    /// toughness"), `mana value of the sacrificed permanent`, `toughness
    /// of that sacrificed creature` ("that creature's toughness" after
    /// "sacrifices a creature"): the object moved this way, `noun` its
    /// printed noun; `mana value of its discarded card` prints "its mana
    /// value" (The Ancient One, after "When you discard a card this way").
    MovedStat {
        /// After an effect's reveal (`reveal top card`), the revealed card
        /// is that one, not a cost's (`CountExpr::CardStat` once compiled;
        /// set by the parser, wording unchanged).
        effect: bool,
        verb: antikythera_core::card::ThisWay,
        stat: antikythera_core::card::Stat,
        noun: String,
        that: bool,
        its: bool,
        /// `mana value of the sacrificed permanent long`: "the mana value
        /// of the sacrificed permanent" (Morbid Curiosity); wording only.
        long: bool,
    },
    /// `greatest mana value discarded this way`: "the greatest mana value
    /// among cards discarded this way" (Ill-Timed Explosion).
    GreatestThisWay {
        verb: antikythera_core::card::ThisWay,
        stat: antikythera_core::card::Stat,
    },
    /// `greatest mana value among the milled cards`: the same count,
    /// printed "the greatest mana value among the milled cards"
    /// (Heretic's Punishment).
    GreatestAmongThe {
        verb: antikythera_core::card::ThisWay,
        stat: antikythera_core::card::Stat,
    },
    /// `total power sacrificed this way`: "their total power" (Kylox,
    /// Visionary Inventor, after "sacrifice any number of other
    /// creatures"): the sum over the objects moved this way, as they last
    /// existed.
    TotalThisWay {
        verb: antikythera_core::card::ThisWay,
        stat: antikythera_core::card::Stat,
    },
    /// `hand of target 1`: "the number of cards in that player's hand".
    TargetHand(usize),
    /// `their hand of target 1`: the same, printed "the number of cards
    /// in their hand" (Inscription of Insight); wording only.
    TargetHandTheir(usize),
    /// `greatest toughness other creature you control`: "the greatest
    /// toughness among other creatures you control".
    GreatestToughness(Filter),
    /// `greatest power andor toughness other creature you control`: "the
    /// greatest power and/or toughness among other creatures you control"
    /// (Freelance Muscle).
    GreatestPowerOrToughness(Filter),
    /// `<expr> plus <expr>`: "the number of creatures on the battlefield
    /// plus the number of artifacts on the battlefield".
    Sum(Box<CountExpr>, Box<CountExpr>),
    /// `life you lost this turn`: "the life you've lost this turn".
    LifeLostThisTurn,
    /// `life they lost this turn`: `life that player lost this turn` (the
    /// acting player's) printed "the life they lost this turn" (Warlock
    /// Class).
    TheyLostThisTurn,
    /// `loyalty of this`: "Nissa's loyalty", the loyalty counters on
    /// this planeswalker (CR 306.5b; `loyalty counters on this` prints
    /// "the number of loyalty counters on Nissa").
    SourceLoyalty,
    /// `loyalty of target 1`: "its loyalty", the loyalty counters on that
    /// target planeswalker (CR 306.5b; Compel Brutality).
    TargetLoyalty(usize),
    /// `counters on target 1`: "the number of counters on it", every kind
    /// on that target, as it last existed once gone (Flay Essence).
    TargetCounters(usize),
    /// `damage dealt this way`, `excess damage dealt this way`;
    /// `excess damage dealt to that creature this way` prints "the amount
    /// of excess damage dealt to that creature this way" (wording only).
    DamageThisWay {
        excess: bool,
        to_that: bool,
    },
    /// `discovered mana value`: "the discovered card's mana value" (the
    /// card a discover of this resolution found, Hit the Mother Lode).
    DiscoveredMv,
    /// `spell and ability countered this way`: "for each spell and
    /// ability countered this way" (Glen Elendra's Answer).
    CounteredThisWay,
    /// `spell countered this way`: "for each spell countered this way"
    /// after a counter of spells only (Swift Silence); the same count.
    CounteredSpellsThisWay,
    /// `card types in graveyards`: "the number of card types among cards
    /// in all graveyards".
    CardTypesInGraveyards,
    /// `+1/+1 counters on this` ("the number of +1/+1 counters on this
    /// creature", "for each -1/-1 counter on this creature"), `age
    /// counters on it` ("on it").
    SourceCounters {
        kind: antikythera_core::card::CounterKind,
        it: bool,
    },
    /// `+1/+1 counters on it` in a triggered ability whose `it` is the
    /// triggering object: that object's counters ("create a Mutagen token
    /// for each +1/+1 counter on it" of the creature that left).
    TriggerCounters(antikythera_core::card::CounterKind),
    /// `those creatures` / `them` after a group: how many objects that
    /// group denoted ("You gain 1 life for each of those creatures").
    Those(Those),
    /// `attached controller graveyard [<filter>]`: "the number of creature
    /// cards in its controller's graveyard" (of what the source enchants).
    HostGraveyard(Option<Filter>),
    /// `defending graveyard creature`: "the number of creature cards in
    /// defending player's graveyard" (Animus of Night's Reach).
    DefendingGraveyard(Option<Filter>),
    /// `attached controller other creature`: the other creatures the
    /// controller of what the source is attached to controls (Predator's
    /// Gambit: `count below 1 attached controller other creature`, "its
    /// controller controls no other creatures").
    HostControllerOthers(Filter),
    /// `devotion green`: "your devotion to green" (CR 700.5); `devotion
    /// white and blue`: "your devotion to white and blue"; `red mana
    /// symbols`: "the number of red mana symbols in the mana costs of
    /// permanents you control" (chroma).
    Devotion {
        colors: Vec<antikythera_core::mana::Color>,
        chroma: bool,
    },
    /// `life you gained this turn`: "the amount of life you gained this
    /// turn"; `life you've gained this turn`: "... you've gained ...".
    LifeGainedThisTurn {
        ve: bool,
    },
    /// `card types in your graveyard`: "the number of card types among
    /// cards in your graveyard".
    CardTypesInGraveyard,
    /// `counters on this` ("the number of counters on this creature"),
    /// `counters on it`: every kind.
    SourceAllCounters {
        it: bool,
    },
    /// `permanents sacrificed this turn`: "the number of permanents
    /// you've sacrificed this turn".
    SacrificedThisTurn,
    /// `permanents anyone sacrificed this turn`: "for each permanent
    /// sacrificed this turn" (by any player; The Balrog, Durin's Bane).
    SacrificedThisTurnAnyone,
    /// `two to x`: "2ˣ".
    TwoToX,
    /// `creature attacked this turn`: "for each creature that attacked this
    /// turn" (any player's).
    AttackedThisTurn,
    /// `opponents lost life this turn`: "for each opponent who lost life
    /// this turn".
    OpponentsLostLife,
    /// `creatures entered this turn`: "the number of creatures that
    /// entered the battlefield under your control this turn".
    CreaturesEnteredThisTurn,
    /// `discarded this turn`: "for each card you've discarded this turn".
    DiscardedThisTurn,
    /// `cycled or discarded this turn`: "for each card you've cycled or
    /// discarded this turn" (Hollow One): the same count, as cycling's
    /// cost discards the card (CR 702.29a); wording only.
    CycledOrDiscardedThisTurn,
    /// `times descended this turn`, `lands entered this turn`, ...: a
    /// turn-log count worded by its own phrase (`Tally`).
    Tally(Tally),
    /// `opponents more cards in hand`: "for each opponent who has more
    /// cards in hand than you".
    OpponentsMoreCards,
    /// `opponents more cards in their hand`: "for each opponent who has
    /// more cards in their hand than you" (Consuming Tide). Wording only.
    OpponentsMoreCardsTheir,
    /// `card fewer than 3 in their hand`: "for each card fewer than three
    /// in their hand" (Stabwhisker the Odious): N minus the cards in that
    /// player's hand, at least 0.
    FewerThanTheirHand(u32),
    /// `opponents hand 1 or less`: opponents who have one or fewer cards
    /// in hand.
    OpponentsHandAtMost(u32),
    /// `their hand`, `their library`, `their life`: the count of the
    /// player a per-player effect is acting on ("each player discards half
    /// the cards in their hand").
    Their(antikythera_core::card::PlayerCount),
    /// `hand of chosen player`: "the chosen player's hand" (Nyxathid);
    /// `their hand of chosen player`, "their hand" (The Rack).
    ChosenHand {
        their: bool,
    },
    /// `that players hand`, `that players life`: `Their` worded "the
    /// number of cards in that player's hand" (Stormbreath Dragon), "half
    /// that player's life total, rounded down" (Heartless Hidetsugu).
    ThatPlayers(antikythera_core::card::PlayerCount),
    /// `opponents didn't discard 2 nonland card`: "opponent who didn't
    /// discard two nonland cards this way"; `those opponents didn't
    /// discard 1 card with mana value 4 or greater`: "of those opponents
    /// who didn't discard a card with mana value 4 or greater" (after a
    /// discard by a group of target opponents).
    PlayersDidntDiscard {
        n: u32,
        filter: Option<Filter>,
        those: bool,
    },
    /// `opponents controlled creature returned this way`: "opponent who
    /// controlled a creature returned this way" (Faerie Slumber Party).
    OpponentsControlledThisWay {
        verb: antikythera_core::card::ThisWay,
        filter: Filter,
    },
    /// `that card` in `has all activated abilities of that card`: the top
    /// card of your library ("As long as the top card of your library is
    /// a Goblin card, this creature has all activated abilities of that
    /// card.", Conspicuous Snoop).
    LibraryTop,
    /// `total power creature you control`: "the total power of creatures
    /// you control" (also `total toughness`, `total mana value`).
    Total(antikythera_core::card::Stat, Filter),
    /// `library of target 1`: "the number of cards in that player's
    /// library"; halved, "half their library".
    TargetLibrary(usize),
    /// `greatest mana value among artifact you control`: "the greatest
    /// mana value among artifacts you control".
    GreatestManaValueOf(Filter),
    /// `greatest mana value graveyard [creature]`: "the greatest mana
    /// value among [creature] cards in your graveyard".
    GreatestManaValueInGraveyard(Option<Filter>),
    /// `max 2 <count>`: "2 or <count>, whichever is greater".
    AtLeast(u32, Box<CountExpr>),
    /// `colors of that spell`: "for each of that spell's colors".
    ThatSpellColors,
    /// `damage dealt to it this turn`: "the amount of damage dealt to it
    /// this turn" (the source's).
    SourceDamage,
    /// `damage dealt`: "the amount of damage dealt", the triggering
    /// event's amount (Kotis, the Fangkeeper).
    TriggerAmount,
    /// `damage it dealt to that player`, `damage those creatures dealt
    /// to that player`: the same, printed "the amount of damage it dealt
    /// to that player" (Desmond Miles) and "the amount of damage those
    /// creatures dealt to that player" (Quartzwood Crasher); wording only.
    TriggerAmountTo {
        those: bool,
    },
    /// `cards discarded together`: "for each card discarded this way" in
    /// a "whenever you discard one or more cards" trigger (Captain Howler,
    /// Sea Scourge): the cards the triggering discard took, the
    /// trigger's amount.
    TriggerDiscarded,
    /// `creatures left this turn`: "for each creature that left the
    /// battlefield under your control this turn".
    CreaturesLeftThisTurn,
    /// `colors of target 1`: "for each of its colors".
    TargetColors(usize),
    /// `colors among Ally you control`: "for each color among Allies you
    /// control", "the number of colors among ...".
    ColorsAmong(Filter),
    /// `colors among those Ally creature you control`: the same count,
    /// printed "colors among those creatures" after the effect's subject
    /// named them (General Tazri); wording only.
    ColorsAmongThose(Filter),
    /// `card types among other nonland permanent you control`: "the number
    /// of card types among other nonland permanents you control".
    CardTypesAmong(Filter),
    /// `creature types among non-Borg creature you control`: "the number
    /// of creature types among non-Borg creatures you control"
    /// (federation).
    CreatureTypesAmong(Filter),
    /// `planeswalker types among planeswalker you control`: "the number of
    /// planeswalker types among planeswalkers you control".
    PlaneswalkerTypesAmong(Filter),
    /// `color pairs among permanent you control`: "the number of
    /// different color pairs among permanents you control that are
    /// exactly two colors".
    ColorPairsAmong(Filter),
    /// `opponents controlling artifact`: "the number of opponents who
    /// control an artifact".
    OpponentsControlling(Filter),
    /// `their nonbasic land`: "the number of nonbasic lands that player
    /// controls", the acting player's.
    TheirPermanents(Filter),
    /// `theirs opponent tapped creature`: the same count, printed "tapped
    /// creatures that opponent controls" (Mjölnir, Storm Hammer, after
    /// "each opponent"); wording only.
    TheirPermanentsOpponent(Filter),
    /// `unlocked doors`: "the number of unlocked doors among Rooms you
    /// control".
    UnlockedDoors,
    /// `its creature types max 10`: "for each of its creature types, to a
    /// maximum of 10" (each creature's own, in a static over a group).
    ItsCreatureTypes(u32),
    /// `prime <count>`: the count if it is prime, else 0 ("you control a
    /// prime number of lands").
    Prime(Box<CountExpr>),
    /// `card types among spells cast this turn`: "for each card type among
    /// spells you've cast this turn".
    CardTypesCastThisTurn,
    /// `card types among discarded this way`: "for each card type among
    /// cards discarded this way".
    CardTypesThisWay(antikythera_core::card::ThisWay),
    /// `card types of the discarded card`: the same count, printed "card
    /// types the discarded card has" (Mount Velus Manticore: one card).
    CardTypesOfThe(antikythera_core::card::ThisWay),
    /// `permanent types in your graveyard`: "permanent types among cards in
    /// your graveyard".
    PermanentTypesInGraveyard,
    /// `graveyards with 7 cards`: "for each graveyard with seven or more
    /// cards in it".
    GraveyardsWithAtLeast(u32),
    /// `+1/+1 counters on land you control`: "the number of +1/+1 counters
    /// on lands you control".
    CountersAmong(antikythera_core::card::CounterKind, Filter),
    /// `counter kinds among creature you control`: "different kinds of
    /// counters among creatures you control".
    CounterKindsAmong(Filter),
    /// `different powers among creature you control`: "for each different
    /// power among creatures you control".
    DifferentPowers(Filter),
    /// `most sharing type creature you control`: "the greatest number of
    /// creatures you control that have a creature type in common".
    SharingCreatureType(Filter),
    /// `difference of power and toughness`: "the difference between its
    /// power and toughness" (the triggering object's).
    TriggerPtDifference,
    /// `power over base`: each recipient's power minus its base power, "a
    /// number of +1/+1 counters on that creature equal to the difference"
    /// (Sovereign Okinec Ahau; only in `put ... counters on each ...`).
    PowerOverBase,
    /// `chosen power difference`: "the difference between the chosen
    /// creatures' powers" (Spry and Mighty).
    ChosenPowerDifference,
    /// `coins heads`: "the number of coins that came up heads" (after
    /// `flip 5 coins`).
    CoinsHeads,
    /// `flip you win`: the same count, printed "for each flip you win"
    /// (Goblin Traprunner: no call is made, so winning is heads).
    FlipsWon,
    /// `flip you won`: the flips won, printed "for each flip you won"
    /// (Mirror March, after `flip coin until lose`).
    FlipsYouWon,
    /// `coin heads`: the same count as `coins heads`, printed "for each
    /// coin that comes up heads" (Ral Zarek).
    CoinHeads,
    /// `life you gained`: the life the triggering gain gave, printed
    /// "for each 1 life you gained" (Cradle of Vitality; the trigger's
    /// amount, as `that much`).
    LifeYouGained,
    /// `x`: X, under a count built on it (`half up x`: "half X, rounded
    /// up").
    X,
    /// `hand of target opponent`: "the number of cards in target
    /// opponent's hand", declaring the target (the `n`th).
    TargetHandDeclared {
        n: usize,
        opponent: bool,
    },
    /// `different mana values among nonland permanent you control`: "for
    /// each different mana value among nonland permanents you control";
    /// `different mana values among graveyard [nonland card]`: "... among
    /// [nonland] cards in your graveyard" (`graveyard`, no filter: every
    /// card).
    DifferentManaValues {
        filter: Option<Filter>,
        graveyard: bool,
    },
    /// `noncreature spells they cast this turn`: "the number of noncreature
    /// spells they've cast this turn", the player the ability triggered
    /// for.
    TheyCast(Filter),
    /// `library to graveyard of target player this turn`: "the number of
    /// cards that were put into target player's graveyard from their
    /// library this turn", declaring the target (the `n`th).
    TargetMilled(usize),
    /// `spells cast this turn but first`: "for each spell you've cast this
    /// turn other than the first".
    SpellsCastButFirst,
    /// `entered Goblin this turn`: "the number of Goblins that entered the
    /// battlefield under your control this turn"; `entered other Zombie
    /// this turn`: "for each other Zombie that entered ...", other than the
    /// one the ability triggered for (that one less).
    EnteredCount {
        filter: Filter,
        other: bool,
    },
    /// `power of the creature that died`: "the power of the creature that
    /// died", the triggering creature's as it last existed (a dies
    /// trigger).
    DiedStat(antikythera_core::card::Stat),
    /// `<expr> minus <expr>`: "that many cards minus one", "7 minus the
    /// number of ...", "your life total minus ..."; `difference <expr>
    /// minus <expr>` prints "the difference" (after a condition saying
    /// which is greater).
    Minus {
        a: Box<CountExpr>,
        b: Box<CountExpr>,
        difference: bool,
    },
    /// `+1/+1 counters removed this way`: "the number of +1/+1 counters
    /// removed this way", the X of the ability's `remove one or more` or
    /// `remove any number` cost.
    RemovedThisWay(antikythera_core::card::CounterKind),
    /// `counters removed`: the same, worded "for each counter removed"
    /// (Blademane Baku).
    Removed(antikythera_core::card::CounterKind),
    /// A number as one side of `minus`: `7` ("7"), `one` ("one").
    Const {
        n: u32,
        word: bool,
    },
    /// `highest life`: "the highest life total among players".
    HighestLife,
    /// `highest life all`: `HighestLife` worded "the highest life total
    /// among all players" (Sorin, Grim Nemesis).
    HighestLifeAll,
    /// `all hands`: "the total number of cards in all players' hands"
    /// (your hand plus your opponents').
    AllHands,
    /// `looked at while scrying`: "for each card looked at while scrying
    /// this way", a scry trigger's amount (CR 701.22a).
    ScryLooked,
    /// `power of target creature you control` (declares the target): "the
    /// power of target creature you control" (Soul's Majesty).
    TargetPowerDeclared {
        n: usize,
        target: Target,
        /// `power of target creature possessive`: "target creature's
        /// power" (Dazzling Reflection); wording only.
        possessive: bool,
    },
    /// `attached to them Curse`: "the number of Curses attached to them"
    /// (the player the source enchants).
    AttachedToThem(Filter),
    /// `opponent most cards`: "the number of cards in the hand of the
    /// opponent with the most cards in hand".
    OpponentMostCards,
    /// `highest opponent life`: "the highest life total among your
    /// opponents".
    HighestOpponentLife,
    /// `life of opponent with most life`: "the life total of an opponent
    /// with the most life" (Roiling Horror), the same count.
    MostLifeOpponentLife,
    /// `most controlled creature`: "the greatest number of creatures a
    /// player controls".
    MostControlled(Filter),
    /// `most discarded this way`: "the greatest number of cards a player
    /// discarded this way" (Whispering Madness).
    MostThisWay(antikythera_core::card::ThisWay),
    /// `power of amassed Army`: "the amassed Army's power" (Surrounded by
    /// Orcs; CR 701.47a).
    AmassedPower,
    /// `black mana symbols in graveyard`: "the number of black mana
    /// symbols in the mana costs of cards in your graveyard" (chroma).
    GraveyardSymbols(antikythera_core::mana::Color),
    /// `red symbols of the sacrificed creature`: "the number of red mana
    /// symbols in the sacrificed creature's mana cost" (Fiery
    /// Bombardment; `CountExpr::MovedSymbols`).
    MovedSymbols {
        color: antikythera_core::mana::Color,
        verb: antikythera_core::card::ThisWay,
        noun: String,
    },
    /// `green symbols revealed this way`: "green mana symbol(s) in those
    /// cards' mana costs" (Phosphorescent Feast); with `long`, "... in the
    /// mana costs of the revealed cards" (Sanity Grinding).
    RevealedSymbols {
        color: antikythera_core::mana::Color,
        long: bool,
    },
    /// `different mana costs among graveyard nonland`: "for each different
    /// mana cost among nonland cards in your graveyard".
    DifferentManaCosts(Option<Filter>),
    /// `discarded by target opponent this turn` (declares the target):
    /// "the number of cards target opponent discarded this turn".
    DiscardedByTarget(usize),
    /// `their graveyard of target 1 creature`: `graveyard of target 1
    /// creature` worded "creature cards in their graveyard" (Liliana,
    /// Death Mage).
    TheirGraveyardOf {
        n: usize,
        filter: Option<Filter>,
    },
    /// `opponents hands`: "cards in your opponents' hands".
    CardsInOpponentsHands,
    /// `card types in opponents graveyards`: "card types among cards in
    /// your opponents' graveyards".
    CardTypesInOpponentsGraveyards,
    /// `graveyard of target 1 [<filter>]`: "[land] cards in that player's
    /// graveyard"; `graveyard of controller of target 1 [<filter>]` the
    /// target's controller's (also "that player's", after the sentence
    /// names that player); `hand of controller of target 1`: "cards in
    /// that creature's controller's hand".
    TargetPlayerCards {
        n: usize,
        graveyard: bool,
        controller: bool,
        filter: Option<Filter>,
    },
}

/// What a target-dependent cost's filter names: a permanent, a spell, or a
/// card (in a graveyard).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetNoun {
    #[default]
    Permanent,
    Spell,
    Card,
}

/// A search's count meaning "any number of cards" (`search any number`).
pub const ANY_NUMBER: u32 = u32::MAX;

/// The permanent types (CR 110.4a), in `CardType` order: `choose
/// permanent type` ("Choose a permanent type.").
pub const PERMANENT_TYPES: [CardType; 6] = [
    CardType::Artifact,
    CardType::Battle,
    CardType::Creature,
    CardType::Enchantment,
    CardType::Land,
    CardType::Planeswalker,
];

/// The card types other than creature and land (CR 205.2a), in `CardType`
/// order: `choose card type except creature or land` (Stenn, Paranoid
/// Partisan).
pub const NONCREATURE_NONLAND_TYPES: [CardType; 7] = [
    CardType::Artifact,
    CardType::Battle,
    CardType::Enchantment,
    CardType::Instant,
    CardType::Kindred,
    CardType::Planeswalker,
    CardType::Sorcery,
];

/// A chosen act's count `one or more` ("you may exile one or more creature
/// cards from your graveyard", Specter of Mortality): `ANY_NUMBER` with "up
/// to", worded so (after "you may", choosing none is not doing it).
pub const ONE_OR_MORE: u32 = u32::MAX - 1;

#[derive(Clone, Eq, PartialEq, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // one per exception line
pub struct Except {
    pub subtypes: Vec<String>,
    pub keywords: Vec<Keyword>,
    pub abilities: Vec<Ability>,
    /// `not legendary`: "it isn't legendary" (CR 707.9b).
    pub not_legendary: bool,
    /// `its not legendary`: the same, worded "it's not legendary" (Ran
    /// and Shaw). Wording only.
    pub its_not: bool,
    /// `types Artifact`: "it's an artifact in addition to its other types".
    pub types: Vec<antikythera_core::card::CardType>,
    /// `pt 1/1`: "it's a 1/1 ..." (its base power and toughness).
    pub pt: Option<(i32, i32)>,
    /// `colors red`: "a ... red ... in addition to its other colors and
    /// types".
    pub colors: Vec<antikythera_core::mana::Color>,
    /// `legendary`: "it's legendary".
    pub legendary: bool,
    /// `legendary addition`: "it's legendary in addition to its other
    /// types" (Lazav, the Multifarious). Wording only.
    pub legendary_addition: bool,
    /// `creature types`: "it's a Reflection in addition to its other
    /// creature types" (Mirror Room). Wording only.
    pub creature_types: bool,
    /// `exactly`: "it's a 1/1 green Frog" (its colors and creature types
    /// are these, not added to its own).
    pub exactly: bool,
    /// `the token`: "except the token isn't legendary" (wording only).
    pub the_token: bool,
    /// `and is`: "except it isn't legendary and is a Mutant in addition
    /// to its other types" (The Cloning of Shredder), not "and it's"
    /// (wording only).
    pub and_is: bool,
    /// `named this`: "except its name is <this card's name>" (CR 707.9b).
    pub own_name: bool,
    /// `noun creature`: a spell's token copies' abilities call the token
    /// "this creature" (Face Yourself), not "this token". Wording only.
    pub creature_noun: bool,
    /// `noun permanent`: "sacrifice this permanent" in a copy made by a
    /// noncreature permanent (Minion Reflector). Wording only.
    pub permanent_noun: bool,
    /// `noun token`: "sacrifice this token" in a legendary card's copy of
    /// another creature (Grub, Notorious Auntie). Wording only.
    pub token_noun: bool,
    /// `pt apart`: "it's 1/1 and it's a Nightmare in addition to its
    /// other types" (Nightmare Shepherd), not "it's a 1/1 Nightmare".
    /// Wording only.
    pub pt_apart: bool,
    /// `keywords with`: "it's a 1/1 white Spirit creature with flying in
    /// addition to its other types" (Kaya, Intangible Slayer): the
    /// keywords inside the noun, and "its other types" after colors.
    /// Wording only.
    pub keywords_with: bool,
    /// `if legendary`: "except it isn't legendary if the spell is
    /// legendary" (Double Major; the same exception). Wording only.
    pub if_legendary: bool,
}

/// What takes an activated ability's cost down (`reduced {1} each Town you
/// control`, `reduced {4}{B} if drew 3 cards this turn`).
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum ReduceBy {
    Each(CountExpr),
    /// `reduced {1} where differently named land you control`: the same
    /// reduction for each, printed "This ability costs {X} less to
    /// activate, where X is the number of ..." (Survey Mechan).
    Where(CountExpr),
    If(StaticCond),
    /// `reduced {1} if targets creature with power 3 or less`: "This
    /// ability costs {1} less to activate if it targets a creature with
    /// power 3 or less." (the first target).
    Targets(Filter),
    /// `reduced {1} each +1/+1 counter on target`, `reduced {1} each color
    /// of target`: "... for each +1/+1 counter on the creature it
    /// targets", "... for each color of the creature it targets".
    PerTarget(antikythera_core::card::PerTarget),
}

/// `alternative cost {1}, return basic land you control`, `alternative
/// cost sacrifice 2 Mountain`, `alternative cost sacrifice Mountain, if your
/// turn` (CR 118.9): mana, and `count` permanents sacrificed or returned
/// (the cost's `sacrifice` filter); the cost's condition says when it's
/// offered.
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct AltCost {
    pub cost: Cost,
    pub count: u32,
    /// `alternative cost each other player gains 6 life, if you control
    /// Forest`: "you may have each other player gain 6 life rather than
    /// pay this spell's mana cost".
    pub others_gain: u32,
    /// `alternative cost {B}, if on battlefield 13 creature late`: the
    /// condition printed last ("You may pay {B} rather than pay this
    /// spell's mana cost if there are thirteen or more creatures on the
    /// battlefield."); wording only.
    pub cond_late: bool,
    /// `label "Raid" alternative cost {U}, if attacked this turn`: "Raid —
    /// If you attacked this turn, you may pay {U} rather than pay this
    /// spell's mana cost." (Admiral's Order); wording only.
    pub label: Option<String>,
}

/// `cast from graveyard [while <cond> | if <cond> | at max speed] [for
/// <mana>] [with <cost>]`: "[Max speed — ]You may cast this card from your
/// graveyard [as long as <cond> | if <cond>] [by paying <mana> rather than
/// paying its mana cost | by <cost> in addition to paying its other
/// costs]." (CR 601.3): not exiled as it leaves the stack (but with `exile instead`).
#[derive(Clone, Eq, PartialEq, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // one per printed part
pub struct GraveyardCast {
    pub cond: Option<StaticCond>,
    /// `while`: printed "as long as".
    pub as_long_as: bool,
    /// `at max speed`: "Max speed — " first.
    pub max_speed: bool,
    /// `for {2}{W}`: rather than its mana cost.
    pub mana: Option<ManaCost>,
    /// `with discard 1 card`: in addition to its other costs.
    pub extra: Option<Cost>,
    /// `enters with counter` last: "If you do, this creature enters with a
    /// +1/+1 counter on it." (Undead Sprinter).
    pub counter: bool,
    /// `exile instead` last: "If you cast this card this way and it would
    /// be put into your graveyard, exile it instead." (Glimpse the Cosmos).
    pub exile: bool,
    /// `first` after `graveyard`: the condition leads ("As long as you
    /// control a Giant, you may cast this card ..."). Wording only.
    pub lead: bool,
    /// `more {1} count each other creature card in your graveyard`: "...
    /// if you pay {1} more to cast it for each other creature card in your
    /// graveyard" (Risen Executioner): generic mana `.0` times the count,
    /// added when cast from the graveyard.
    pub more: Option<(u32, Num)>,
}

/// One alternative of a ward cost (`Mechanic::WardAlts`): a cost, or
/// `pay count ... life` ("Pay life equal to ..."), or `get N poison
/// counters` (`you get`: "You get N poison counters").
#[derive(Clone, Eq, PartialEq, Debug, Default)]
pub struct WardAlt {
    pub cost: Cost,
    pub life: Option<Num>,
    pub poison: u32,
    /// `you get 2 poison counters`: "You get two poison counters".
    pub you: bool,
}

/// A cost (CR 118): of an activated ability or the additional cost of a
/// spell.
#[derive(Clone, Eq, PartialEq, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // each is one printed cost part
pub struct Cost {
    pub mana: ManaCost,
    /// `x can't be 0` (with the restrictions): "X can't be 0.", printed
    /// after the effects, before "Activate only ...".
    pub x_not_zero: bool,
    /// `uncopyable` (with the restrictions): "This ability can't be
    /// copied." (joined with "X can't be 0": "This ability can't be copied
    /// and X can't be 0.", Gogo, Master of Mimicry).
    pub uncopyable: bool,
    pub tap: bool,
    pub life: u32,
    pub discard: u32,
    /// `discard X cards` (a spell's additional cost): "Discard X cards",
    /// X announced as the spell is cast (CR 601.2b).
    pub discard_x: bool,
    /// `discard 1 card at random`: "Discard a card at random".
    pub discard_random: bool,
    /// `discard a creature card`: what the discarded card must match.
    pub discard_filter: Option<Filter>,
    /// `exile blue card from hand`, `exile 2 white cards from hand`: the
    /// `discard` cards are exiled from the hand instead ("Exile a blue
    /// card from your hand", a pitch spell's alternative cost).
    pub discard_exile: bool,
    /// A loyalty ability's cost (CR 606).
    pub loyalty: Option<i32>,
    /// `loyalty -X`: "−X" (with `loyalty` `Some(0)`), X announced as the
    /// ability is activated.
    pub loyalty_x: bool,
    pub sacrifice: Option<SacCost>,
    /// "Activate only as a sorcery."
    pub sorcery: bool,
    /// "Discard this card" (cycling): the source leaves the hand as the
    /// cost is paid.
    pub discard_self: bool,
    /// Activated from the graveyard (unearth's expansion).
    pub from_graveyard: bool,
    /// `from exile`: activated from exile by the card's owner (printed
    /// nowhere; the effect or restriction says "this card").
    pub from_exile: bool,
    /// `exile this from graveyard`: "Exile this card from your graveyard"
    /// (activated from the graveyard).
    pub exile_self: bool,
    /// `put this from graveyard on bottom of library` (with `exile_self`):
    /// "Put this card from your graveyard on the bottom of your library".
    pub bottom_self: bool,
    /// `exile this`: "Exile this artifact" (from the battlefield).
    pub exile_this: bool,
    /// `exile this from hand`: "Exile this card from your hand" (an
    /// ability activated from the hand).
    pub exile_hand: bool,
    /// `exile 2 cards from graveyard and this`: "Exile two cards from
    /// your graveyard and this creature" (with `exile_this`), one cost
    /// part.
    pub exile_this_joined: bool,
    /// `exile this and 2 named this cards from graveyard`: "Exile this
    /// card and two other cards named Say Its Name from your graveyard"
    /// (with `exile_self` and `exile_cards`), one cost part.
    pub exile_self_joined: bool,
    /// Crew's cost (from its expansion).
    pub crew: u32,
    /// `pay 2 energy`: "Pay {E}{E}".
    pub energy: u32,
    /// `remove 1 charge counter from this`: "Remove a charge counter from
    /// this artifact".
    pub remove_counters: Option<(CounterKind, u32)>,
    /// `put 1 -1/-1 counter on this`: "Put a -1/-1 counter on this
    /// creature".
    pub put_counters: Option<(CounterKind, u32)>,
    /// `return land you control` / `tap untapped creature you control`:
    /// what the `sacrifice` filter's chosen permanent pays.
    pub chosen: antikythera_core::card::ChosenCost,
    /// `tap 2 untapped Beast you control`: how many permanents the
    /// `sacrifice` filter chooses; 0 and 1 are one.
    pub count: u32,
    /// `exile 2 cards from graveyard`, `exile creature card from
    /// graveyard`, `exile X creature cards from graveyard`.
    pub exile_cards: Option<Box<ExileCards>>,
    /// "Activate only once each turn."
    pub per_turn: u8,
    /// `reduced {1} each Town you control`: "This ability costs {1} less to
    /// activate for each Town you control."
    pub reduce: Option<Box<(ManaCost, ReduceBy)>>,
    /// `if <condition>`, `during your upkeep`: "Activate only if ..."
    /// (CR 602.5b).
    pub conditions: Vec<StaticCond>,
    /// `once ever`: "Activate only once." (for as long as the source is the
    /// same object).
    pub once_ever: bool,
    /// `any player`: "Any player may activate this ability."; `opponents
    /// only`: "Only your opponents may activate this ability." (CR 602.1).
    pub activators: Option<Who>,
    /// The restrictions (`sorcery`, `once`, conditions) in the order
    /// written; printed as one sentence in that order. Empty: sorcery,
    /// then once.
    pub restrict: Vec<Restrict>,
    /// `boast {1}{W}: ...`, `exhaust`, `power-up`: the keyword printed
    /// before the cost ("Boast — {1}{W}: ..."), which adds its rules.
    pub keyword: Option<antikythera_core::card::ActivatedKeyword>,
    /// The order the parts were written in, which is the order printed
    /// (Oracle has no fixed one); empty means mana, tap, sacrifice,
    /// discard, life.
    pub order: Vec<CostItem>,
    /// `reveal hand`: "reveal your hand" (an alternative cost).
    pub reveal_hand: bool,
    /// `reveal this`: "Reveal this card from your hand" (forecast, CR
    /// 702.57a): the ability is activated from the hand.
    pub reveal_this: bool,
    /// `blight 1`: "Blight 1" (CR 701.68a).
    pub blight: u32,
    /// `behold Kithkin`, `behold and exile Elf`, `behold 3 Elemental`,
    /// `may behold Dragon` (CR 701.69a).
    pub behold: Option<Box<Behold>>,
    /// `collect evidence 3`: "Collect evidence 3" (CR 701.59a).
    pub evidence: u32,
    /// `forage`: "Forage" (CR 701.61a).
    pub forage: bool,
    /// `waterbend {3}`: "Waterbend {3}" (CR 701.67a): the mana's generic
    /// part may be paid by tapping artifacts and creatures.
    pub waterbend: bool,
    /// `convoke` (an activated ability's): "For each mana in this
    /// ability's activation cost, you may tap an untapped creature you
    /// control rather than pay that mana." (Heirloom Epic), printed after
    /// the effects.
    pub convoke: bool,
    /// `exert this`: "Exert this creature" (CR 701.43a).
    pub exert: bool,
    /// `discard hand`: "Discard your hand".
    pub discard_hand: bool,
    /// `pay x life`: "pay X life" (a spell's additional cost, X announced
    /// as it is cast).
    pub life_x: bool,
    /// `pay half life`: "Pay half your life, rounded up".
    pub half_life: bool,
    /// `put 1 -1/-1 counter on creature you control`: "Put a -1/-1 counter
    /// on a creature you control", blight's older wording.
    pub blight_put: bool,
    /// `blight X` (a spell's additional cost): "blight X. X can't be
    /// greater than the greatest toughness among creatures you control."
    pub blight_x: bool,
    /// `put 1 card an opponent owns from exile into graveyard`: "Put a
    /// card an opponent owns from exile into that player's graveyard".
    pub process: u32,
    /// `remove 1 +1/+1 counter from creature you control`: the
    /// `remove_counters` from a creature the payer controls.
    pub remove_from_creature: bool,
    /// `remove 2 +1/+1 counters from among artifact you control`,
    /// `remove 6 counters from among creature you control`: the
    /// `remove_counters` from among the payer's matching permanents.
    pub remove_among: Option<Filter>,
    /// `remove 1 counter from a permanent you control`: "Remove a counter
    /// from a permanent you control" (Power Conduit), the same as `remove
    /// 1 counter from among permanent you control`; wording only.
    pub remove_from_one: bool,
    /// `sacrifice any number creature` (1): "sacrifice any number of
    /// creatures"; `may sacrifice any number Spirit` (2): "you may
    /// sacrifice any number of Spirits".
    pub sacrifice_any: u8,
    /// `remove X ki counters from this`: "Remove X ki counters from this
    /// creature", X the ability's.
    pub remove_x: bool,
    /// `sacrifice 3 artifact token with different names`: "Sacrifice three
    /// artifact tokens with different names".
    pub different_names: bool,
    /// `remove any number +1/+1 counters from this` (with `remove_x`):
    /// "Remove any number of +1/+1 counters from ~", the ability's X
    /// called "that many" in its effects. Wording only.
    pub remove_any: bool,
    /// `remove one or more +1/+1 counters from this` (with `remove_x` and
    /// `x_not_zero`): "Remove one or more +1/+1 counters from ~". Wording
    /// only.
    pub remove_one_or_more: bool,
    /// `remove all charge counters from this`: "Remove all charge
    /// counters from this artifact", the ability's X every counter of
    /// that kind on it (CR 602.2b), called "that much" in its effects and
    /// counted by `charge counters removed this way`.
    pub remove_all: bool,
    /// `{Q}`: the untap symbol.
    pub untap: bool,
    /// `mill 1 card`: "Mill a card" (CR 701.17a).
    pub mill: u32,
    /// `sacrifice green creature plus white creature plus blue creature`,
    /// `sacrifice this plus creature you control`: the other permanents
    /// the one sacrifice part takes ("Sacrifice a green creature, a white
    /// creature, and a blue creature", "Sacrifice this land and a creature
    /// you control"); with `sac_also_part`, a part of its own after a
    /// permanent part of another kind (`tap 2 untapped creature you
    /// control, sacrifice this`: "Tap two untapped creatures you control,
    /// Sacrifice this land").
    pub sac_also: Vec<Filter>,
    pub sac_also_part: bool,
    /// `exile top 10 cards of library`: "Exile the top ten cards of your
    /// library".
    pub exile_top: u32,
    /// `put 1 card from hand on top of library` (with `discard` 1): "Put a
    /// card from your hand on top of your library".
    pub hand_to_top: bool,
    /// `put this on bottom of library`: "Put this creature on the bottom
    /// of its owner's library".
    pub bottom_this: bool,
}

/// `behold Kithkin`: "behold a Kithkin" (CR 701.69a); `and exile`: "and
/// exile it"; `may` (a spell's additional cost): "you may behold a
/// Dragon", an optional additional cost.
#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::struct_excessive_bools)] // independent wording flags
pub struct Behold {
    pub filter: Filter,
    pub n: u32,
    pub exile: bool,
    pub optional: bool,
    /// `reveal Kithkin card`: "reveal a Kithkin card from your hand", a
    /// card from the hand only.
    pub reveal: bool,
    /// `reveal X red cards`: "Reveal X red cards from your hand", X the
    /// ability's.
    pub x: bool,
    /// `reveal blue card in hand`: "Reveal a blue card in your hand"
    /// (Dragon's Eye Savants) for "from your hand". Wording only.
    pub in_hand: bool,
    /// `choose or reveal creature`: "choose a creature you control or
    /// reveal a creature card from your hand" (`Behold::strongest`).
    pub choose: bool,
    /// `choose or warped exiled creature`: "choose a creature you control
    /// or a warped creature card you own in exile" (`Behold::warped`).
    pub warped: bool,
}

/// A cost exiling cards from the graveyard: `n` (or X) cards matching
/// `filter`.
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct ExileCards {
    pub n: u32,
    pub x: bool,
    pub filter: Option<Filter>,
    /// `exile top 3 black cards from graveyard`: "the top three black
    /// cards of your graveyard".
    pub top: bool,
    /// `exile any number black cards from graveyard with 15 symbols`:
    /// "Exile any number of black cards from your graveyard with fifteen
    /// or more black mana symbols among their mana costs" (Baron Helmut
    /// Zemo; `Cost::exile_pips`, of the filter's color); `n` is 0.
    pub pips: Option<u8>,
}

/// How "copy it" and "you may cast the copy" join (`Effect::CastCopy`).
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum CopyCastWording {
    /// "Copy it. You may cast the copy."
    #[default]
    Sentences,
    /// "Copy it, then you may cast the copy ..."
    Then,
    /// `copy those exiled cards`: "Copy those exiled cards. You may cast
    /// ..." (Baron Helmut Zemo: the cards the cost exiled); the recipient
    /// is `Those::Exiled`.
    ThoseExiledCards,
    /// `copy those cards`: "Copy those cards. You may cast ..." (Uldaros
    /// Theorix); the recipient is `Those::Exiled`.
    ThoseCards,
    /// `copy that card`: "Copy that card [X times]. You may cast ..."
    /// (Infinite Diversity, Mnemonic Deluge: the card the effect before
    /// exiled); the recipient is `Those::Exiled`.
    ThatCard,
    /// `create copy of this may cast`: "Create a copy of this card. You
    /// may cast the copy." (Q, Stacking the Deck's granted ability).
    Create,
}

/// How many of the copies `Effect::CastCopy` lets its controller cast.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum CopyMany {
    /// "You may cast the copy."
    #[default]
    One,
    /// `any number`: "You may cast any number of the copies."
    Any,
    /// `up to 3`: "You may cast up to three of the copies."
    UpTo(u8),
    /// `total mana value 6`: "You may cast any number of spells with
    /// total mana value 6 or less from among the copies."
    TotalMv(u8),
    /// `cast if able` (in place of `may cast`): "Cast the copies if able
    /// without paying their mana costs." (Spelltwine): each copy is cast
    /// that can be, without asking.
    Must,
}

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum CostItem {
    /// `exile 2 cards from graveyard`.
    ExileCards,
    RemoveCounters,
    PutCounters,
    /// `from graveyard`: activated from the graveyard (printed nowhere;
    /// the effect says "this card from your graveyard").
    FromGraveyard,
    /// `from exile`: activated from exile (printed nowhere).
    FromExile,
    Energy,
    Exile,
    Mana,
    Tap,
    /// `{Q}`.
    Untap,
    Sacrifice,
    Discard,
    Life,
    /// `reveal hand`: "reveal your hand".
    RevealHand,
    /// `reveal this`: "Reveal this card from your hand".
    RevealThis,
    /// `reveal this card`: "Reveal this card from your hand" on a creature
    /// card, for `reveal this`'s "this creature" (Sky Hussar).
    RevealThisCard,
    /// `blight 1`.
    Blight,
    /// `behold Kithkin`.
    Behold,
    /// `collect evidence 3`.
    Evidence,
    /// `forage`.
    Forage,
    /// `exert this`.
    Exert,
    /// `discard hand`.
    DiscardHand,
    /// `put 1 card an opponent owns from exile into graveyard`.
    Process,
    /// `reveal chosen type`: "Reveal the creature type you chose" (A
    /// Killer Among Us): the secret choice is shown to every player.
    RevealChosen,
    /// `mill 1 card`.
    Mill,
    /// `exile top 10 cards of library`.
    ExileTop,
    /// `put 1 card from hand on top of library`.
    HandToTop,
    /// `put this on bottom of library`.
    BottomThis,
    /// `sacrifice this` after a permanent part of another kind
    /// (`Cost::sac_also_part`).
    SacAlso,
}

#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::large_enum_variant)] // a syntax tree, not a hot structure
pub enum SacCost {
    This,
    Filter(Filter),
    /// `sacrifice granter`: "Sacrifice Blazing Torch", the Aura or
    /// Equipment granting the ability.
    Granter,
}

/// What a spell targets ("that targets you or a creature").
#[derive(Clone, Eq, PartialEq, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // each is one printed qualifier
pub struct Targeting {
    pub you: bool,
    pub player: bool,
    pub filter: Option<Filter>,
    /// `that targets an opponent [or ...]`: "an opponent".
    pub opponent: bool,
    /// `with single target`: "with a single target" (nothing else set);
    /// `that targets only single creature you control`: "that targets
    /// only a single creature you control".
    pub single: bool,
    /// `that targets one or more permanent`: "that targets one or more
    /// permanents" (Tiller of Flesh), the same as "a permanent". Wording
    /// only.
    pub one_or_more: bool,
    /// `spell if it has a single target`: "a spell, if it has a single
    /// target," (Captured by the Consulate): `single`, printed as an
    /// intervening "if" (the targets are fixed once cast). Wording only.
    pub if_has: bool,
}

/// The subtype name standing for every creature type in a `becomes`
/// (`Subtype::ALL_CREATURE_TYPES`, as `CardPool::subtype_name` names it):
/// "with vigilance and all creature types".
pub const EVERY_CREATURE_TYPE: &str = "(every creature type)";

/// The subtype a filter names for "outlaw" (CR 700.12): it compiles to
/// "Assassin, Mercenary, Pirate, Rogue, or Warlock".
pub const OUTLAW: &str = "outlaw";

/// The subtype a filter names for "historic" (CR 700.6): it compiles to
/// "artifact, legendary, or Saga".
pub const HISTORIC: &str = "historic";

/// The creature types "outlaw" stands for (CR 700.12).
pub const OUTLAW_TYPES: [&str; 5] = ["Assassin", "Mercenary", "Pirate", "Rogue", "Warlock"];

/// Which objects something applies to; see `antikythera_core::card::ObjFilter`.
#[derive(Clone, Eq, PartialEq, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // each is one printed qualifier
pub struct Filter {
    pub who: Option<Who>,
    pub types: Vec<CardType>,
    pub not_types: Vec<CardType>,
    pub supertypes: Vec<Supertype>,
    pub not_supertypes: Vec<Supertype>,
    pub colors: Option<Vec<Color>>,
    /// "nonblack": shares no color with these.
    pub not_colors: Vec<Color>,
    pub subtypes: Vec<String>,
    pub not_subtypes: Vec<String>,
    /// "with flying": has every one of these.
    pub keywords: Vec<Keyword>,
    /// "without flying": has none of these.
    pub not_keywords: Vec<Keyword>,
    pub relation: Relation,
    pub enchanted: bool,
    /// `enchanted permanent`: printed "enchanted permanent" whatever the
    /// Aura enchants (Song of Stupefaction, "Enchant creature or Vehicle").
    pub enchanted_permanent: bool,
    /// `paired` (`paired named`): "as long as this creature (~) is paired
    /// with another creature, both creatures ..." (soulbond, CR 702.95b);
    /// `Some(true)` names the card.
    pub paired: Option<bool>,
    /// `the chosen creature` as a static ability's subject: "The chosen
    /// creature gets +3/+3 and has flying." (Tyrannical Pitlord), what
    /// the source chose as it entered (`as this enters choose other
    /// creature you control`).
    pub chosen_linked: bool,
    pub no_abilities: bool,
    /// `who` is `Opponents`, written and printed "you don't control".
    pub dont_control: bool,
    /// `who` is `Opponents`, written and printed "your opponents control".
    pub your_opponents: bool,
    /// `who` is `Opponents`, written and printed "they control" after a
    /// recipient that is the opponents ("each opponent and each creature
    /// they control").
    pub they_control: bool,
    /// `who` is `Opponents`, written `that opponent controls` and printed
    /// "that player controls" in a `for each opponent,` sentence ("for
    /// each opponent, tap up to one target creature that player
    /// controls"): the game has one opponent.
    pub per_opponent: bool,
    /// Written `that player controls` and printed so in a `for each
    /// player,` sentence ("for each player, destroy up to one target
    /// creature that player controls"): targets controlled by different
    /// players, one for each player (the game has two).
    pub per_player: bool,
    /// `who` is `Opponents`, written and printed "defending player
    /// controls" (two players: the attacker's opponent).
    pub defending: bool,
    /// Written `all ...`; a static ability's subject then prints "All
    /// Sliver creatures" rather than "Sliver creatures".
    pub all: bool,
    /// Written `each ...` as a static ability's subject: it prints one at
    /// a time, "Each creature you control with a +1/+1 counter on it has
    /// trample".
    pub each: bool,
    /// `whenever land enters under opponent's control`: "Whenever a land
    /// enters under an opponent's control" (Tunnel Ignus), the filter's
    /// `who` printed after the verb. Wording only.
    pub enters_under: bool,
    /// `whenever permanent you control enters tapped`: "Whenever a
    /// permanent you control enters tapped" (Amulet of Vigor), the
    /// filter's `tapped` printed after the verb. Wording only.
    pub enters_tapped: bool,
    /// "artifact or enchantment": at least one of these types (written
    /// with `or`).
    pub any_types: Vec<CardType>,
    /// `target creature spell or planeswalker spell`: two `any_types`
    /// each printed with "spell" ("target creature spell or planeswalker
    /// spell", Subtlety). Wording only.
    pub spell_each: bool,
    /// `with power 2 or less`, `with toughness 4 or greater`, `with mana
    /// value 3 or less`.
    pub power: Option<(antikythera_core::card::Cmp, i16)>,
    pub toughness: Option<(antikythera_core::card::Cmp, i16)>,
    pub mana_value: Option<(antikythera_core::card::Cmp, u8)>,
    /// `multicolored`, `monocolored`, `colorless`.
    pub color_count: Option<antikythera_core::card::ColorCount>,
    /// `tapped` / `untapped`, `attacking`, `blocking`.
    pub tapped: Option<bool>,
    pub attacking: bool,
    pub blocking: bool,
    /// `damaged`: "that was dealt damage this turn".
    pub damaged: bool,
    /// `damaged` written `dealt damage this turn`: printed "creature dealt
    /// damage this turn" rather than "creature that was dealt damage this
    /// turn".
    pub damaged_short: bool,
    /// `that entered the battlefield this turn`: `status.entered_this_turn`
    /// printed in the long form (Oakhollow Village). Wording only.
    pub entered_long: bool,
    /// `put there from anywhere this turn`: `status.put_there_this_turn`
    /// printed "that was put there from anywhere this turn" rather than
    /// "that was put there this turn".
    pub put_there_anywhere: bool,
    /// `blocked` / `unblocked`, `with aura` / `without aura` ("enchanted
    /// permanent", "that isn't enchanted"), `that entered this turn`,
    /// `that dealt damage this turn`, `that blocked this turn`, `with mana
    /// value X` (`ObjFilter::status`).
    pub status: antikythera_core::card::StatusQuals,
    /// `with counters`: `status.counter` any kind, printed "with one or
    /// more counters on it" (Shadow Urchin) rather than "with a counter on
    /// it"; wording only.
    pub counter_many: bool,
    /// `with some counters`: `status.counter` any kind, printed "with
    /// counters on it" (Cleopatra, Exiled Pharaoh); wording only.
    pub counter_some: bool,
    /// How a `CounterQual::Without` prints: 0 `that doesn't have +1/+1
    /// counter` ("that doesn't have a +1/+1 counter on it"), 1 `without
    /// fate counter` ("without a fate counter on it", Oblivion Stone), 2
    /// `with no +1/+1 counters` ("with no +1/+1 counters on it",
    /// Hindervines). Wording only.
    pub counter_without: u8,
    /// `with cycling ability`: `status.has_cycling` printed "with a
    /// cycling ability" (Zenith Flare) rather than "with cycling"; wording
    /// only.
    pub cycling_ability: bool,
    /// `that isnt Kraken or Leviathan`: `not_subtypes` printed "that isn't
    /// a Kraken or Leviathan" after the noun (Summon: Leviathan) rather
    /// than "non-Kraken, non-Leviathan". Wording only.
    pub isnt_subtypes: bool,
    /// `except for Giant or Wizard or land` after the noun: `not_subtypes`,
    /// `not_types` and `nontoken` printed "except for Giants, Wizards, and
    /// lands" (Cyclone Summoner, Scourglass) rather than as negations
    /// before the noun; with `other_than_list`, `other than Werewolf or
    /// Wolf` printed "other than Werewolves and Wolves" (Moonmist).
    /// Wording only.
    pub except_for: bool,
    pub other_than_list: bool,
    /// `of chosen color early`: the choice printed right after the noun
    /// and its controller, before "with"/"without" qualities ("Creatures
    /// of the chosen color without flying", Teferi's Moat). Wording only.
    pub chosen_early: bool,
    /// `your opponents control early`: the controller printed right after
    /// the noun, before "with" qualities, in a group ("detain each nonland
    /// permanent your opponents control with mana value 4 or less",
    /// Lavinia of the Tenth). Wording only.
    pub control_early: bool,
    /// `target face-up exiled card`: "target face-up exiled card" (Pull
    /// from Eternity); a target card in exile is always face up
    /// (`Target::ExileCard`), so wording only. On such a target, `in_zone`
    /// (`target exiled card with flashback you own from exile`) prints
    /// "target card with flashback you own from exile" (Rootcoil Creeper).
    pub face_up: bool,
    /// `creature or Vehicle`: an alternative filter.
    pub or: Option<Box<Filter>>,
    /// `Knight or a Soldier`: the alternative written with its own article,
    /// printed so in a condition ("you control a Knight or a Soldier").
    /// Wording only.
    pub alt_article: bool,
    /// `land card or Elf card`: each side its own "card" noun ("a land
    /// card or Elf card"). Wording only.
    pub alt_card: bool,
    /// `that targets you or a permanent you control` (spells).
    pub targeting: Option<Box<Targeting>>,
    /// `of chosen type`, `of that type`, `of color of choice`: "of the
    /// chosen type" and kin (`ObjFilter::chosen`).
    pub chosen: Option<OfChosen>,
    /// `named this`, `not named this`, `with same name as target 1`,
    /// `that shares color with target 1` (`ObjFilter::same`).
    pub same: Option<SameRef>,
    /// `named "Keimi"`: "named Keimi", a token's name (CR 201.2; the
    /// token definition keyed so).
    pub named_card: Option<String>,
    /// `named this` written before the controller or place ("creatures
    /// named ~ on the battlefield", "creature named ~ you control") rather
    /// than after it ("creature you control named ~").
    pub named_first: bool,
    /// `with aura late`: "creatures you control that are enchanted"
    /// (`status.enchanted`, printed after the controller).
    pub enchanted_late: bool,
    /// `with Equipment late`: "attacking equipped creature" (`equipped`
    /// printed after "attacking"/"blocking" rather than before).
    pub equipped_late: bool,
    /// `attacking late`: "nonwhite attacking creature" (`attacking`
    /// printed after colors and negations rather than before).
    pub attacking_late: bool,
    /// `attached to this`, `attached to attached`, `attached to target 1`
    /// (`ObjFilter::attached_to`).
    pub attached_to: Option<AttachedRef>,
    /// `blocking this`, `blocked by this`, `blocked by it`, `blocking or
    /// blocked by this` (`ObjFilter::combat_with`).
    pub combat_with: Option<CombatRef>,
    /// `that player controls` / `from that player's graveyard` (the
    /// triggering player), `that target 1 player controls` (the 1st
    /// target's controller), all printed "that player" (`ObjFilter::that_player`).
    pub that_player: Option<antikythera_core::card::ThatPlayer>,
    /// With `that_player` a target (`target player controls`, `target
    /// opponent controls`): the target is an opponent.
    pub that_opponent: bool,
    /// With `that_player` a target: `from their graveyard`, the player
    /// targeted before ("their graveyard"), rather than `from target
    /// player's graveyard`, which declares it ("target player's
    /// graveyard").
    pub their: bool,
    /// `target card in a graveyard`: "card in a graveyard" rather than
    /// "from a graveyard" (Reenact the Crime). Wording only.
    pub in_zone: bool,
    /// `other than enchanted`: "other than enchanted creature"
    /// (`ObjFilter::not_attached`).
    pub not_attached: bool,
    /// `enchanted player controls`: "creatures enchanted player controls"
    /// on a Curse (`ObjFilter::enchanted_player`).
    pub enchanted_player: bool,
    /// `other than this`: "other than this creature", the relation
    /// `Other` worded after the noun (Weed-Pruner Poplar).
    pub other_than_this: bool,
    /// `other than granter`: "an artifact other than Dire Blunderbuss",
    /// not the Equipment granting the quoted ability.
    pub not_granter: bool,
    /// `with basic land type`: "a land card with a basic land type"
    /// (Nervous Gardener): compiled as a Plains, Island, Swamp, Mountain,
    /// or Forest.
    pub basic_land_type: bool,
    /// `with greatest power per player`: `status.greatest` printed "among
    /// creatures that player controls" rather than "they control" (each
    /// opponent's own, Crackling Doom). Wording only.
    pub greatest_per_player: bool,
    /// `with greatest power of all on battlefield`: `status.greatest_all`
    /// printed "a creature with the greatest power among creatures on the
    /// battlefield" in `you control` (Primal Empathy). Wording only.
    pub greatest_on_battlefield: bool,
    /// `controller of target creature controls`: the filter declared the
    /// creature target, printed "that creature's controller controls"
    /// (Weight of Spires).
    pub creature_controller: bool,

    /// `that doesn't have same name as token you control`: "that doesn't
    /// have the same name as a token you control" (`ObjFilter::name_unlike`).
    pub name_unlike: Option<Box<Filter>>,
    /// `with same name as legendary permanent you control`: "with the same
    /// name as a legendary permanent you control" (`ObjFilter::name_like`).
    pub name_like: Option<Box<Filter>>,
    /// `that has same name as card in your graveyard`: "that has the same
    /// name as ..." rather than "with the same name as ..." (Pyromancer
    /// Ascension; wording only).
    pub name_like_has: bool,
    /// How `status.unchosen` is worded: `unchosen` ("all other
    /// creatures"), `not chosen this way` ("all nonland permanents not
    /// chosen this way"), `except chosen this way` ("all creatures except
    /// creatures chosen this way").
    pub unchosen_wording: UnchosenWording,
    /// `static you and other Hero you control: has hexproof`: "you and
    /// other Heroes you control have hexproof" (Captain America,
    /// Super-Soldier): the controller has the hexproof or shroud too
    /// (`PlayerStaticKind::Hexproof`).
    pub and_you: bool,
    /// `static this and enchantment creature you control: has trample`:
    /// "Yuna and enchantment creatures you control have trample": the
    /// source too, as a second static ability.
    pub and_this: bool,
    /// `andor Villain or artifact`: its alternatives joined "and/or" as a
    /// trigger's subject ("Whenever another Villain and/or artifact you
    /// control enters"); wording only.
    pub and_or: bool,
    /// `andlist Pest or Bat or Spider`: its alternatives joined "and"
    /// after "each" ("put a +1/+1 counter on each Pest, Bat, and Spider
    /// you control"); wording only.
    pub and_list: bool,
    /// `orlist Ninja or Rogue creature you control`: in the plural, the
    /// alternatives joined "or" as adjectives of the shared type ("one or
    /// more Ninja or Rogue creatures you control", Prosperous Thief);
    /// wording only.
    pub or_list: bool,
    /// `thatare andor creature or Vehicle you control` in a count: "the
    /// number of permanents you control that are creatures and/or
    /// Vehicles" (Collision Course); wording only.
    pub that_are: bool,
    /// `every other creature`: a group printed with "all" as an effect's
    /// subject ("all other creatures get -2/-2"); otherwise as `all`.
    /// Wording only.
    pub all_word: bool,
    /// `each card exiled with it`: a `Recipient::ExiledWith` group printed
    /// "exiled with it" (Fear of Abduction). Wording only.
    pub exiled_it: bool,
    /// `those creatures` after a count of a group (`draw count each
    /// creature you control with +1/+1 counter cards; those creatures gain
    /// indestructible until end of turn`, Inspiring Call): the counted
    /// group again, printed "those creatures". Wording only.
    pub those: bool,
    /// `whenever a creature dies`: written with its article, a trigger's
    /// subject that could be the source prints so ("Whenever a creature
    /// dies") rather than "this creature or another creature". Wording
    /// only.
    pub article: bool,
    /// `creature with flying an opponent controls late`: who controls it
    /// printed after the qualities ("target creature with flying an
    /// opponent controls") rather than before them ("target creature an
    /// opponent controls with flying"). Wording only.
    pub control_late: bool,
    /// `with attached Communicator`: "with a Communicator attached to it"
    /// (Combadge; `StatusQuals::attached_sub`).
    pub attached_sub: Option<String>,
    /// `1/1 creature`: exactly that power and toughness (`power` and
    /// `toughness` both `Exactly`), printed before the noun ("Target 1/1
    /// creature gets +1/+2"). Wording only.
    pub pt_word: bool,
    /// `non-Faerie, nonland permanent`: a negated subtype written before a
    /// negated type prints first ("non-Faerie, nonland permanent",
    /// Nurturing Pixie) rather than after it. Wording only.
    pub subtype_neg_first: bool,
    /// `nontoken green creature`: "nontoken" or a negated supertype
    /// written before a color prints before it ("a nontoken green
    /// creature", "a nonlegendary green creature card") rather than after
    /// it ("a green nontoken creature"). Wording only.
    pub neg_before_color: bool,
    /// `static plural artifact you control: add subtype Food`: a static
    /// ability's subject printed plural even with a type it adds
    /// ("Artifacts you control are Foods in addition to their other
    /// types", Ragost) rather than one at a time ("Each artifact you
    /// control is a Food ..."). Wording only.
    pub plural: bool,
}

impl Filter {
    /// "Equip worthy {1}" (Mjölnir, Hammer of Thor): "A creature is worthy
    /// if it's a legendary non-Villain that's red and/or white", one you
    /// control.
    pub fn worthy() -> Filter {
        Filter {
            who: Some(Who::You),
            types: vec![CardType::Creature],
            supertypes: vec![Supertype::Legendary],
            not_subtypes: vec!["Villain".to_string()],
            colors: Some(vec![Color::Red, Color::White]),
            ..Filter::default()
        }
    }

    /// "Equip legendary creature {3}" (Blackblade Reforged, CR 702.6c): a
    /// legendary creature you control.
    pub fn equip_legendary() -> Filter {
        Filter {
            who: Some(Who::You),
            types: vec![CardType::Creature],
            supertypes: vec![Supertype::Legendary],
            ..Filter::default()
        }
    }

    /// "Equip creature token {1}" (Team Pennant, CR 702.6c): a creature
    /// token you control.
    pub fn equip_token() -> Filter {
        let mut f = Filter {
            who: Some(Who::You),
            types: vec![CardType::Creature],
            ..Filter::default()
        };
        f.status.token = Some(true);
        f
    }

    /// Anything you control: `if you controlled target 1, ...`.
    pub fn controlled_by_you() -> Filter {
        Filter {
            who: Some(Who::You),
            ..Filter::default()
        }
    }

    /// A permanent cast for its warp cost (CR 702.185): `if target 1
    /// warped, ...`.
    pub fn warped() -> Filter {
        Filter {
            status: antikythera_core::card::StatusQuals {
                warped: true,
                ..Default::default()
            },
            ..Filter::default()
        }
    }

    /// A spell cast for less mana than its mana value (CR 601.2h, 202.3):
    /// `if target 1 underpaid, ...` (Unravel).
    pub fn underpaid() -> Filter {
        Filter {
            status: antikythera_core::card::StatusQuals {
                underpaid: true,
                ..Default::default()
            },
            ..Filter::default()
        }
    }

    /// A battle its protector is `who` of (CR 310.8): `if an opponent
    /// protects target 1, ...`, `if you protect target 1, ...`.
    pub fn protected_by(who: Who) -> Filter {
        Filter {
            status: antikythera_core::card::StatusQuals {
                protector: Some(who),
                ..Default::default()
            },
            ..Filter::default()
        }
    }
}

/// How a search prints its filter's alternative.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum OrCard {
    /// One noun: "a basic Forest, Plains, or Island card".
    #[default]
    No,
    /// `card or Gate card`: "a basic land card or Gate card" (plural
    /// "basic land cards and/or Gate cards").
    Bare,
    /// `card or a Gate card`: "a basic land card or a Gate card".
    Article,
}

/// The rarer parts of a search (`Effect::Search::more`).
#[derive(Clone, Eq, PartialEq, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // independent wording flags
pub struct SearchMore {
    /// `search black card and green card and blue card ...`, `card named
    /// "X" and card named "Y"`: one card more for each, by its own filter
    /// and name ("a black card, a green card, and a blue card"; named
    /// cards join with "and/or").
    pub slots: Vec<(Filter, Option<String>)>,
    /// Which zones are searched beyond the library.
    pub zones: SearchZones,
    /// `with different names` (CR 201.2).
    pub different_names: bool,
    /// `to battlefield if land else hand`: "Put it onto the battlefield
    /// tapped if it's a land card. Otherwise, put it into your hand."
    pub split: Option<(Filter, antikythera_core::card::SearchTo)>,
    pub wording: SearchWording,
    /// How `different_names` prints: `with different names`, `that have
    /// different names`, `that each have different names`.
    pub names: NamesWording,
    /// `exactly 2 card`: "for exactly two cards" (the count, worded so).
    pub exactly: bool,
    /// `with different names that each have mana value X`: the filter's
    /// mana value printed after the names (Uncage the Menagerie).
    pub mana_value_last: bool,
    /// `to hand except 2 chosen by target opponent to graveyard`:
    /// "Target opponent chooses two of those cards. Put the chosen cards
    /// into your graveyard and the rest into your hand." (`chosen by
    /// opponent`: "An opponent chooses").
    pub pick: Option<(u32, Option<Recipient>, antikythera_core::card::SearchTo)>,
    /// `to battlefield tapped with 1 stun counter`: "puts it onto the
    /// battlefield tapped with a stun counter on it"; `with X additional
    /// +1/+1 counters` prints "additional" (the bool).
    pub counters: Option<(antikythera_core::card::CounterKind, Num, bool)>,
    /// `search Aura card andor Equipment card`: the slots joined with
    /// "and/or" ("an Aura card and/or an Equipment card", Axgard Armory).
    pub and_or: bool,
    /// `search library of target opponent creature card to battlefield
    /// that card then`: "Search target opponent's library for a creature
    /// card and put that card onto the battlefield under your control.
    /// Then that player shuffles." (Bribery): another player's library.
    pub library: Option<Recipient>,
    /// `to battlefield attached to this`: "put it onto the battlefield
    /// attached to this creature" (Boonweaver Giant, Bitterheart Witch).
    pub attach: Option<Recipient>,
    /// `to hand if you control Assassin else top`, `to hand if you
    /// control land named "Wastes" may battlefield tapped`: the found
    /// card goes to the first destination while the condition holds, the
    /// search's own otherwise; `may` makes the first a choice ("You may
    /// put that card onto the battlefield tapped if ...", Ruin in Their
    /// Wake). The destination stored is the one for the condition.
    pub split_cond: Option<(StaticCond, antikythera_core::card::SearchTo, bool)>,
}

/// How a search's "different names" prints.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum NamesWording {
    /// "with different names".
    #[default]
    With,
    /// "that have different names".
    ThatHave,
    /// "that each have different names".
    ThatEachHave,
}

/// The zones a search names beyond the library.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum SearchZones {
    /// The library (or `library or graveyard`, `Effect::Search::graveyard`).
    #[default]
    Library,
    /// `graveyard, hand, or library`: "your graveyard, hand, and/or
    /// library" (`graveyard, hand or library`: without the serial comma);
    /// the library is shuffled if it was searched.
    HandOr { comma: bool },
    /// `graveyard, hand, and library`: "your graveyard, hand, and library
    /// ..., then shuffle".
    HandAnd,
    /// `hand or library`: "your hand and/or library" (no graveyard); the
    /// library is shuffled if it was searched.
    HandLibrary,
    /// `library and graveyard`: "your library and graveyard ..., then
    /// shuffle" (Verdant Crescendo): both searched, the library always.
    LibraryAnd,
    /// `graveyard or library`: "your graveyard and/or library" (Arachnus
    /// Spinner); as `library or graveyard`, worded graveyard first.
    GraveyardLibrary,
    /// `library, hand, or graveyard`: "your library, hand, and/or
    /// graveyard" (Runed Crown); as `graveyard, hand, or library`.
    LibraryHandOr,
}

/// How a search's destination prints (wording only).
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum SearchWording {
    #[default]
    Plain,
    /// `short`: only "Search your library for a basic land card." The
    /// `instead` search after it prints the destination for both (Analyze
    /// the Pollen).
    Short,
    /// `sentence`: the destination as a sentence of its own, "Reveal that
    /// card, put it into your hand, then shuffle." (after an `instead`
    /// search; a search for several differently-filtered cards always
    /// prints so).
    Sentence,
    /// `of them`: "... and reveal them. Put one of them onto the
    /// battlefield tapped and the other into your hand, then shuffle."
    OfThem,
    /// `rest`: "..., reveal those cards, and put one onto the battlefield
    /// tapped and the rest into your hand. Then shuffle."
    Rest,
    /// `instead of 2`: in a trailing `instead` sentence, "search your
    /// library for up to three basic Forest cards instead of two" (the
    /// rest as the search before).
    InsteadOf(u32),
    /// `unshuffled`: no shuffle printed, "Search your library for a card
    /// and put that card into your hand." (an `instead` sentence after it
    /// ends "Then shuffle."; Increasing Ambition, From Father to Son).
    Unshuffled,
    /// `put instead`: in a trailing `instead` sentence, only the new
    /// destination, "put that card onto the battlefield instead"
    /// (Embermouth Sentinel); `put instead then` adds "Then shuffle.";
    /// `put instead of hand`: "put that card onto the battlefield instead
    /// of putting it into your hand" (before `instead if`, Caravan
    /// Vigil).
    PutInstead {
        then: bool,
        of: Option<antikythera_core::card::SearchTo>,
    },
    /// `repeat`: slots that differ from the first card only by mana value,
    /// "Search your library for an instant card with mana value 3, reveal
    /// it, and put it into your hand. Then repeat this process for instant
    /// cards with mana values 2 and 1. Then shuffle." (Firemind's
    /// Foresight).
    Repeat,
}

/// A filter's combat relation to the source, as printed.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum CombatRef {
    /// `blocking this`: "blocking this creature".
    BlockingThis,
    /// `blocking it`: "blocking it" (the source, named before).
    BlockingIt,
    /// `that's blocking it`: "that's blocking it" (Arc Spitter, Labyrinth
    /// Raptor; the same as `blocking it`).
    ThatsBlockingIt,
    /// `blocked by this`: "this creature is blocking".
    BlockedByThis,
    /// `blocked by it`: "it's blocking".
    BlockedByIt,
    /// `blocking or blocked by this`: "blocking or blocked by this
    /// creature".
    BlockingOrBlockedByThis,
    /// `blocking or blocked by it`: "blocking or blocked by it" (the
    /// source, named before: Steadfast Armasaur).
    BlockingOrBlockedByIt,
    /// `crewed it`: "that crewed it this turn" (CR 702.122).
    CrewedIt,
    /// `saddled it`: "that saddled it this turn" (CR 702.171).
    SaddledIt,
    /// `crewed by this`: "crewed by this creature this turn" (CR 702.122;
    /// a Vehicle the source crewed, Balthier and Fran).
    CrewedByThis,
}

/// What a filter's objects must be attached to.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum AttachedRef {
    /// `attached to this`: "attached to it" (the source).
    Source,
    /// `attached to attached` (or `enchanted creature`, `equipped
    /// creature`): "attached to it", the source's host.
    Host,
    /// `attached to target 1`: the target, "it" after its first mention.
    Target(usize),
    /// `attached to that target 1`: "attached to that creature".
    ThatTarget(usize),
    /// `attached to that creature`: the triggering object.
    TriggeringObject,
    /// `attached to you`: the controller, a player ("all Curses attached
    /// to you", Witchbane Orb).
    You,
}

/// A filter's relation to the source or a target.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum SameRef {
    /// `named this`: "named ~" (the card's own name, CR 201.4b).
    NamedThis,
    /// `not named this`: "not named ~".
    NotNamedThis,
    /// `with same name as target 1`: "with the same name as that creature".
    SameNameAs(usize),
    /// `that shares color with target 1`: "that shares a color with it".
    SharesColorWith(usize),
    /// `that share card type`, in the spec of a spell's first targets:
    /// "two target nonland permanents that share a card type" (each
    /// shares one with the first).
    ShareCardType,
    /// `that share permanent type`: "that share a permanent type" (Role
    /// Reversal; CR 110.4a, kindred isn't one).
    SharePermanentType,
    /// `that share creature type`: "that share a creature type" (with the
    /// first target).
    ShareCreatureType,
    /// `controlled by different players`: "two target creatures
    /// controlled by different players" (each controlled by a player
    /// other than the other's controller).
    DifferentControllers,
    /// `controlled by the same player`: "two target creatures controlled
    /// by the same player"; `with the same controller`: "another target
    /// creature with the same controller" (Bioshift).
    SameController,
    /// `controlled by the same opponent`: "two target creatures
    /// controlled by the same opponent" (the filter's `who` is opponent;
    /// not printed apart).
    SameOpponent,
    /// `with same controller`: "with the same controller" (as
    /// `SameController`, worded after a single target).
    WithSameController,
    /// `hexproof from its colors`: "hexproof from each of its colors"
    /// (Tam, Mindful First-Year): a source that shares a color with the
    /// object that has the ability (CR 702.11d, 105.2c: none if it is
    /// colorless). Only in `hexproof from`.
    ItsColors,
    /// `with lesser power`: "with lesser power" (than the source's power,
    /// as it is or last existed; mentor, CR 702.134a).
    LesserPower,
    /// `with greater power`: "with greater power" (than the source's;
    /// Okk's "a creature with greater power also attacks").
    GreaterPower,
    /// `with mana value at most this power`: "with mana value less than
    /// or equal to this creature's power" (the source's, as it is or last
    /// existed).
    ManaValueAtMostPower,
    /// `with lesser mana value`: "with lesser mana value" (than the object
    /// that triggered the ability, as it is or last existed).
    LesserManaValue,
    /// `with lesser mana value than died`: the same, printed "with lesser
    /// mana value than the creature that died" (Death's Oasis).
    LesserManaValueThanDied,
    /// `other than that creature`: "other than that creature" (the object
    /// that triggered the ability).
    NotTriggering,
    /// `with same name as exiled card`: "with the same name as the exiled
    /// card"; with `true`, `with same name as card exiled with this`:
    /// "... as a card exiled with this creature" (CR 607.2a: any card
    /// exiled with the source).
    ExiledName(bool),
    /// `that shares card type with exiled card`: "that shares a card type
    /// with the exiled card" (`card exiled with this`: "with a card exiled
    /// with this creature").
    ExiledType(bool),
    /// `that shares color with exiled card`: "that shares a color with the
    /// exiled card".
    ExiledColor(bool),
    /// `with same name as that spell`: "with the same name as that spell"
    /// (the object that triggered the ability, as it is or last existed).
    TriggeringName,
    /// `with same total power and toughness`: "with the same total power
    /// and toughness" (as the triggering object; Wild Pair).
    TriggeringTotalPt,
}

/// How a filter refers to a chosen color or type, as printed after the
/// rest of the filter.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum OfChosen {
    /// `of chosen color`: "of the chosen color".
    ChosenColor,
    /// `of chosen type`: "of the chosen type".
    ChosenType,
    /// `of that type`: "of that type" (after "Choose a creature type.").
    ThatType,
    /// `of that color`: "of that color".
    ThatColor,
    /// `of color of choice`: "of the color of your choice", chosen as the
    /// effect resolves.
    ColorOfChoice,
    /// `of creature type of choice`: "of the creature type of your
    /// choice".
    CreatureTypeOfChoice,
    /// `of chosen quality`: "with mana value of the chosen quality" (odd
    /// or even, chosen earlier).
    ChosenQuality,
    /// `with that name`: "with that name" (after "Choose a card name.").
    ThatName,
    /// `with chosen name`: "with the chosen name".
    ChosenName,
}

impl OfChosen {
    /// What an implied choice ("of the color of your choice") asks for.
    pub fn implied(self) -> Option<ChoiceKind> {
        match self {
            OfChosen::ColorOfChoice => Some(ChoiceKind::Color { except: None }),
            OfChosen::CreatureTypeOfChoice => Some(ChoiceKind::CreatureType { except: None }),
            _ => None,
        }
    }
}

impl Filter {
    /// Whose it is, on every alternative: "you control an Island or a
    /// Swamp" asks for your Island or your Swamp (as `ObjFilter::who`).
    pub fn set_who(&mut self, who: Option<Who>) {
        let mut side = Some(self);
        while let Some(f) = side {
            f.who = who;
            side = f.or.as_deref_mut();
        }
    }

    pub fn this() -> Self {
        Filter {
            relation: Relation::This,
            ..Default::default()
        }
    }

    pub fn enchanted() -> Self {
        Filter {
            enchanted: true,
            ..Default::default()
        }
    }

    pub fn creatures() -> Self {
        Filter {
            types: vec![CardType::Creature],
            ..Default::default()
        }
    }
}

/// What a spell or ability targets (one entry per "target").
#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::large_enum_variant)] // a syntax tree, not a hot structure
pub enum Target {
    Spec(TargetSpec),
    /// "target Assembly-Worker creature".
    CreatureOfSubtype(String),
    /// Any filter phrase: "target nonblack creature", "target creature an
    /// opponent controls".
    Filter(Filter),
    /// `target instant spell`: a spell matching the filter.
    Spell(Filter),
    /// `target spell or creature`, `target spell or permanent`: one target
    /// that is a spell or a permanent matching the filter (CR 115.1).
    SpellOr(Filter),
    /// `target creature or spell`, `another target creature or spell`:
    /// the same target as `SpellOr`, printed with the permanent first
    /// ("up to one other target creature or spell", Aang, Swift Savior).
    OrSpell(Filter),
    /// `target card from a graveyard`, `target instant card from your
    /// graveyard`: a card in a graveyard (whose: `Any`, `You`, `Opponents`).
    /// `graveyards`: `from graveyards` ("up to two target cards from
    /// graveyards"), which need not share a graveyard.
    GraveyardCard {
        filter: Filter,
        who: Who,
        graveyards: bool,
    },
    /// `target creature card exiled with this` (`linked`, CR 607.2a),
    /// `target exiled card with warp`, `target card you own in exile that
    /// has adventure`: a face-up card in exile (whose owner: `Any`, `You`,
    /// `Opponents`).
    ExileCard {
        filter: Filter,
        who: Who,
        linked: bool,
    },
    /// `target suspended card or nonland permanent`: "target nonland
    /// permanent or suspended card" (CR 702.62b), a permanent matching
    /// the filter or a suspended card.
    PermanentOrSuspended(Filter),
    /// `target battlefield or graveyard creature`: "target creature on
    /// the battlefield or creature card in a graveyard" (the core
    /// `PermanentOrGraveyard`).
    PermanentOrGraveyard(Filter),
    /// `target instant or sorcery card from your graveyard or exiled card
    /// with flashback you own` (Sorceress's Schemes): one target, a card in
    /// your graveyard matching `grave` or a face-up card you own in exile
    /// matching `exile` (the core `GraveyardOrExile`).
    GraveyardOrExile {
        grave: Filter,
        exile: Filter,
    },
    /// `up to 2 target creatures`: an optional target (CR 601.2c); the
    /// optional targets of an ability come last.
    UpTo(Box<Target>),
    /// `any target at random`, `target creature an opponent controls at
    /// random`: "any target chosen at random" (Goblin Test Pilot), picked
    /// at random as the ability is put on the stack (the core `Random`).
    Random(Box<Target>),
    /// `X target creatures`, `1 to 2 target creatures`, `any number of
    /// target creatures`: one target word naming a variable number of
    /// objects (CR 601.2c), at least `min` and at most `max` (any number
    /// if `None`); the last of an ability's targets.
    Many {
        target: Box<Target>,
        min: Num,
        max: Option<Num>,
        /// `... with total mana value 3 or less`: "up to three target
        /// creature cards with total mana value 3 or less" (CR 601.2c).
        total: Option<Num>,
        /// `... with different names`: "up to six target creature cards
        /// with different names" (CR 201.2).
        different: bool,
        /// `up to 1 target nonland card from your graveyard per card
        /// type`: "up to one target nonland card of each card type from
        /// your graveyard" (Uldaros Theorix), `max` 1 for each type.
        each_type: bool,
        /// `up to 1 target card from your graveyard per color`: "For each
        /// color, ... up to one target card of that color from your
        /// graveyard" (All Suns' Dawn), `max` 1 for each color.
        each_color: bool,
    },
}

impl Target {
    /// The target without its "up to" or count.
    pub fn base(&self) -> &Target {
        match self {
            Target::UpTo(t) | Target::Random(t) | Target::Many { target: t, .. } => t.base(),
            t => t,
        }
    }
}

/// What the searched player does for each card exiled from their hand
/// (`Effect::ExileChosenName`).
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum PerHand {
    Draw,
    /// The token's description, as `create` names it.
    Create(String),
}

/// What a player chooses: `color [except blue]`, `creature type [except
/// Wall]`, `land type` (all five basic land types) or `Plains or Island`.
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum ChoiceKind {
    Color {
        except: Option<Color>,
    },
    /// `card type except creature`: "a card type other than creature"; in
    /// `as this enters look at opponent's hand then choose ...`, `look`.
    CardType {
        except: Option<antikythera_core::card::CardType>,
        look: bool,
        /// `card type artifact or enchantment`: "Choose artifact or
        /// enchantment." (Season of Gathering): only these.
        only: Vec<antikythera_core::card::CardType>,
    },
    /// `colors of choice`: "the color or colors of your choice".
    Colors,
    CreatureType {
        except: Option<String>,
    },
    /// Basic land types, by the color they make; all five for "the basic
    /// land type of your choice".
    LandType(Vec<Color>),
    /// `"Khans" or "Dragons"`: one of these named options (the Sieges);
    /// abilities labeled with an option's name are the permanent's only
    /// while it was chosen.
    Named(Vec<String>),
    /// `card name`, `nonland card name`: "a card name", "a nonland card
    /// name" (CR 201.3).
    /// `look at opponent's hand then choose card name`: "look at an
    /// opponent's hand, then choose any card name" (`look`).
    CardName {
        nonland: bool,
        look: bool,
    },
    /// `creature card name`, `card name except basic land`: "a creature
    /// card name", "a card name other than a basic land card name".
    CardNameOf(antikythera_core::card::NameKind),
    /// `odd or even`: "odd or even" (Zero is even.), for `of chosen
    /// quality`.
    Parity,
    /// `creature type among Elemental, Elf, Faerie`: "Elemental, Elf, or
    /// Faerie" (at most eight).
    CreatureTypeIn(Vec<String>),
    /// `number between 0 and 10`: "a number between 0 and 10", for the
    /// count `chosen number`.
    Number {
        min: u8,
        max: u8,
    },
    /// `player`, `opponent`: "a player", "an opponent", for `chosen
    /// player`.
    Player {
        opponent: bool,
    },
    /// `other creature you control`: "another creature you control", for
    /// `the chosen creature`.
    OtherCreatureYouControl,
    /// `creature you control attach`: "a creature you control it could be
    /// attached to. If you do, it enters attached to that creature."
    /// (Grifter's Blade).
    CreatureYouControlAttach,
}

/// What `Ability::CardGrant` gives its cards (`GrantedWay`).
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum Granted {
    /// `flashback` ("has flashback. The flashback cost is equal to that
    /// card's mana cost."), `flashback {1}`.
    Flashback(Option<ManaCost>),
    /// `mayhem` ("has mayhem. The mayhem cost is equal to its mana
    /// cost."), `mayhem {1}{R}`.
    Mayhem(Option<ManaCost>),
    /// `warp {2}{R}`.
    Warp(ManaCost),
    /// `retrace` ("have retrace", in a graveyard).
    Retrace,
    /// `jump start` ("has jump-start", in a graveyard).
    JumpStart,
    /// `beam me up`, in a graveyard: "has beam me up. The beam me up cost
    /// is equal to that spell's mana cost. Scotty can't be beamed up to
    /// cast a spell this way." (Scotty, Miracle Worker).
    BeamMeUp,
    /// `foretell`, in a hand: "Each nonland card in your hand without
    /// foretell has foretell. Its foretell cost is equal to its mana cost
    /// reduced by {2}."
    Foretell,
    /// `sneak {3}{B}`, in a graveyard: "have sneak {3}{B}. You may cast
    /// creature spells from your graveyard using their sneak abilities."
    Sneak(ManaCost),
    /// `miracle {2}`.
    Miracle(ManaCost),
    /// An activated keyword ability, activated from the cards' zone:
    /// `slivercycling {3}`, `cycling {2}`, `unearth {2}`.
    Ability(Box<Ability>),
    /// `cast`, `cast by pay 3 life finality`, `cast by pay 1 life brief`,
    /// `play`, in a graveyard: "You may cast artifact spells from your
    /// graveyard by paying 3 life in addition to paying their other
    /// costs. If you cast a spell this way, that artifact enters with a
    /// finality counter on it.", "You may play cards from your graveyard."
    Cast(antikythera_core::card::GraveRider),
}

/// Whose activated abilities an `Ability::ActivationCost` changes
/// (`antikythera_core::card::AbilitySources`).
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum ActivationSources {
    /// `of <filter>`.
    Filter(Box<Filter>),
    /// Nothing written: every activated ability.
    Any,
    /// `of sources with chosen name`.
    ChosenName,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum Ability {
    /// A keyword printed among the abilities rather than first (a bridge
    /// land's "Indestructible" after "enters tapped").
    Keyword(Keyword),
    /// "{T}: Add {W} or {U}." One entry per choice.
    Mana(Vec<Mana>),
    /// "{T}, Sacrifice this artifact: Add one mana of any color."
    /// (`mana any, sacrifice this`).
    SacMana(Mana),
    /// `mana {C} only to cast instant or sorcery spell`: "{T}: Add {C}.
    /// Spend this mana only to cast an instant or sorcery spell." (CR
    /// 106.6). `mana {U} or {R} only to cast noncreature spell`: "{T}: Add
    /// {U} or {R}. Spend this mana only to cast a noncreature spell." (The
    /// Emperor of Palamecia), one ability per choice once compiled
    /// (`split_mana`).
    RestrictedMana {
        mana: Vec<Mana>,
        restriction: ManaRestriction,
    },
    /// `spend only black mana on x`: "Spend only black mana on X."
    XManaColor(Color),
    /// `spend only mana from basic land`: "Spend only mana produced by
    /// basic lands to cast this spell."; `... this way` after an
    /// alternative cost: "Spend only mana produced by Treasures to cast it
    /// this way." (`AbilityDef::SpendOnlyFrom`).
    SpendOnlyFrom {
        from: Filter,
        this_way: bool,
    },
    Enchant(Target),
    Spell {
        targets: Vec<Target>,
        effects: Vec<Sentence>,
    },
    Modal(Vec<Mode>),
    /// `choose one or both { mode: ... mode: ... }` (CR 700.2): two modes,
    /// either or both.
    ModalBoth(Vec<Mode>),
    /// `choose two { mode: ... }` (CR 700.2): two different modes.
    ModalTwo(Vec<Mode>),
    /// `choose one or more { ... }`, `choose up to 2 { ... }` (CR 700.2):
    /// a modal spell with another head.
    ModalOf(ModeHead, Vec<Mode>),
    /// `choose one or both if teamwork { ... }`, `choose one or both if
    /// may descended this turn { ... }`, `choose one or more if 4 card
    /// types in your graveyard { ... }` (CR 700.2): "Choose one. If this
    /// spell was cast using teamwork, choose both instead." (`may`: "you
    /// may choose both instead"), "... choose one or more instead.": a
    /// modal spell whose larger choice needs the condition as it is cast.
    /// `choose one or any number if kicked` is `more` printed "choose any
    /// number instead".
    ModalIf {
        more: bool,
        any_number: bool,
        /// `choose one or two if may ...`: "you may choose two instead"
        /// (Flame of Anor): one mode, or two different ones while the
        /// condition holds.
        two: bool,
        may: bool,
        cond: StaticCond,
        modes: Vec<Mode>,
    },
    /// `spree { mode {2}: ... mode {1}: ... }` (CR 702.172): one or more
    /// modes, each with an additional cost (at most three).
    Spree(Vec<(ManaCost, Mode)>),
    /// `tiered { mode "Thunder" {0}: ... mode "Thundara" {3}: ... }` (CR
    /// 702.183): choose exactly one mode and pay its additional cost; each
    /// mode is named.
    Tiered(Vec<(ManaCost, Mode)>),
    /// `equip abilities targeting this cost {2} less`: "Equip abilities
    /// you activate that target this creature cost {2} less to activate."
    /// With `equipment`, `equipment abilities targeting this cost {1}
    /// less`: "Activated abilities of Equipment you control that target
    /// this creature cost {1} less to activate." (Bladegraft Aspirant).
    EquipDiscount {
        n: u8,
        equipment: bool,
    },
    /// `pawprint 5 { mode 1: ... mode 2: ... mode 3: ... }` (CR 700.2i):
    /// "Choose up to five {P} worth of modes. You may choose the same mode
    /// more than once." with each mode's number of pawprints.
    Pawprint {
        limit: u8,
        modes: Vec<(u8, Mode)>,
    },
    /// `equip {3} or discard 1 card`: "Equip—Pay {3} or discard a card."
    /// (CR 702.6a): an equip ability for each cost, the player choosing
    /// which to activate.
    EquipOr {
        mana: ManaCost,
        other: Box<Cost>,
        targets: Vec<Target>,
    },
    /// `activated {3}, {T}, sacrifice artifact or discard nonland card:
    /// <effects>`: "{3}, {T}, Sacrifice an artifact or discard a nonland
    /// card: ..." (CR 602.1): an activated ability for each alternative of
    /// the cost's last part (`cost`, then `cost` with `other` in place of
    /// that part), the player choosing which to activate. The last part
    /// and `other` are each a sacrifice, a discard, or life.
    ActivatedOr {
        cost: Cost,
        other: Box<Cost>,
        targets: Vec<Target>,
        effects: Vec<Sentence>,
    },
    Activated {
        cost: Cost,
        targets: Vec<Target>,
        effects: Vec<Sentence>,
        /// Written as `equip {N}`; printed as "Equip {N}".
        equip: bool,
        /// Written as `cycling {N}`; printed as "Cycling {N}"; activated
        /// from the hand.
        cycling: bool,
    },
    Triggered {
        trigger: Trigger,
        condition: Option<TrigCond>,
        targets: Vec<Target>,
        effects: Vec<Sentence>,
        /// `triggered from graveyard ...`: works only while the card is
        /// in its owner's graveyard (CR 113.6k).
        from_graveyard: bool,
        /// `triggered from exile ...`: works only while the card is in
        /// exile (CR 113.6; a suspended card's abilities).
        from_exile: bool,

        /// `triggered once each turn ...` ("This ability triggers only
        /// once each turn."), `twice each turn`, `do once each turn` ("Do
        /// this only once each turn.").
        limit: antikythera_core::card::TurnLimit,
    },
    Replacement(Replacement),
    Static {
        filter: Filter,
        mods: Vec<Mod>,
        /// "As long as ..." (CR 611.3a).
        condition: Option<StaticCond>,
        /// The condition prints first ("As long as seven or more cards are
        /// in your graveyard, this creature gets +1/+1.") rather than last.
        cond_first: bool,
        /// Written `... if <cond>`: printed "<text> if <cond>." ("This
        /// creature can't be blocked if you've cast a historic spell this
        /// turn.") rather than "as long as".
        cond_if: bool,
        /// `... as long as <cond> otherwise -2/-2`: "Otherwise, it gets
        /// -2/-2." (CR 611.3a), what applies to the same objects while the
        /// condition doesn't hold. Empty without a condition.
        otherwise: Vec<Mod>,
        /// `static equipped: +1/+0 instead +3/+1 as long as <cond>`:
        /// "Equipped creature gets +1/+0. It gets +3/+1 instead as long as
        /// ..." (Mind Carver): `otherwise` printed first, `mods` after it
        /// with "instead" (CR 611.3a). The same two abilities as
        /// `otherwise`; wording only.
        instead: bool,
    },
    /// `enters as copy of creature`: "You may have ~ enter as a copy of
    /// any creature on the battlefield"; `enters tapped as copy of land`
    /// "enter tapped as a copy of any land on the battlefield" (Vesuva);
    /// `... of land card in graveyard` "any land card in a graveyard"
    /// (Echoing Deeps).
    EntersAsCopy(Filter, antikythera_core::card::EntersCopy),
    /// `if attacked this turn, enters as copy of creature`: "If you
    /// attacked this turn, you may have this creature enter as a copy of
    /// any creature on the battlefield." (Protean Raider): offered only
    /// while the condition holds as it enters (`EntersCopy::cond`).
    EntersAsCopyIf(Filter, antikythera_core::card::EntersCopy, StaticCond),
    /// `as this enters choose color`: "As this land enters, choose a
    /// color." (CR 614.12). `as it enters choose color except blue` is
    /// printed on the line before: "This land enters tapped. As it
    /// enters, choose a color other than blue."
    AsEntersChoose {
        kind: ChoiceKind,
        joined: bool,
    },
    /// `as this enters becomes choice 3/3 creature or 2/2 creature with
    /// flying or 1/6 creature with defender` ("As this creature enters,
    /// it becomes your choice of a 3/3 creature, a 2/2 creature with
    /// flying, or a 1/6 creature with defender.", CR 614.12): the
    /// controller chooses one as it enters, and the permanent has that
    /// base power and toughness, those types, and those keywords for as
    /// long as it stays on the battlefield. `in addition` prints "in
    /// addition to its other types".
    BecomesChoice {
        forms: Vec<ChoiceForm>,
        in_addition: bool,
        /// `as this enters flip coin becomes 5/2 creature with haste or
        /// 2/5 creature with defender`: "As this creature enters, flip a
        /// coin. If the coin comes up heads, this creature enters as a 5/2
        /// creature with haste. If it comes up tails, ..." (Molten Sentry):
        /// two forms, heads then tails, picked by the coin (no call).
        coin: bool,
    },
    /// `can't be blocked by Wall`, `can't be blocked except by creature
    /// with flying`, `can't be blocked by more than one creature`, `can
    /// block only creature with flying`, `can't block creature with
    /// flying`.
    BlockRule(BlockRule),
    /// `spells artifact you cast cost {1} less`: "Artifact spells you
    /// cast cost {1} less to cast." (CR 601.2f); `generic` above zero is
    /// "more". `whose` is `Any` for "Noncreature spells cost {1} more".
    CostChange {
        filter: Filter,
        whose: Who,
        generic: i32,
        /// `static during turns other than yours, spells you cast cost {1}
        /// less`: only while the condition holds, printed first.
        cond: Option<StaticCond>,
        /// `... cost {1} less count each creature you control with power 4
        /// or greater`: "... for each ...".
        per: Option<Num>,
        /// `spells first creature you cast cost {2} less`: "The first
        /// creature spell you cast each turn costs {2} less to cast."
        first: bool,
        /// `... cost {2} less and flash`: "... and can be cast as though it
        /// had flash" (with `first`).
        flash: bool,
        /// `spells you cast from graveyard cost {2} less`: "Spells you cast
        /// from your graveyard cost {2} less to cast." (`from hand`, `from
        /// exile`, `from other than hand`: "from anywhere other than your
        /// hand").
        from: antikythera_core::card::SpellFrom,
        /// `spells cost at least 3`: "each spell that would cost less than
        /// three mana to cast costs three mana to cast" (Trinisphere).
        floor: u8,
        /// `spells cost {3} more except controller turn`: "Each spell costs
        /// {3} more to cast except during its controller's turn."
        off_turn: bool,
        /// `spells you cast cost {W}{U}{B}{R}{G} less`: one mana of each of
        /// these colors less too (`CostChange::less_colors`).
        less_colors: antikythera_core::mana::ColorSet,
        /// `... cost {B}{R} less only colored`: "This effect reduces only the
        /// amount of colored mana you pay." (`CostChange::less_colored_only`).
        colored_only: bool,
        /// `... count each artifact you control by caster`: "Each artifact
        /// spell costs {1} more to cast for each artifact its controller
        /// controls." (Hum of the Radix): the count is the caster's.
        per_caster: bool,
        /// `... and abilities unless mana` (with `your opponents cast`):
        /// "... and abilities your opponents activate cost {1} more to
        /// activate unless they're mana abilities" (Tithe Taker): the same
        /// increase on their activated abilities, under the same condition.
        and_abilities: bool,
        /// `spells your opponents cast that target this cost {2} more`,
        /// `spells you cast cost {1} less for each target`: by the spell's
        /// targets (`CostChange::target`).
        target: Option<CostTarget>,
    },
    /// `spells white permanent you cast pay life for {W}`: "As an
    /// additional cost to cast white permanent spells, you may pay 2 life.
    /// Those spells cost {W} less to cast if you paid life this way. This
    /// effect reduces only the amount of white mana you pay." (Defiler of
    /// Faith); `pay life for each {B}` (`all`): "For each {B} in a cost,
    /// you may pay 2 life rather than pay that mana." (K'rrik).
    PayLifeFor {
        filter: Filter,
        color: antikythera_core::mana::Color,
        all: bool,
    },
    /// `spells instant or sorcery you cast have storm`, `spells you cast
    /// have delve`, `spells instant or sorcery you cast from hand have
    /// cascade`, `spells you cast have affinity for artifact`: what the
    /// controller's matching spells have (convoke, improvise, delve,
    /// cascade, storm, affinity).
    SpellsHave {
        filter: Filter,
        /// `from hand`, `from exile`, ... (`SpellFrom`): "... you cast from
        /// exile have convoke."
        from: antikythera_core::card::SpellFrom,
        /// `spells can't be countered`: everyone's spells ("Spells can't be
        /// countered."), with `uncounterable`; otherwise `You`.
        whose: Who,
        keywords: Vec<Keyword>,
        storm: bool,
        affinity: Option<Filter>,
        /// `spells you control can't be countered`: "Spells you control
        /// can't be countered." (no keywords then).
        uncounterable: bool,
        /// `spells planeswalker you cast have spend any color`: "You may
        /// spend mana as though it were mana of any color to cast
        /// planeswalker spells." (CR 609.4b; no keywords then); `spend any
        /// type can`: "You can spend mana of any type to cast creature
        /// spells." (`true`: that wording). `spells you cast have spend
        /// any color and abilities`: "You may spend mana as though it were
        /// mana of any color." (spells and activated abilities alike; the
        /// third field). `spells creature you cast have spend any color
        /// abilities only`: "You may spend mana as though it were mana of
        /// any color to activate abilities of creatures you control."
        /// (Agatha's Soul Cauldron: abilities only, the fourth field).
        spend: Option<(antikythera_core::card::SpendAs, bool, bool, bool)>,
        /// `spells instant or sorcery you control have lifelink`: written
        /// and printed "you control" rather than "you cast" (the spells on
        /// the stack: lifelink, deathtouch, wither, split second).
        control: bool,
        /// `... have conspire` (CR 702.78).
        conspire: bool,
        /// `... have casualty 1` (CR 702.153); 0 for none.
        casualty: u8,
        /// `... have ripple 4` (CR 702.60): "Spells you cast have ripple
        /// 4." (Thrumming Stone); 0 for none.
        ripple: u8,
        /// `... have replicate`: "... has replicate. The replicate cost is
        /// equal to its mana cost." (Djinn Illuminatus, CR 702.56).
        replicate: bool,
        /// `spells first you cast have cascade`: "The first spell you cast
        /// each turn has cascade." (Maelstrom Nexus): only a spell its
        /// caster cast no other matching spell before this turn.
        first: bool,
        /// `spells Lesson you control have lifelink joined` after `static
        /// Noble creature you control: has lifelink`: one sentence, "Noble
        /// creatures you control and Lesson spells you control have
        /// lifelink." (Lo and Li, Twin Tutors); wording only.
        joined: bool,
        /// `cards creature you own have flash`: "Creature cards you own
        /// that aren't on the battlefield have flash." (Teferi, Mage of
        /// Zhalfir); the grant of `spells creature you cast have flash`
        /// (the cards are cast by their owner; wording only).
        cards_own: bool,
    },
    /// `spells you cast have alternative cost {W}{U}{B}{R}{G}`: "You may
    /// pay {W}{U}{B}{R}{G} rather than pay the mana cost for spells you
    /// cast." (CR 118.9; `collect evidence 10`: "You may collect evidence
    /// 10 ..."); `spells you cast from exile have once alternative cost
    /// {0}`: "Once each turn, you may pay {0} rather than pay the mana cost
    /// for a spell you cast from exile." Mana and collect evidence only.
    SpellsAlt {
        filter: Filter,
        from: antikythera_core::card::SpellFrom,
        cost: Box<Cost>,
        once: bool,
    },
    /// `this spell costs {1} less count each artifact you control`: "This
    /// spell costs {1} less to cast for each artifact you control."
    SelfCost {
        per: u32,
        times: Num,
        /// `this spell costs {G} less count each green creature you
        /// control`: colored symbols of the reduction, taken off that many
        /// times each (CR 601.2f).
        colors: Vec<antikythera_core::mana::Color>,
        /// `max {5}`: "This effect can't reduce the amount of mana this
        /// spell costs by more than {5}." (Valiant Changeling); 0: no cap.
        max: u32,
    },
    /// `this spell costs {3} less if it targets tapped creature`, `... {2}
    /// more if it targets Dragon`.
    TargetCost {
        delta: i32,
        /// `this spell costs {1}{U} less if it targets ...`: the colored
        /// symbols of the reduction (one mana of each color).
        colors: Vec<antikythera_core::mana::Color>,
        filter: Filter,
        /// `if it targets spell creature`: "a creature spell"; `if it
        /// targets card creature with mana value 3 or less`: "a creature
        /// card with mana value 3 or less".
        noun: TargetNoun,
    },
    /// `this spell costs {3} less if creature died this turn`; `... as
    /// long as 4 card types in your graveyard` prints "as long as" (Drag
    /// to the Roots; wording only).
    CondCost {
        delta: i32,
        /// `this spell costs {2}{U} less if ...`: the colored symbols of
        /// the reduction (CR 601.2f: generic mana instead where the cost
        /// has too little of that color).
        colors: Vec<antikythera_core::mana::Color>,
        cond: StaticCond,
        as_long_as: bool,
        /// `this spell costs {6} less first if ...`: the condition printed
        /// first ("If you have 3 or less life, this spell costs {6} less to
        /// cast.", Avatar of Hope).
        first: bool,
        /// `this spell costs {1} less also if ...`: after another
        /// conditional reduction, a sentence of its own, "It also costs
        /// {1} less to cast if you control an enchantment." (Geistlight
        /// Snare; wording only).
        also: bool,
    },
    /// `affinity for artifact`: "Affinity for artifacts" (CR 702.41), this
    /// spell costs {1} less for each such permanent you control.
    Affinity(Filter),
    /// `protection from artifact`, `protection from everything`:
    /// "Protection from artifacts" (CR 702.16), a quality other than a
    /// color (those are keywords).
    Protection(Filter),
    /// `landwalk snow Forest`, `landwalk snow land`, `landwalk nonbasic
    /// land`: "Snow forestwalk", "Snow landwalk", "Nonbasic landwalk"
    /// (CR 702.14a): can't be blocked as long as the defending player
    /// controls a land the filter matches.
    Landwalk(Filter),
    /// `hexproof from black`, `hexproof from multicolored`, `hexproof from
    /// instant`: "Hexproof from black" (CR 702.11d).
    HexproofFrom(Filter),
    /// `untargetable by blue or black spells`, `untargetable by black or
    /// red spells your opponents control`, `untargetable by nongreen
    /// spells or abilities from nongreen sources`, `untargetable by
    /// abilities your opponents control`: "This creature can't be the
    /// target of ..." (CR 115.4; `AbilityDef::Untargetable`). `from` holds
    /// only colors (`colors`, or one `not_colors`).
    Untargetable {
        from: Filter,
        spells: bool,
        abilities: bool,
        opponents: bool,
    },
    /// `you have hexproof`, `you have shroud`, `opponents can't cast spells
    /// during your turn`, `additional land`, `additional land 2`,
    /// `additional land each player`: a static ability of the controller
    /// as a player; `as long as <condition>` after it is its condition
    /// ("As long as you control another Elf, you may play ...").
    PlayerStatic {
        kind: antikythera_core::card::PlayerStaticKind,
        cond: Option<StaticCond>,
    },
    /// `ban attacking you creature with flying`, `ban attacking you or
    /// planeswalkers creature with flying`: "Creatures with flying can't
    /// attack you [or planeswalkers you control]." (CR 508.1c;
    /// `PlayerStaticKind::CantAttackYou`).
    CantAttackYou {
        filter: Filter,
        planeswalkers: bool,
        /// `ban attacking you or blocking yours creature with flying`:
        /// "Creatures with flying can't attack you or block creatures you
        /// control." (Storm, Windrider).
        block_yours: bool,
        /// `ban blocking yours creature with flying`: "Creatures with
        /// flying can't block creatures you control." (Bower Passage):
        /// only the block (`block_yours` set too).
        block_only: bool,
    },
    /// `legend rule doesn't apply to Spider you control`: 'The "legend
    /// rule" doesn't apply to Spiders you control.' (CR 704.5j;
    /// `PlayerStaticKind::NoLegendRuleFor`).
    NoLegendRuleFor {
        filter: Filter,
    },
    /// `you may activate [the] loyalty abilities [of <filter> | of this |
    /// her] (twice each turn | any time instant [any turn])`, `you may
    /// activate equip abilities any time instant [during your turn]`
    /// (`PlayerStaticKind::ActivateRule`): "You may activate the loyalty
    /// abilities of planeswalkers you control twice each turn rather than
    /// only once.", "You may activate equip abilities any time you could
    /// cast an instant." `of` `None`: the source's own.
    /// `players can't untap more than 1 creature`, `opponents can't untap
    /// more than 2 permanent` (`PlayerStaticKind::UntapLimit`): "Players
    /// can't untap more than one creature during their untap steps."
    UntapLimit {
        players: antikythera_core::card::RulePlayers,
        n: u8,
        filter: Filter,
    },
    ActivateRule {
        class: antikythera_core::card::AbilityClass,
        of: Option<Filter>,
        twice: bool,
        your_turn: bool,
        wording: u8,
        cond: Option<StaticCond>,
    },
    /// `damage from this can't be prevented`, `combat damage from creature
    /// you control can't be prevented` (`PlayerStaticKind::Unpreventable`).
    Unpreventable {
        from: Option<Filter>,
        combat: bool,
    },
    /// `activated abilities of artifact you control cost {1} less min
    /// one`, `power-up abilities of other creature you control cost {3}
    /// less`: "Activated abilities of artifacts you control cost {1} less
    /// to activate. This effect can't reduce the mana in that cost to less
    /// than one mana." (`PlayerStaticKind::ActivationCost`);
    /// `activated abilities cost {2} more unless mana`, `abilities you
    /// activate cost {2} less unless mana min one`, `equip abilities you
    /// activate of other Equipment cost {1} less`, `activated abilities of
    /// sources with chosen name cost {2} more`, `loyalty abilities of
    /// planeswalker your opponents control cost {1} more`.
    ActivationCost {
        sources: ActivationSources,
        by: u8,
        more: bool,
        min_one: bool,
        class: antikythera_core::card::AbilityClass,
        activator: Option<antikythera_core::card::RulePlayers>,
        /// `... cost {1} less count where power min one`: `by` this many
        /// times ("cost {X} less to activate, where X is Agatha's power").
        per: Option<Num>,
        /// `equip costs you pay cost {1} less`: "Equip costs you pay cost
        /// {1} less." (Auriok Steelshaper), the same as `equip abilities
        /// you activate cost {1} less`; wording only.
        pay: bool,
    },
    /// `ban casting noncreature spell with mana value equal chosen
    /// number`: "Noncreature spells with mana value equal to the chosen
    /// number can't be cast." (`PlayerStaticKind::CantCast`).
    CantBeCast(Filter),
    /// `you can't cast noncreature spell`, `opponents can't cast spell
    /// with mana value 3 or less`: "You can't cast noncreature spells."
    /// (`PlayerStaticKind::CantCastBy`).
    CantCastBy {
        players: antikythera_core::card::RulePlayers,
        filter: Filter,
    },
    /// `each player can't cast more than one noncreature spell each turn`
    /// (Deafening Silence); `each player who has cast nonartifact spell
    /// this turn can't cast additional` ("Each player who has cast a
    /// nonartifact spell this turn can't cast additional nonartifact
    /// spells.", Ethersworn Canonist; `additional` is the wording)
    /// (`PlayerStaticKind::CastLimitOf`).
    CastLimitOf {
        players: antikythera_core::card::RulePlayers,
        filter: Filter,
        additional: bool,
    },
    /// `ban entering creature from graveyards and libraries`: "Creature
    /// cards in graveyards and libraries can't enter the battlefield."
    /// (`PlayerStaticKind::CantEnterFrom`).
    CantEnterFrom {
        filter: Filter,
        zones: antikythera_core::card::LockZones,
    },
    /// `ban casting from graveyards or libraries`, `ban casting
    /// noncreature from graveyards or exile`: "Players can't cast
    /// [noncreature] spells from graveyards or libraries."
    /// (`PlayerStaticKind::CantCastFrom`).
    CantCastFrom {
        filter: Filter,
        zones: antikythera_core::card::LockZones,
    },
    /// `opening hand`: "If this card is in your opening hand, you may begin
    /// the game with it on the battlefield." (CR 103.6a).
    OpeningHand,
    /// `plotting costs {2} less`: "Plotting cards from your hand costs {2}
    /// less." (CR 702.170a).
    PlotLess(u32),
    /// `dash costs {2} less`: "Dash costs you pay cost {2} less (as long
    /// as this creature is on the battlefield)." (Warbringer).
    DashLess(u32),
    /// `spells your opponents cast that target this cost 3 life more`:
    /// "Spells your opponents cast that target this creature cost an
    /// additional 3 life to cast." (CR 601.2f, 119.4).
    TargetedLife(u32),
    /// `attached only to creature with toughness 4 or greater`: "This
    /// Equipment can be attached only to a creature with toughness 4 or
    /// greater." (Gate Smasher; CR 301.5c).
    AttachOnly(Filter),
    /// `opening hand reveal first upkeep: ...`: "You may reveal this card
    /// from your opening hand. If you do, at the beginning of the first
    /// upkeep, ..." (the Chancellors); `your first upkeep` ("at the
    /// beginning of your first upkeep"), `your first main` ("at the
    /// beginning of your first main phase of the game"); `after` puts the
    /// time last ("If you do, scry 3 at the beginning of your first
    /// upkeep.").
    OpeningHandReveal {
        step: Step,
        whose: Who,
        after: bool,
        effects: Vec<Sentence>,
    },
    /// `trigger again another Elemental you control`: "If a triggered
    /// ability of another Elemental you control triggers, it triggers an
    /// additional time." (CR 603.2d); `trigger again permanent you control
    /// when artifact or creature enters`: "If an artifact or creature
    /// entering causes a triggered ability of a permanent you control to
    /// trigger, that ability triggers an additional time." (`enters the
    /// battlefield`: worded "entering the battlefield").
    TriggerAgain {
        filter: Filter,
        entering: Option<Filter>,
        battlefield: bool,
        /// `when creature dies`, `when creature you control attacks`: "If
        /// a creature dying causes ...", "If a creature you control
        /// attacking causes ...".
        cause: antikythera_core::card::TriggerCause,
        /// `trigger never permanent when creature enters`: "Creatures
        /// entering don't cause abilities to trigger." (Torpor Orb).
        suppress: bool,
        /// `as long as <condition>` last: "As long as you have an
        /// enduring story, if a triggered ability ..." (Bifur, Melodic
        /// Rider), judged for the source.
        condition: Option<Box<StaticCond>>,
        /// `trigger again equipped creature when creature dies and
        /// emblems you own`: 'Equipped creature has "If a creature dying
        /// causes a triggered ability of this creature or an emblem you
        /// own to trigger, that ability triggers an additional time."'
        /// (The Masamune).
        emblems: bool,
    },
    /// A keyword ability with a number or cost, printed as the keyword
    /// ("Bushido 2", "Echo {2}{R}") and compiled to what it stands for.
    Mechanic(Mechanic),
    /// `exert: effects`: "You may exert this creature as it attacks. When
    /// you do, [effects]." (CR 701.43). With targets ("When you do, target
    /// creature can't block this turn"), the effects are one `WhenYouDo`
    /// sentence holding them (see `exert_parts`): a reflexive trigger, its
    /// targets chosen once the creature is exerted (CR 603.12).
    Exert(Vec<Sentence>),
    /// `cumulative upkeep: an opponent gains 1 life`: "Cumulative
    /// upkeep—An opponent gains 1 life." (CR 702.24a, Wall of Shards): an
    /// upkeep cost that is an effect, done once for each age counter.
    CumulativeUpkeepDo(Vec<Sentence>),
    /// `as this enters: mill 4`, `as this enters if kicked: mill 4`: "As
    /// this creature enters, [if it was kicked,] mill four cards." (CR
    /// 614.1c, 614.12): effects done as the permanent enters, however it
    /// enters; `enters with 1 +1/+1 counter` among them
    /// (`Effect::EntersWith`) adds to what it enters with.
    AsEntersDo {
        cond: Option<StaticCond>,
        effects: Vec<Sentence>,
    },
    /// `enters under control of chosen opponent`: "This enchantment
    /// enters under the control of an opponent of your choice." (Captive
    /// Audience; CR 614.1c).
    EntersUnderOpponent,
    /// `enters tapped unless you control planeswalker`: "This land enters
    /// tapped unless you control a planeswalker." (CR 614.1d)
    EntersTappedUnless(StaticCond),
    /// `enters tapped unless reveal Mountain or Forest card`: "As this
    /// land enters, you may reveal a Mountain or Forest card from your
    /// hand. If you don't, this land enters tapped." (CR 614.12); `...
    /// card or you control Dragon`: "This land enters tapped unless you
    /// revealed a Dragon card this way or you control a Dragon."
    EntersTappedUnlessReveal {
        filter: Filter,
        or: Option<StaticCond>,
        /// `enters tapped unless behold Jace`: "As this land enters, you
        /// may behold a Jace. If you don't, this land enters tapped."
        behold: bool,
    },
    /// `enters tapped if not your turn`: "This creature enters tapped if
    /// it's not your turn." (the same replacement as `enters tapped unless
    /// your turn`, worded with "if").
    EntersTappedIfNotYourTurn,
    /// `enters tapped if x 2 or less`: "If X is 2 or less, this creature
    /// enters tapped." (the replacement "unless" the condition fails);
    /// after an `enters with` line, in its paragraph: "..., it enters
    /// tapped."
    EntersTappedIf(StaticCond),
    /// `enters with 1 +1/+1 counter if attacked this turn`: "This
    /// creature enters with a +1/+1 counter on it if you attacked this
    /// turn." (raid; CR 614.1c); `if spent 3 white, enters with 1 +1/+1
    /// counter` (`first`): "If at least three white mana was spent to cast
    /// this spell, this creature enters with a +1/+1 counter on it."
    /// (adamant). The condition is judged as it enters.
    EntersWithIf {
        n: u32,
        kind: CounterKind,
        cond: StaticCond,
        first: bool,
        /// `and 1 lifelink counter`: counters of a second kind ("two +1/+1
        /// counters and a lifelink counter", Dust Animus).
        more: Option<(u32, CounterKind)>,
    },
    /// `can't attack unless defending player controls Island`, `can't
    /// block unless ...`, `can't attack or block unless ...`.
    AttackUnless {
        cond: StaticCond,
        attack: bool,
        block: bool,
        /// `can't attack if ...`: "This creature can't attack if defending
        /// player controls an untapped land."
        negated: bool,
    },
    /// `tax attacking you {2}`, `tax attacking you or planeswalkers {1}`,
    /// `tax enchanted attack or block {3}`, `tax enchanted blocked {3}`:
    /// an attack or block tax (CR 508.1d, 509.1d). `generic` mana for
    /// each creature, times `per` (`{X} count each hand`: "{1} for each
    /// card in your hand"), while `cond` holds (`... as long as <cond>`).
    CombatTax {
        scope: antikythera_core::card::TaxScope,
        generic: u32,
        per: Option<Num>,
        cond: Option<StaticCond>,
    },
    /// `power-up again`: "Each power-up ability of permanents you control
    /// can be activated an additional time." (Wonder Man, Hollywood Hero).
    PowerUpAgain,
    /// `exhaust again`: "During your turn, as long as you haven't activated
    /// an exhaust ability this turn, you may activate exhaust abilities as
    /// though they haven't been activated." (Elvish Refueler).
    ExhaustAgain,
    /// `cant be sacrificed`, `cant be sacrificed token`: "This creature
    /// can't be sacrificed.", "This token can't be sacrificed." (CR
    /// 701.21; `token` is wording only, for a quoted ability granted to
    /// tokens).
    CantBeSacrificed {
        token: bool,
    },
    /// `you can't sacrifice Treasure token`: "You can't sacrifice Treasure
    /// tokens." (Quark, Humble Proprietor; CR 701.21a: only a permanent's
    /// controller sacrifices it, so it is "can't be sacrificed" given to
    /// the matching permanents its controller controls).
    YouCantSacrifice(Filter),
    /// `hand size none`, `hand size +1`, `hand size opponents -1`: "You
    /// have no maximum hand size.", "Your maximum hand size is increased
    /// by one.", "Each opponent's maximum hand size is reduced by one."
    HandSize {
        whose: Who,
        delta: Option<i32>,
        /// `hand size 8`: "Your maximum hand size is eight."
        set: bool,
    },
    /// `extra vote`: "While voting, you get an additional vote."; `extra
    /// vote may`: "While voting, you may vote an additional time." (CR
    /// 701.38d).
    ExtraVote {
        optional: bool,
    },
    /// `may look top`: "You may look at the top card of your library any
    /// time."; `may look face-down`: "You may look at face-down creatures
    /// you don't control any time." (`may look face-down opponents`:
    /// "... your opponents control ..."); `may look top face-down`, both
    /// in one sentence. Information only.
    MayLook {
        top: bool,
        face_down: bool,
        opponents: bool,
    },
    /// `play from top lands`: "You may play lands from the top of your
    /// library."; `play from top spells creature`: "You may cast creature
    /// spells from the top of your library."; `play from top lands and
    /// spells`: "You may play lands and cast spells ..."; `play from top
    /// once spells instant or sorcery`: "Once each turn, you may cast an
    /// instant or sorcery spell from the top of your library." (CR 601.3).
    PlayFromTop {
        lands: bool,
        spells: Option<Filter>,
        once: bool,
        /// The rest: `may look top and play from top ...`, `as long as
        /// <condition>`, `flash`, `pay life`, and the wording.
        more: TopMore,
    },
    /// `cast free from hand spells`: "You may cast spells from your hand
    /// without paying their mana costs." (Omniscience); `cast free spells
    /// Dragon`: "You may cast Dragon spells without paying their mana
    /// costs."; `... max count creature you control`: "spells with mana
    /// value less than or equal to the number of creatures you control";
    /// `cast free once your turns from hand spells instant or sorcery`:
    /// "Once during each of your turns, you may cast an instant or sorcery
    /// spell from your hand without paying its mana cost."; `cast free
    /// first each player spells`: "The first spell each player casts
    /// during each of their turns may be cast without paying its mana
    /// cost." (CR 118.9).
    CastFree {
        spells: Filter,
        from_hand: bool,
        max: Option<CountExpr>,
        limit: antikythera_core::card::FreeCastLimit,
    },
    /// `static each instant or sorcery card in your graveyard: has
    /// flashback`, `static artifact card or red creature card in your hand:
    /// has warp {2}{R}`, `static each Sliver card in each player's hand:
    /// has slivercycling {3}`, `static during your turn, each Lesson card
    /// in your graveyard: has flashback {1}`: cards in a hand or graveyard
    /// have a way to be cast or an ability (`CardGrant`, CR 113.6b).
    CardGrant {
        filter: Filter,
        zone: antikythera_core::state::Zone,
        players: bool,
        each: bool,
        grant: Granted,
        cond: Option<StaticCond>,
    },
    /// `play exiled spells`: "You may cast spells from among cards exiled
    /// with this creature."; `play exiled lands and spells` "You may play
    /// lands and cast spells from among ..."; `play exiled your turn lands
    /// and spells`: "During your turn, you may play cards exiled with
    /// this artifact."; `owned`: "cards you own exiled with ..." (CR
    /// 607.2a, 601.3).
    PlayExiled {
        lands: bool,
        spells: Option<Filter>,
        your_turn: bool,
        owned: bool,
        /// `may look exiled`: "You may look at cards exiled with this
        /// creature." (alone); `play exiled look lands and spells`: "You
        /// may look at the cards exiled with this enchantment, and you may
        /// play lands and cast spells from among those cards." (CR 406.3).
        look: bool,
        /// Riders, a condition, and wordings.
        more: PlayExiledMore,
    },
    /// `top revealed`: "Play with the top card of your library
    /// revealed."; `top revealed players`: "Players play with the top card
    /// of their libraries revealed."
    TopRevealed {
        players: bool,
        /// `hands revealed players`: "Players play with their hands
        /// revealed."
        hands: bool,
        /// `hands revealed opponents`: "Your opponents play with their
        /// hands revealed." (Telepathy).
        opponents: bool,
    },
    /// `as turned face up put 4 +1/+1 counters`: "As this creature is
    /// turned face up, put four +1/+1 counters on it." (CR 708.11);
    /// `as enters or turned face up put count where other creature you
    /// control +1/+1 counters` (`enters`): "As this creature enters or is
    /// turned face up, put X +1/+1 counters on it, where X is ...".
    AsTurnedFaceUp {
        enters: bool,
        kind: CounterKind,
        n: Num,
    },
    /// `crews using toughness`: "This creature crews Vehicles using its
    /// toughness rather than its power."; `saddles and crews plus 2`:
    /// "This creature saddles Mounts and crews Vehicles as though its
    /// power were 2 greater." (CR 702.122a, 702.171a).
    CrewsAs {
        saddles: bool,
        toughness: bool,
        plus: u32,
    },
    /// `station 4: flying` (CR 721.2): "4+ | Flying": as long as it has
    /// four or more charge counters it has the keywords, and with a P/T
    /// box (the card's `pt`) it is a creature (CR 721.2b).
    StationLevel {
        n: u32,
        keywords: Vec<Keyword>,
    },
    /// `level 2 {R}{G}`: a Class's level ability, "{R}{G}: Level 2" (CR
    /// 716.2a: activate only as a sorcery while it is level 1). The
    /// abilities after it, up to the next, are the ones it gains at that
    /// level.
    ClassLevel {
        level: u8,
        cost: ManaCost,
    },
    /// `levels 1 to 4 pt 2/2`, `levels 5 or more pt 5/5` (`max` `None`):
    /// a leveler card's level symbol and P/T box, "LEVEL 1-4" over "2/2"
    /// (CR 711.2): as long as it has that many level counters, it has that
    /// base power and toughness and the abilities after this line, up to
    /// the next.
    LevelBand {
        min: u32,
        max: Option<u32>,
        pt: (i32, i32),
    },
    /// `to solve you control 3 artifact`: a Case's "To solve — You
    /// control three or more artifacts." (CR 719.2a: at the beginning of
    /// its controller's end step, if the condition holds and it isn't
    /// solved, it becomes solved).
    ToSolve(StaticCond),
    /// `solved <ability>`: "Solved — <ability>" (CR 719.2b), an ability
    /// the Case has only once solved.
    Solved(Box<Ability>),
    /// `station 2: static other creature you control: +1/+1` (CR 721.2a):
    /// "2+ | Other creatures you control get +1/+1.": the ability works
    /// only while the permanent has that many charge counters (a static
    /// ability's condition, an activated ability's activation condition;
    /// a triggered ability triggers only then). It never makes the
    /// permanent a creature.
    StationAbility {
        n: u32,
        ability: Box<Ability>,
    },
    /// `protection doesn't remove this`: "This effect doesn't remove this
    /// Aura.", printed after the static ability before it.
    AuraStays,
    /// A line a two-player game makes moot (`TwoPlayerLine`).
    TwoPlayer(TwoPlayerLine),
    /// `damage isn't removed during cleanup`: "Damage isn't removed from
    /// this creature during cleanup steps." (CR 514.2).
    KeepsDamage,
    /// `deck any number`: "A deck can have any number of cards named ~."
    /// (CR 100.2a). A deck-building rule with no meaning in a game.
    DeckAnyNumber,
    /// `deck up to 9`: "A deck can have up to nine cards named ~."
    /// (Nazgûl; CR 100.2a). A deck-building rule with no meaning in a game.
    DeckUpTo(u32),
    /// `companion "Each nonland card in your starting deck has a different
    /// name."`: "Companion — ..." (CR 702.139a). A deck-building condition
    /// for a card kept outside the game; here the card is simply a card
    /// in the deck, so the line has no meaning in a game.
    Companion(String),
    /// `this spell can't be countered`: "This spell can't be countered."
    Uncounterable,
    /// `this spell can't be copied`: "This spell can't be copied."
    Uncopyable,
    /// `cast target tapped creature` (`... permanent`): "You can't choose
    /// an untapped creature as this spell's target as you cast it."
    /// (Enthralling Hold, Dream Leash; CR 601.2c): the Aura spell's target
    /// must be tapped as it is chosen, not as the spell resolves.
    CastTargetTapped {
        creature: bool,
    },
    /// `x at most players`: "X can't be greater than the number of
    /// players in the game." (Open the Way).
    XMaxPlayers,
    /// `if x 5 or more, this spell can't be countered and the damage can't
    /// be prevented`: "If X is 5 or more, this spell can't be countered and
    /// the damage can't be prevented." (Banefire); without the `and`
    /// clause, "this spell can't be countered" only (Exquisite Firecraft).
    UncounterableIf {
        cond: StaticCond,
        unpreventable: bool,
    },
    /// An ability word (CR 207.2c) printed before the ability: "Landfall —
    /// Whenever a land you control enters, ...". No rules meaning.
    Labeled {
        label: String,
        ability: Box<Ability>,
    },
    /// `during your turn replace damage to this: prevent`: "During your
    /// turn, prevent all damage that would be dealt to this creature." The
    /// ability applies only during its controller's turn.
    DuringYourTurn(Box<Ability>),
    /// `as this transforms: emblem "..."`: "As this creature transforms
    /// into Sephiroth, One-Winged Angel, you get an emblem with ..." (on
    /// the face it transforms into; no targets, no stack).
    AsTransforms(Vec<Sentence>),
}

/// An intervening "if" (CR 603.4): one of the engine's trigger conditions,
/// or a static condition ("if you control an artifact").
#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum TrigCond {
    Core(Condition),
    /// `if defender most life` after `whenever this attacks`: "Whenever
    /// this creature attacks the player with the most life or tied for
    /// most life" (Preacher of the Schism).
    DefenderMostLife,
    /// `if it underpaid` after a cast trigger: "if the amount of mana spent
    /// to cast it was less than its mana value" (Tokka & Rahzar, Terrible
    /// Twos; `StaticCondition::TriggerIs` with `StatusQuals::underpaid`).
    Underpaid,
    Static(StaticCond),
    /// `while <condition>` after an attack or block trigger: judged only as
    /// the event happens ("Whenever this creature attacks while you control
    /// two or more artifacts, ...").
    While(StaticCond),
    /// `while in graveyard` after a `triggered from graveyard` ability's
    /// trigger: "while this card is in your graveyard" (Furious
    /// Forebear). Wording only: such an ability works only from there.
    InGraveyard,
    /// `if in graveyard`: ", if this card is in your graveyard, you may
    /// return this card to your hand" (Auntie's Snitch). Wording only, as
    /// `InGraveyard`.
    InGraveyardIf,
    /// `if this creature in graveyard`: the same, printed ", if this
    /// creature is in your graveyard" (Genesis's older wording).
    InGraveyardIfCreature,
    /// `if in graveyard or on battlefield` after a `triggered from
    /// graveyard` ability's trigger: ", if Firemane Angel is in your
    /// graveyard or on the battlefield" (the card's name). The ability
    /// works from both zones (`Condition::AlsoOnBattlefield`).
    OrBattlefield,
    /// `only if on battlefield or in graveyard and <condition>` after a
    /// `triggered from graveyard` ability's trigger: the ability works
    /// from both zones, and from the graveyard only while the condition
    /// holds, judged as it triggers. Prints "This ability triggers only if
    /// Quakebringer is on the battlefield or if Quakebringer is in your
    /// graveyard and you control a Giant." after the effects.
    OrBattlefieldOnly(StaticCond),
    /// `if suspended` / `if exiled` after a `triggered from exile` ability's
    /// trigger: ", if this card is suspended" (`StaticCondition::
    /// SourceSuspended`, CR 702.62b), ", if this card is exiled"
    /// (`SourceExiled`). With `it` (`if suspended it`), the effects name the
    /// card "it" ("remove a time counter from it", Deep-Sea Kraken).
    ExileIf {
        suspended: bool,
        it: bool,
    },
    /// `while exiled` after a `triggered from exile` ability's trigger:
    /// "while it's exiled" (Aeon Chronicler). Wording only: such an
    /// ability works only from there.
    InExile,
    /// `if it had counter`, `if it had one or more counters`: the core
    /// `TriggerHadCounters` ("if it had counters on it") printed "if it had
    /// a counter on it" (Leader's Talent) or "if it had one or more
    /// counters on it" (Ambitious Augmenter).
    HadCounter {
        one_or_more: bool,
    },
    /// `if its power or toughness greater than this`: the core `Evolves`
    /// printed "if its power is greater than this creature's power or its
    /// toughness is greater than this creature's toughness" (Sharp-Eyed
    /// Rookie).
    Outstats,
    /// An intervening "if" on the triggering object as it is
    /// (`StaticCondition::TriggerIs`): `if it's creature` ("if it's a
    /// creature", Trail of Mystery), `if that creature is 1/1` (Sigil
    /// Captain), `if it has one or more oil counters` ("if it has one or
    /// more oil counters on it", Ichorplate Golem).
    ItIs(ItIs),
    /// `if that creature power or toughness greater than this`: the same,
    /// printed "if that creature has greater power or toughness than this
    /// creature" (Evolving Adaptive; evolve's reminder wording).
    OutstatsThat,
    /// `if its toughness was less than 1` (also `power`, `mana value`; `N
    /// or less`, `N or greater`): the triggering object as it last existed
    /// (`StaticCondition::TriggerIs`, Massacre Girl, Known Killer).
    ItsStat {
        stat: ItStat,
        cmp: antikythera_core::card::Cmp,
        /// `less than N`: printed so, the check "N-1 or less".
        less_than: bool,
        n: i16,
        /// `if its power is 2 or less` ("is"): the triggering object as it
        /// is, an attacker (Writ of Passage); wording only.
        present: bool,
    },
}

/// What `TrigCond::ItIs` asks of the triggering object.
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum ItIs {
    /// `if it's <filter>`.
    Filter(Box<Filter>),
    /// `if that creature is 1/1`.
    Pt(i16, i16),
    /// `if it has one or more <kind> counters`.
    HasCounters(CounterKind),
    /// `if that creature entered this turn`: "Whenever a creature you
    /// control deals combat damage to a player, if that creature entered
    /// this turn, draw a card." (Samut, Vizier of Naktamun): its
    /// timestamp is from this turn (`StatusQuals::entered_this_turn`).
    EnteredThisTurn,
}

/// What `TrigCond::ItsStat` compares.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum ItStat {
    Power,
    Toughness,
    ManaValue,
}

/// How `Recipient::OneExiledWith` names the source.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum ExiledWord {
    /// "exiled with this land".
    This,
    /// "exiled with it".
    It,
    /// "an exiled creature card used to craft The Grim Captain".
    Craft,
}

/// Craft's materials (`Mechanic::Craft`, CR 702.167a).
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct CraftMaterials {
    /// One material for each filter (`count` of each when there is one
    /// filter); none is any object ("one or more").
    pub filters: Vec<Filter>,
    /// How many of the single filter: `2 creature` is two.
    pub count: u8,
    /// "or more": any number more like the last.
    pub more: bool,
}

/// A keyword whose cost isn't mana alone (`Mechanic::KeywordCost`):
/// "Evoke—Exile a white card from your hand.", "Entwine—Sacrifice three
/// lands.", "Escalate—Discard a card.", "Freerunning—Return a blue
/// creature you control to its owner's hand."
#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub enum CostKeyword {
    Evoke,
    Entwine,
    Escalate,
    Freerunning,
    /// "Eternalize—{2}{W}{W}, Discard a card." (CR 702.129a, Sunscourge
    /// Champion): written `eternalize {2}{W}{W}, discard 1 card`.
    Eternalize,
    /// "Replicate—Pay {E}{E}{E}." (Reiterating Bolt): energy only.
    Replicate,
}

impl CostKeyword {
    /// The DSL word, `evoke`.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            CostKeyword::Evoke => "evoke",
            CostKeyword::Entwine => "entwine",
            CostKeyword::Escalate => "escalate",
            CostKeyword::Freerunning => "freerunning",
            CostKeyword::Eternalize => "eternalize",
            CostKeyword::Replicate => "replicate",
        }
    }

    /// The printed keyword, "Evoke".
    #[must_use]
    pub fn oracle(self) -> &'static str {
        match self {
            CostKeyword::Evoke => "Evoke",
            CostKeyword::Entwine => "Entwine",
            CostKeyword::Escalate => "Escalate",
            CostKeyword::Freerunning => "Freerunning",
            CostKeyword::Eternalize => "Eternalize",
            CostKeyword::Replicate => "Replicate",
        }
    }

    #[must_use]
    pub fn from_word(w: &str) -> Option<CostKeyword> {
        Some(match w {
            "evoke" => CostKeyword::Evoke,
            "entwine" => CostKeyword::Entwine,
            "escalate" => CostKeyword::Escalate,
            "freerunning" => CostKeyword::Freerunning,
            "eternalize" => CostKeyword::Eternalize,
            "replicate" => CostKeyword::Replicate,
            _ => return None,
        })
    }
}

/// Keyword abilities with a parameter (CR 702).
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum Mechanic {
    /// `evoke exile white card from hand`: "Evoke—Exile a white card from
    /// your hand." (CR 702.74a, Solitude), `entwine sacrifice 3 land`
    /// (CR 702.42a), `escalate discard 1 card` (CR 702.120a: once for
    /// each mode beyond the first), `freerunning return blue creature you
    /// control` (CR 702.173a): a keyword cost that isn't mana alone.
    KeywordCost(CostKeyword, Cost),
    /// CR 702.45: blocks or becomes blocked, +N/+N until end of turn.
    Bushido(u32),
    /// CR 702.46: dies, you may return a Spirit card with mana value N or
    /// less from your graveyard to your hand.
    Soulshift(u32),
    /// CR 702.130: becomes blocked, defending player loses N life.
    Afflict(u32),
    /// CR 702.189: `firebending 2`, `firebending count where power`:
    /// whenever it attacks, add N {R} that lasts until end of combat.
    Firebending(Num),
    /// `bushido count where attacking creature`: "~ has bushido X, where
    /// X is the number of attacking creatures." (Fumiko the Lowblood; CR
    /// 702.45a): X as the bushido ability resolves.
    BushidoX(Num),
    /// `soulshift count ...`: "Kodama of the Center Tree has soulshift X,
    /// where X is the number of Spirits you control." (CR 702.46; X
    /// counted as the trigger's target is chosen).
    SoulshiftX(Num),
    /// `bloodthirst x`: "Bloodthirst X" (CR 702.54c): it enters with X
    /// +1/+1 counters, X the damage dealt to your opponents this turn.
    BloodthirstX,
    /// `modular sunburst`: "Modular—Sunburst" (CR 702.43b): it enters with
    /// a +1/+1 counter for each color of mana spent to cast it, and has
    /// modular's dies trigger.
    ModularSunburst,
    /// CR 702.70: combat damage to a player gives that player N poison
    /// counters.
    Poisonous(u32),
    /// CR 702.68: attacks and isn't blocked, +N/+0 until end of turn.
    Frenzy(u32),
    /// CR 702.64: prevent N of each damage dealt to it.
    Absorb(u32),
    /// CR 702.39: attacks, you may have target creature defending player
    /// controls untap and block it if able.
    Provoke,
    /// CR 702.119: `emerge {6}{B}`: an alternative cost, sacrificing a
    /// creature, reduced by its mana value.
    Emerge(ManaCost),
    /// CR 702.94: `miracle {R}`: as it's drawn, the first card drawn this
    /// turn, it may be cast for this cost.
    Miracle(ManaCost),
    /// CR 702.76: `prowl {2}{U}`: an alternative cost, offered if you dealt
    /// combat damage to a player this turn with a creature of one of the
    /// card's creature types.
    Prowl(ManaCost),
    /// CR 702.120: `escalate {1}{W}`: "Pay this cost for each mode chosen
    /// beyond the first." On a `choose one or both` spell, the cost of
    /// choosing both.
    Escalate(ManaCost),
    /// CR 702.59: `recover {2}{B}`: "When a creature is put into your
    /// graveyard from the battlefield, you may pay [cost]. If you do,
    /// return this card from your graveyard to your hand. Otherwise, exile
    /// this card." (from the graveyard).
    Recover(ManaCost),
    /// CR 702.152: `blitz {3}{G}`, `blitz {2}{B}{B}, pay 2 life`: the
    /// card's alternative cost; the permanent has haste and "When this
    /// creature dies, draw a card" and is sacrificed at the beginning of
    /// the next end step.
    Blitz(Cost),
    /// CR 702.160: `prototype {2}{R} 3/2`: "Prototype {2}{R} — 3/2", cast
    /// with that mana cost, power, and toughness (and the cost's colors).
    Prototype(ManaCost, i32, i32),
    /// CR 702.87: `level up {2}`: "{2}: Put a level counter on this.
    /// Activate only as a sorcery."
    LevelUp(ManaCost),
    /// CR 702.32: `fading 3`: enters with N fade counters; "At the
    /// beginning of your upkeep, remove a fade counter from this
    /// permanent. If you can't, sacrifice the permanent."
    Fading(u32),
    /// CR 702.86: `annihilator 2`: "Whenever this creature attacks,
    /// defending player sacrifices N permanents."
    Annihilator(u32),
    /// CR 702.91: `battle cry`: "Whenever this creature attacks, each
    /// other attacking creature gets +1/+0 until end of turn."
    BattleCry,
    /// CR 702.23: `rampage 2`: "Whenever this creature becomes blocked,
    /// it gets +N/+N until end of turn for each creature blocking it
    /// beyond the first."
    Rampage(u32),
    /// CR 702.149: `training`: "Whenever this creature and at least one
    /// other creature with power greater than this creature's power
    /// attack, put a +1/+1 counter on this creature."
    Training,
    /// CR 702.163: `for mirrodin`: "When this Equipment enters, create a
    /// 2/2 red Rebel creature token, then attach this Equipment to it."
    ForMirrodin,
    /// CR 702.121: `melee`: "Whenever this creature attacks, it gets
    /// +1/+1 until end of turn for each opponent you attacked with a
    /// creature this combat."
    Melee,
    /// CR 702.105: `dethrone`: "Whenever this creature attacks the player
    /// with the most life or tied for most life, put a +1/+1 counter on
    /// this creature."
    Dethrone,
    /// CR 702.116: `myriad`: token copies attacking each opponent other
    /// than the defending player. The game's only opponent is the
    /// defending player, so it does nothing.
    Myriad,
    /// CR 702.164: combat damage to a player also gives N poison counters.
    Toxic(u32),
    /// CR 702.21: becomes the target of an opponent's spell or ability,
    /// counter it unless its controller pays.
    Ward(ManaCost),
    /// `ward pay 3 life`: "Ward—Pay 3 life." (CR 702.21a): counter it
    /// unless that player pays the life.
    WardCost(Cost),
    /// `ward pay count equal power life`, `ward get 5 poison counters`,
    /// `ward you get 2 poison counters`, `ward discard 1 card or {2}`:
    /// "Ward—Pay life equal to this creature's power.", "Ward—Get five
    /// poison counters.", "Ward—Discard a card or pay {2}." (CR 702.21a):
    /// counter it unless that player pays one of the alternatives.
    WardAlts(Vec<WardAlt>),
    /// CR 702.30: at your upkeep, if it came under your control since your
    /// last upkeep, sacrifice it unless you pay.
    Echo(ManaCost),
    /// `strive {2}{W}`: "Strive — This spell costs {2}{W} more to cast for
    /// each target beyond the first."
    Strive(ManaCost),
    /// `strive {W}{U} unlabeled`: "This spell costs {W}{U} more to cast for
    /// each target beyond the first." (Officious Interrogation): strive's
    /// rule without its keyword.
    StriveUnlabeled(ManaCost),
    /// `echo discard 1 card`: "Echo—Discard a card." (CR 702.30a).
    EchoCost(Cost),
    /// CR 702.84: from the graveyard as a sorcery: return it with haste,
    /// exile it at the next end step.
    Unearth(ManaCost),
    /// CR 702.27: an optional additional cost; the spell returns to its
    /// owner's hand as it resolves.
    Buyback(ManaCost),
    /// `buyback sacrifice land`: "Buyback—Sacrifice a land." (CR 702.27a).
    BuybackCost(Cost),
    /// CR 702.107: "{cost}, {T}: Put a +1/+1 counter on this creature.
    /// Activate only as a sorcery."
    Outlast(ManaCost),
    /// CR 702.122: "Tap any number of other untapped creatures you control
    /// with total power N or more: This Vehicle becomes an artifact
    /// creature until end of turn."
    Crew(u32),
    /// `crew 1, once`: "Crew 1. Activate only once each turn." (Luxurious
    /// Locomotive).
    CrewOnce(u32),
    /// CR 702.74: an alternative cost; sacrificed as it enters if evoked.
    Evoke(ManaCost),
    /// CR 702.35: cast for this cost as it's discarded.
    Madness(ManaCost),
    /// `mayhem {B}`: "Mayhem {B}": cast from the graveyard for this cost
    /// the turn it was discarded.
    Mayhem(ManaCost),
    /// CR 702.143: exiled for {2} on its owner's turn, cast later for this.
    Foretell(ManaCost),
    /// CR 702.190: `sneak {2}{W}`: during your declare blockers step, cast
    /// for this cost and an unblocked attacker returned to hand; the
    /// permanent enters tapped and attacking.
    Sneak(ManaCost),
    /// CR 702.180: `harmonize {4}{R}`: cast from the graveyard for this
    /// cost, tapping up to one untapped creature to reduce it by that
    /// creature's power; exiled as it leaves the stack.
    Harmonize(ManaCost),
    /// CR 702.188: `web slinging {W}`: cast for this cost, returning a
    /// tapped creature you control to its owner's hand.
    WebSlinging(ManaCost),
    /// CR 702.176: `impending 4 {1}{U}{U}`: cast for this cost, it enters
    /// with N time counters and isn't a creature while it has one; at
    /// the beginning of your end step a time counter is removed.
    Impending(u32, ManaCost),
    /// CR 702.174: `gift card`, `gift food`, `gift tapped fish`, `gift
    /// treasure`: "Gift a card" and kin.
    Gift(GiftKind),
    /// CR 702.170: `plot {2}{B}`: exiled from hand for this cost as a
    /// sorcery, cast free as a sorcery on a later turn.
    Plot(ManaCost),
    /// CR 702.62: `suspend 4 {1}{U}`.
    Suspend(u32, ManaCost),
    /// CR 702.42: `entwine {2}`: every mode of the "choose one" spell for
    /// this cost on top.
    Entwine(ManaCost),
    /// CR 702.138: `escape {W} exile 2`; `escape {3}{R} exile 4 worded`:
    /// "You may cast this card from your graveyard by paying {3}{R} and
    /// exiling four other cards from your graveyard rather than paying its
    /// mana cost." (Squee, Dubious Monarch: the escape rule, CR 702.138a,
    /// without the keyword's name).
    Escape(ManaCost, u32, bool),
    /// `escapes with 2 +1/+1 counters`.
    EscapesWith(u32),
    /// `escapes with 12 +1/+1 counters instead`: "It escapes with twelve
    /// +1/+1 counters on it instead." (Polukranos, Unchained), after the
    /// card's `enters with N +1/+1 counters`, which then applies only if
    /// it didn't escape.
    EscapesWithInstead(u32),
    /// `enters with choice flying counter or first strike counter`: "This
    /// creature enters with your choice of a flying counter or a first
    /// strike counter on it." (CR 614.1c); `true`: "escapes with ...".
    CounterChoice([CounterKind; 2], bool),
    /// `enters with choice two of menace counter or deathtouch counter or
    /// lifelink counter`: "This creature enters with your choice of two
    /// different counters on it from among menace, deathtouch, and
    /// lifelink." (Grimdancer).
    CounterChoiceTwo([CounterKind; 3]),
    /// `kicked with 2 +1/+1 counters [and first strike]`: "If this
    /// creature was kicked, it enters with two +1/+1 counters on it [and
    /// with first strike]." (CR 702.33c, 614.1c).
    /// `kicked with 2 +1/+1 counters [and 1 trample counter] [and haste]`.
    KickedWith(u32, Option<(u32, CounterKind)>, Vec<Keyword>),
    /// CR 702.43: `modular 2`.
    Modular(u32),
    /// CR 702.58: `graft 2`: enters with N +1/+1 counters; "Whenever
    /// another creature enters, if this permanent has a +1/+1 counter on
    /// it, you may move a +1/+1 counter from this permanent onto that
    /// creature."
    Graft(u32),
    /// CR 702.63: `vanishing 3`: enters with N time counters; "At the
    /// beginning of your upkeep, if this permanent has a time counter on
    /// it, remove a time counter from it", and as the last is removed, it
    /// is sacrificed. `vanishing` (0) has no entering counters (CR
    /// 702.63b).
    Vanishing(u32),
    /// CR 702.24: `cumulative upkeep {1}`.
    CumulativeUpkeep(ManaCost),
    /// `cumulative upkeep sacrifice creature`: "Cumulative upkeep—
    /// Sacrifice a creature." (life, discarded cards, sacrificed
    /// permanents, energy).
    CumulativeUpkeepCost(Cost),
    /// CR 702.54: enters with N +1/+1 counters if an opponent was dealt
    /// damage this turn.
    Bloodthirst(u32),
    /// CR 702.37: cast face down for {3}; turn face up for the cost.
    Morph(ManaCost),
    /// `morph pay 5 life`, `morph discard 1 card`, `morph return Bird you
    /// control`: "Morph—Pay 5 life." and kin (CR 702.37a: any cost).
    MorphCost(Cost),
    /// CR 702.37b: morph, and a +1/+1 counter as it turns face up.
    Megamorph(ManaCost),
    /// CR 702.168: morph with ward {2} while face down.
    Disguise(ManaCost),
    /// `disguise {5}{R} less count each graveyard instant or sorcery`:
    /// "Disguise {5}{R}. This cost is reduced by {1} for each instant and
    /// sorcery card in your graveyard." (Fugitive Codebreaker).
    DisguiseLess(ManaCost, Num),
    /// CR 702.49: `ninjutsu {1}{U}`: from the hand, return an unblocked
    /// attacker you control; this card enters tapped and attacking.
    Ninjutsu(ManaCost),
    /// CR 702.97: `scavenge {5}{G}`: exile it from your graveyard as a
    /// sorcery; +1/+1 counters equal to its power on target creature.
    Scavenge(ManaCost),
    /// CR 702.109: `dash {2}{R}`: an alternative cost; haste, and back to
    /// its owner's hand at the next end step.
    Dash(ManaCost),
    /// CR 702.185: `warp {1}{U}`: an alternative cost from the hand; the
    /// permanent is exiled at the next end step, and may be cast from
    /// exile on a later turn.
    Warp(ManaCost),
    /// `warp {B}, pay 2 life`: "Warp—{B}, Pay 2 life." (Timeline Culler;
    /// CR 119.4): the warp cost with life paid too.
    WarpLife(ManaCost, u32),
    /// `warp from graveyard`: "You may cast this card from your graveyard
    /// using its warp ability." (Timeline Culler; CR 601.3).
    WarpGraveyard,
    /// `blitz from graveyard`: "You may cast this card from your graveyard
    /// using its blitz ability." (Tenacious Underdog; CR 601.3).
    BlitzGraveyard,
    /// CR 702.103: `bestow {3}{W}`: an alternative cost; the spell is an
    /// Aura with enchant creature, a creature again once unattached.
    Bestow(ManaCost),
    /// CR 702.140: `mutate {3}{U}`: an alternative cost; the spell is a
    /// mutating creature spell targeting a non-Human creature you own,
    /// merging with it as it resolves.
    Mutate(ManaCost),
    /// `mutate from graveyard`: "You may cast this card from your
    /// graveyard using its mutate ability." (Brokkos, Apex of Forever).
    MutateGraveyard,
    /// Overload (CR 702.96): `overload {1}{U}`.
    Overload(ManaCost),
    /// CR 702.47: `splice {1}{R}`: splice onto Arcane; revealed from hand
    /// as an Arcane spell is cast, this paid too, its effects added.
    Splice(ManaCost),
    /// `splice sacrifice 2 Mountain`: splice onto Arcane with a cost
    /// other than mana ("Splice onto Arcane—Sacrifice two Mountains.").
    SpliceCost(Cost),
    /// `splice onto instant or sorcery {2}{U}`: "Splice onto instant or
    /// sorcery {2}{U}" (CR 702.47a; Everdream): spliced onto an instant or
    /// sorcery spell.
    SpliceInstantSorcery(ManaCost),
    /// CR 702.128: `embalm {W}`: exile it from your graveyard as a
    /// sorcery; a token copy that's a white Zombie with no mana cost.
    Embalm(ManaCost),
    /// CR 702.129: `eternalize {4}{U}{U}`: the same, a 4/4 black Zombie.
    Eternalize(ManaCost),
    /// CR 702.141: `encore {4}{B}`: exile it from your graveyard as a
    /// sorcery; for each opponent, a token copy that attacks that opponent
    /// this turn if able, with haste, sacrificed at the next end step.
    Encore(ManaCost),
    /// CR 702.167: `craft with artifact {2}{R}`: "{2}{R}, Exile this
    /// artifact, Exile another artifact you control or an artifact card
    /// from your graveyard: Return this card transformed under its owner's
    /// control. Craft only as a sorcery." The materials: `artifact` one,
    /// `2 creature` ("two creatures"), `1 or more Dinosaur` ("one or more
    /// Dinosaurs"), `1 or more` ("one or more": any other permanent or
    /// graveyard card), `Dinosaur and Merfolk and Pirate and Vampire` ("a
    /// Dinosaur, a Merfolk, a Pirate, and a Vampire", one of each).
    Craft(CraftMaterials, ManaCost),
    /// CR 702.165: `backup 1`: as it enters, N +1/+1 counters on target
    /// creature; another creature also gains the abilities written after
    /// this line until end of turn.
    Backup(u32),
    /// CR 702.175: `offspring {1}`: an optional additional cost; if paid,
    /// a 1/1 token copy as it enters.
    Offspring(ManaCost),
    /// CR 702.171: `saddle 2`: "Tap any number of other creatures you
    /// control with total power N or more: This Mount becomes saddled until
    /// end of turn. Saddle only as a sorcery."
    Saddle(u32),
    /// CR 702.166: `bargain`: "You may sacrifice an artifact, enchantment,
    /// or token as you cast this spell."
    Bargain,
    /// Conspire (CR 702.78).
    Conspire,
    /// CR 702.150: `compleated`: it enters with two fewer loyalty counters
    /// for each Phyrexian mana symbol paid with life.
    Compleated,
    /// `casualty 2` (CR 702.153): "As you cast this spell, you may
    /// sacrifice a creature with power N or greater. When you do, copy
    /// this spell."
    Casualty(u32),
    /// `dredge 2` (CR 702.52): "If you would draw a card, you may mill N
    /// cards instead. If you do, return this card from your graveyard to
    /// your hand."
    Dredge(u32),
    /// `storm` (CR 702.40): "When you cast this spell, copy it for each
    /// spell cast before it this turn."
    Storm,
    /// `gravestorm` (CR 702.69).
    Gravestorm,
    /// `awaken 3 {5}{B}` (CR 702.113): "Awaken 3—{5}{B}", an alternative
    /// cost; cast for it, also N +1/+1 counters on target land you
    /// control, which becomes a 0/0 Elemental creature with haste.
    Awaken(u32, ManaCost),
    /// `assist` (CR 702.132): "Another player can pay up to {N} of this
    /// spell's cost." The game's only other player is an opponent, who
    /// here never pays: the line has no effect.
    Assist,
    /// `enlist` (CR 702.154): as this creature attacks, you may tap a
    /// nonattacking creature you control without summoning sickness; it
    /// gets +X/+0 until end of turn, X that creature's power.
    Enlist,
    /// `replicate {U}` (CR 702.56): an additional cost paid any number of
    /// times; copied once for each.
    Replicate(ManaCost),
    /// `multikicker {1}{G}` (CR 702.33c): a kicker cost paid any number of
    /// times as the spell is cast.
    Multikicker(ManaCost),
    /// `soulbond` (CR 702.95): pairing as this creature or another
    /// creature its controller controls enters.
    Soulbond,
    /// `disturb {1}{U}` (CR 702.146): "You may cast this card transformed
    /// from your graveyard by paying [cost] rather than its mana cost."
    Disturb(ManaCost),
    /// `exiled instead of graveyard`: "If [this] would be put into a
    /// graveyard from anywhere, exile it instead." (a disturb card's back
    /// face).
    GraveyardExile,
    /// `transmute {1}{B}{B}` (CR 702.53): "{1}{B}{B}, Discard this card:
    /// Search your library for a card with the same mana value as the
    /// discarded card, reveal it, put it into your hand, then shuffle.
    /// Activate only as a sorcery."
    Transmute(ManaCost),
    /// `sunburst` (CR 702.44): enters with a +1/+1 counter (a creature
    /// card) or a charge counter (any other) for each color of mana spent
    /// to cast it.
    Sunburst,
    /// `teamwork 2`: "Teamwork 2 (As an additional cost to cast this
    /// spell, you may tap any number of creatures you control with total
    /// power 2 or more.)"
    Teamwork(u32),
    /// `ripple 4` (CR 702.60).
    Ripple(u32),
    /// CR 702.184: `station`: "Tap another untapped creature you control:
    /// Put a number of charge counters on this permanent equal to the
    /// tapped creature's power. Activate only as a sorcery."
    Station,
    /// CR 702.131: `ascend`: the city's blessing once you control ten or
    /// more permanents (a permanent's static ability; an instant's or
    /// sorcery's first effect).
    Ascend,
    /// CR 702.195: `storied`: an enduring story for the rest of the game
    /// once you control three or more artifacts, legendaries, and/or
    /// Sagas.
    Storied,
    /// CR 702.179: `start your engines`: "Start your engines!", a speed of
    /// 1 for a player who has none.
    StartYourEngines,
    /// `becomes day as this enters`: "If it's neither day nor night, it
    /// becomes day as this creature enters." (CR 731.1).
    BecomesDay,
    /// `daybound` (CR 702.145b), on a transforming card's front face: it
    /// becomes day if it's neither, it enters transformed at night, it
    /// transforms as it becomes night, and nothing else transforms it.
    Daybound,
    /// `nightbound` (CR 702.145e), on the back face: it transforms as it
    /// becomes day.
    Nightbound,
    /// `fabricate 1` (CR 702.123): when this enters, N +1/+1 counters on
    /// it or N 1/1 Servos.
    Fabricate(u32),
    /// `hideaway 4` (CR 702.75): when this enters, look at the top N
    /// cards of your library, exile one face down (linked to this), and
    /// put the rest on the bottom in a random order.
    Hideaway(u32),
    /// `evolve` (CR 702.100).
    Evolve,
    /// `increment` (CR 702.191): whenever you cast a spell, if the mana
    /// spent on it is greater than this creature's power or toughness, a
    /// +1/+1 counter on it.
    Increment,
    /// `renown 1` (CR 702.112).
    Renown(u32),
    /// `unleash` (CR 702.98): may enter with a +1/+1 counter; can't block
    /// as long as it has one.
    Unleash,
    /// `afterlife 1` (CR 702.135): when this dies, N 1/1 white and black
    /// Spirit tokens with flying.
    Afterlife(u32),
    /// `mobilize 2`, `mobilize count where graveyard creature` (CR
    /// 702.181): whenever this attacks, N tapped and attacking 1/1 red
    /// Warrior tokens, sacrificed at the beginning of the next end step.
    Mobilize(Num),
    /// `extort` (CR 702.101): whenever you cast a spell, you may pay
    /// {W/B}; if you do, each opponent loses 1 life and you gain that
    /// much life.
    Extort,
    /// `mentor` (CR 702.134): whenever this attacks, a +1/+1 counter on
    /// target attacking creature with lesser power.
    Mentor,
    /// `riot` (CR 702.136): enters with your choice of a +1/+1 counter or
    /// haste.
    Riot,
    /// `cleave {1}{U}: <effects>` (CR 702.148): the spell's alternative
    /// cost, cast for which the spell is these effects: the `spell` text
    /// with the words in square brackets removed. The `spell` line prints
    /// with the words it has beyond these in brackets.
    Cleave(ManaCost, Box<Ability>),
    /// `read ahead` (CR 702.155): a Saga that enters with a chosen number
    /// of lore counters, the chapters below it not triggering.
    ReadAhead,
    /// `champion Goblin` (CR 702.72): "Champion a Goblin": when it enters,
    /// sacrifice it unless you exile another Goblin you control; when it
    /// leaves the battlefield, the exiled card returns.
    Champion(Filter),
    /// `partner with "Jacob Frye"` (CR 702.124j): "Partner with Jacob
    /// Frye": when it enters, target player may search their library for
    /// a card with that name, reveal it, and put it into their hand.
    PartnerWith(String),
    /// `offering Goblin` (CR 702.48): "Goblin offering": cast any time an
    /// instant could be by sacrificing a Goblin, the cost reduced by its
    /// mana cost.
    Offering(Filter),
    /// `reconfigure {2}` (CR 702.151): "{2}: Attach to target creature you
    /// control; or unattach from a creature. Reconfigure only as a
    /// sorcery. While attached, this isn't a creature."
    Reconfigure(ManaCost),
    /// `haunt` (CR 702.55): "When this creature dies [this spell card is
    /// put into a graveyard after resolving], exile it haunting target
    /// creature."; its `when haunted dies` ability then watches that
    /// creature from exile.
    Haunt,
    /// `devour 2`, `devour artifact 1`, `devour land 3` (CR 702.82): as it
    /// enters, sacrifice any number of creatures (artifacts, lands); it
    /// enters with N +1/+1 counters for each.
    Devour(Option<antikythera_core::card::CardType>, u32),
    /// `amplify 1` (CR 702.38): as it enters, reveal any number of cards
    /// from your hand that share a creature type with it; N +1/+1 counters
    /// for each.
    Amplify(u32),
    /// `as this enters exile up to x creature card from your graveyard 3
    /// counters each` (Mimeoplasm, Revered One): "As Mimeoplasm enters,
    /// exile up to X creature cards from your graveyard. It enters with
    /// three +1/+1 counters on it for each creature card exiled this way."
    ExileEnters(antikythera_core::card::CardType, u32),
    /// `tribute 2` (CR 702.104): as it enters, an opponent of your choice
    /// may put N +1/+1 counters on it; `if tribute not paid` after.
    Tribute(u32),
    /// `living weapon` (CR 702.92): when this Equipment enters, a 0/0
    /// black Phyrexian Germ token, then attach this to it.
    LivingWeapon,
    /// `job select` (CR 702.182): when this Equipment enters, a 1/1
    /// colorless Hero token, then attach this to it.
    JobSelect,
    /// `retrace` (CR 702.81): cast from your graveyard by discarding a land
    /// card in addition to its other costs.
    Retrace,
    /// `jump-start` (CR 702.133): cast from your graveyard by discarding a
    /// card in addition to its other costs; then exiled.
    JumpStart,
    /// `beam me up {3}{G}` (Star Trek): cast from your graveyard for this
    /// cost and a creature you control returned to its owner's hand; then
    /// exiled.
    BeamMeUp(ManaCost),
    /// `surge {1}{R}` (CR 702.117): an alternative cost if you've cast
    /// another spell this turn.
    Surge(ManaCost),
    /// `freerunning {1}{B}` (CR 702.173): an alternative cost if an
    /// Assassin you controlled dealt combat damage to a player this turn.
    Freerunning(ManaCost),
    /// `spectacle {R}` (CR 702.137): an alternative cost if an opponent
    /// lost life this turn.
    Spectacle(ManaCost),
    /// `ingest` (CR 702.115): whenever this deals combat damage to a
    /// player, that player exiles the top card of their library.
    Ingest,
    /// `reinforce 1 {1}{R}` (CR 702.77): "Reinforce 1—{1}{R}", "{1}{R},
    /// Discard this card: Put a +1/+1 counter on target creature."
    /// `reinforce X {X}{W}{W}` (`None`): "Reinforce X—{X}{W}{W}", X
    /// counters, X the value announced for the cost (Swell of Courage).
    Reinforce(Option<u32>, ManaCost),
}

/// A blocking restriction on this creature.
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum BlockRule {
    NotBy(Filter),
    /// `can't block this: <filter>`: `NotBy` worded from the blockers'
    /// side, "Creatures with power less than the number of Islands you
    /// control can't block this creature." (Kraken of the Straits).
    NotByWorded(Filter),
    OnlyBy(Filter),
    AtMostOne,
    BlocksOnly(Filter),
    CantBlock(Filter),
    /// `can't be blocked by creature with lesser power`: "Creatures with
    /// power less than this creature's power can't block it."
    NotByLesserPower,
    /// `can't be blocked by creature with greater power`: "This creature
    /// can't be blocked by creatures with greater power."
    NotByGreaterPower,
    /// `can't be blocked by creature with greater power worded`:
    /// "Creatures with power greater than this creature's power can't
    /// block it." (Silumgar Assassin): `NotByGreaterPower`, wording only.
    NotByGreaterPowerWorded,
    /// `can't be blocked except by 3 or more creatures`.
    MinBlockers(u8),
    /// `can block shadow as though had shadow` ("can block creatures with
    /// shadow as though it had shadow"), `... as though didn't have
    /// shadow` ("... as though they didn't have shadow").
    BlocksShadow {
        had: bool,
    },
    /// `can block landwalk as though didn't have`: "can block creatures
    /// with landwalk abilities as though they didn't have those abilities".
    BlocksLandwalk,
    /// `can block an additional 7 creatures each combat`.
    BlocksAdditional(u8),
    /// `can block Dragon as though had reach`: "can block Dragons as
    /// though it had reach" (Dragon Hunter).
    BlocksAsReach(Filter),
}

/// How a graveyard-card condition is worded.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum GraveyardWording {
    /// "there are two or more creature cards in your graveyard".
    ThereAre,
    /// "you have four or more creature cards in your graveyard".
    YouHave,
    /// "there is a land card in your graveyard".
    ThereIs,
    /// "there's a Lesson card in your graveyard".
    Theres,
    /// "an artifact card is in your graveyard".
    IsIn,
    /// `8 cards are in your graveyard`: "eight or more cards are in your
    /// graveyard" (Sidequest: Card Collection).
    AreIn,
}

/// The rest of `Ability::PlayExiled`, written before `lands` / `spells`
/// (and the condition last).
#[derive(Clone, Eq, PartialEq, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // one per clause of the text
pub struct PlayExiledMore {
    /// `any type`: "Mana of any type can be spent to cast those spells."
    /// (", and mana of any type can be spent to cast that spell" with
    /// `the card`).
    pub any_type: bool,
    /// `any color`: "You may play cards exiled with this Class, and you may
    /// spend mana as though it were mana of any color to cast those
    /// spells." (Rogue Class; CR 609.4b).
    pub any_color: bool,
    /// `flash`: "During your turn, you may cast cards exiled with Azula and
    /// you may cast them as though they had flash."
    pub flash: bool,
    /// `finality`: "If you cast a spell this way, that creature enters with
    /// a finality counter on it."
    pub finality: bool,
    /// `pay life`: "If you cast a spell this way, pay life equal to its
    /// mana value rather than pay its mana cost." (Valgavoth).
    pub life: bool,
    /// `remove 3`: "... by removing three counters from among creatures
    /// you control in addition to paying their other costs" (Dawnhand
    /// Dissident); 0 for none.
    pub remove: u8,
    /// `the card`: "you may cast the exiled card" (spells only).
    pub the_card: bool,
    /// `once free this turn`: "Once each turn, you may cast a spell ...
    /// from among cards exiled with Maralen this turn without paying its
    /// mana cost." (Maralen, Fae Ascendant; each optional).
    pub once: bool,
    /// `once late`: "You may cast spells from among cards exiled with this
    /// enchantment. You can't cast more than one spell this way each
    /// turn." (Hedonist's Trove), the same as `once`; wording only.
    pub once_late: bool,
    pub free: bool,
    pub this_turn: bool,
    /// `if <condition>` last: "As long as <condition>, you may ...".
    pub condition: Option<Box<StaticCond>>,
    /// `with stash counter`: "... cards with stash counters on them from
    /// exile" rather than the cards exiled with the source
    /// (`PlayExiledMore::counter`); `not owned`: "cards you don't own".
    pub counter: Option<antikythera_core::card::CounterKind>,
    pub not_owned: bool,
}

/// A turn-log count (`TurnEvent`) the card language words by its own
/// phrase, as a condition (`StaticCond::Tally`: "three or more cards left
/// your graveyard this turn") and as a count (`CountExpr::Tally`: "the
/// number of times you descended this turn"). One row per kind: its words
/// in the card language, its noun phrase, and what it counts.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum Tally {
    /// "cards left your graveyard this turn".
    LeftGraveyard,
    /// "times you descended this turn" (CR 700.11).
    Descended,
    /// "lands that entered the battlefield under your control this turn".
    LandsEntered,
    /// "cards were put into exile this turn" (any player's).
    Exiled,
    /// "creature cards were put into graveyards from anywhere this turn".
    CreatureCardsToGraveyards,
    /// "creatures that were exiled under your opponents' control this turn".
    CreaturesExiledOpponents,
    /// "sources you controlled dealt damage this turn".
    DamageSources,
    /// "you've activated a loyalty ability this turn".
    LoyaltyActivated,
    /// "creatures attacked this turn" (any player's).
    CreaturesAttacked,
    /// "an opponent was dealt combat damage by a legendary creature this
    /// turn".
    LegendaryCombatDamaged,
    /// "cards were put into your graveyard from your library this turn".
    LibraryToGraveyard,
    /// "artifacts that were put into graveyards from the battlefield this
    /// turn" (any player's).
    ArtifactsToGraveyards,
    /// "red sources you controlled dealt 4 or more noncombat damage this
    /// turn" (in damage).
    RedNoncombatDamage,
    /// "dilemmas you've faced this turn".
    Dilemmas,
    /// "a permanent was returned to your hand from the battlefield this
    /// turn" (permanents you own).
    ReturnedToHand,
    /// "a permanent was put into your hand from the battlefield this turn"
    /// (Barrin, Tolarian Archmage): `ReturnedToHand` in other words.
    PutIntoHand,
    /// "the life your opponents have lost this turn" (together, in life).
    OpponentsLifeLost,
    /// "cards your opponents have drawn this turn" (together).
    OpponentsDrew,
    /// "an opponent has drawn four or more cards this turn" (any one
    /// opponent's; a condition).
    OpponentDrew,
    /// "an opponent cast two or more spells this turn" (any one
    /// opponent's; a condition).
    OpponentCast,
    /// "+1/+1 counters you've put on creatures under your control this
    /// turn" (in counters; Iridescent Hornbeetle).
    PlusCountersOnCreatures,
    /// "a creature or planeswalker an opponent controlled was dealt
    /// excess damage this turn" (Rith, Liberated Primeval; a condition).
    OpponentExcessDamaged,
    /// "you played a card from exile this turn" (Visions of Phyrexia; a
    /// condition, usually `didn't`).
    PlayedFromExile,
    /// "you've been dealt damage by two or more creatures this turn"
    /// (Inferno Trap; a condition).
    DamagedByCreatures,
    /// "a creature spell you cast this turn was countered by a spell or
    /// ability an opponent controlled" (Summoning Trap; a condition).
    CreatureSpellCountered,
    /// "a noncreature permanent under your control was destroyed this turn
    /// by a spell or ability an opponent controlled" (Cobra Trap; a
    /// condition).
    NoncreatureDestroyed,
}

impl Tally {
    pub const ALL: [Tally; 26] = [
        Tally::PlayedFromExile,
        Tally::DamagedByCreatures,
        Tally::CreatureSpellCountered,
        Tally::NoncreatureDestroyed,
        Tally::PlusCountersOnCreatures,
        Tally::OpponentExcessDamaged,
        Tally::OpponentsLifeLost,
        Tally::OpponentsDrew,
        Tally::OpponentDrew,
        Tally::OpponentCast,
        Tally::Dilemmas,
        Tally::ReturnedToHand,
        Tally::PutIntoHand,
        Tally::RedNoncombatDamage,
        Tally::ArtifactsToGraveyards,
        Tally::LegendaryCombatDamaged,
        Tally::LibraryToGraveyard,
        Tally::LeftGraveyard,
        Tally::Descended,
        Tally::LandsEntered,
        Tally::Exiled,
        Tally::CreatureCardsToGraveyards,
        Tally::CreaturesExiledOpponents,
        Tally::DamageSources,
        Tally::LoyaltyActivated,
        Tally::CreaturesAttacked,
    ];

    /// Its words in the card language, after the number of a condition
    /// (`3 cards left your graveyard this turn`) or as a count (`count
    /// each times descended this turn`).
    #[must_use]
    #[allow(clippy::too_many_lines)] // one entry per tally
    pub const fn words(self) -> &'static [&'static str] {
        match self {
            Tally::LeftGraveyard => &["cards", "left", "your", "graveyard", "this", "turn"],
            Tally::Descended => &["times", "descended", "this", "turn"],
            Tally::LandsEntered => &["lands", "entered", "this", "turn"],
            Tally::Exiled => &["cards", "exiled", "this", "turn"],
            Tally::CreatureCardsToGraveyards => {
                &["creature", "cards", "to", "graveyards", "this", "turn"]
            }
            Tally::CreaturesExiledOpponents => {
                &["creatures", "exiled", "under", "opponents", "this", "turn"]
            }
            Tally::DamageSources => &["sources", "dealt", "damage", "this", "turn"],
            Tally::LoyaltyActivated => &["loyalty", "abilities", "activated", "this", "turn"],
            Tally::CreaturesAttacked => &["creatures", "attacked", "this", "turn"],
            Tally::Dilemmas => &["dilemmas", "faced", "this", "turn"],
            Tally::ArtifactsToGraveyards => &[
                "artifacts",
                "to",
                "graveyards",
                "from",
                "battlefield",
                "this",
                "turn",
            ],
            Tally::LibraryToGraveyard => &[
                "cards",
                "from",
                "library",
                "to",
                "graveyard",
                "this",
                "turn",
            ],
            Tally::ReturnedToHand => &[
                "permanents",
                "returned",
                "to",
                "your",
                "hand",
                "this",
                "turn",
            ],
            Tally::PutIntoHand => &["permanents", "put", "into", "your", "hand", "this", "turn"],
            Tally::OpponentsLifeLost => &["life", "opponents", "lost", "this", "turn"],
            Tally::OpponentsDrew => &["cards", "opponents", "drew", "this", "turn"],
            Tally::OpponentDrew => &["cards", "opponent", "drew", "this", "turn"],
            Tally::OpponentCast => &["spells", "opponent", "cast", "this", "turn"],
            Tally::PlusCountersOnCreatures => &[
                "plus",
                "counters",
                "put",
                "on",
                "your",
                "creatures",
                "this",
                "turn",
            ],
            Tally::PlayedFromExile => &["cards", "played", "from", "exile", "this", "turn"],
            Tally::DamagedByCreatures => {
                &["creatures", "dealt", "damage", "to", "you", "this", "turn"]
            }
            Tally::CreatureSpellCountered => &[
                "creature",
                "spells",
                "countered",
                "by",
                "opponent",
                "this",
                "turn",
            ],
            Tally::NoncreatureDestroyed => &[
                "noncreature",
                "permanents",
                "destroyed",
                "by",
                "opponent",
                "this",
                "turn",
            ],
            Tally::OpponentExcessDamaged => &[
                "opponent",
                "creatures",
                "or",
                "planeswalkers",
                "dealt",
                "excess",
                "damage",
                "this",
                "turn",
            ],
            Tally::RedNoncombatDamage => &[
                "noncombat",
                "damage",
                "by",
                "red",
                "sources",
                "this",
                "turn",
            ],
            Tally::LegendaryCombatDamaged => &[
                "opponent",
                "dealt",
                "combat",
                "damage",
                "by",
                "legendary",
                "creature",
                "this",
                "turn",
            ],
        }
    }

    /// The turn count it reads.
    #[must_use]
    pub const fn count(self) -> antikythera_core::card::TurnCount {
        use antikythera_core::card::{TurnCount, TurnEvent as E, TurnWho as W};
        match self {
            Tally::LeftGraveyard => TurnCount::of(E::LeftGraveyard, W::You),
            Tally::Descended => TurnCount::of(E::Descended, W::You),
            Tally::LandsEntered => TurnCount::of(E::LandEntered, W::You),
            Tally::Exiled => TurnCount::of(E::Exiled, W::Anyone),
            Tally::CreatureCardsToGraveyards => {
                TurnCount::of(E::CreatureCardToGraveyard, W::Anyone)
            }
            Tally::CreaturesExiledOpponents => TurnCount::of(E::CreatureExiled, W::Opponents),
            Tally::DamageSources => TurnCount::of(E::DamageSource, W::You),
            Tally::LoyaltyActivated => TurnCount::of(E::LoyaltyActivated, W::You),
            Tally::CreaturesAttacked => TurnCount::of(E::Attacked, W::Anyone),
            Tally::LegendaryCombatDamaged => TurnCount::of(E::LegendaryCombatDamaged, W::Opponent),
            Tally::LibraryToGraveyard => TurnCount::of(E::LibraryToGraveyard, W::You),
            Tally::ArtifactsToGraveyards => TurnCount::of(E::ArtifactToGraveyard, W::Anyone),
            Tally::RedNoncombatDamage => TurnCount::of(E::RedNoncombatDamage, W::You),
            Tally::Dilemmas => TurnCount::of(E::Dilemmas, W::You),
            Tally::ReturnedToHand | Tally::PutIntoHand => TurnCount::of(E::ReturnedToHand, W::You),
            Tally::OpponentsLifeLost => TurnCount::of(E::LifeLost, W::Opponents),
            Tally::OpponentsDrew => TurnCount::of(E::Drew, W::Opponents),
            Tally::OpponentDrew => TurnCount::of(E::Drew, W::Opponent),
            Tally::OpponentCast => TurnCount::of(E::Cast, W::Opponent),
            Tally::PlusCountersOnCreatures => TurnCount::of(E::PlusCountersOnOwnCreatures, W::You),
            Tally::OpponentExcessDamaged => TurnCount::of(E::ExcessDamaged, W::Opponent),
            Tally::PlayedFromExile => TurnCount::of(E::PlayedFromExile, W::You),
            Tally::DamagedByCreatures => TurnCount::of(E::DamagedByCreature, W::You),
            Tally::CreatureSpellCountered => {
                TurnCount::of(E::CreatureSpellCounteredByOpponent, W::You)
            }
            Tally::NoncreatureDestroyed => TurnCount::of(E::NoncreatureDestroyedByOpponent, W::You),
        }
    }

    /// The tally that reads this turn count, if one does.
    #[must_use]
    pub fn of(c: &antikythera_core::card::TurnCount) -> Option<Tally> {
        (c.types.is_empty() && !c.other && c.filter.is_none())
            .then(|| Tally::ALL.into_iter().find(|t| t.count() == *c))
            .flatten()
    }
}

/// What an opponent did this turn (`StaticCond::OpponentDid`).
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum OppDid {
    /// "an opponent had two or more lands enter the battlefield under
    /// their control this turn" (with a filter).
    HadEnter,
    /// "an opponent cast a blue spell this turn" (with a filter).
    Cast,
    /// "an opponent gained life this turn".
    GainedLife,
    /// "an opponent drew three or more cards this turn".
    Drew,
    /// "an opponent had three or more cards put into their graveyard from
    /// anywhere this turn".
    CardsToGraveyard,
    /// "an opponent searched their library this turn".
    Searched,
}

/// What a conditional static ability checks.
#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::large_enum_variant)] // a syntax tree, not a hot structure
pub enum StaticCond {
    /// `7 cards in your graveyard`: "seven or more cards are in your
    /// graveyard" (threshold).
    CardsInGraveyard(u32),
    /// `7 cards in exile`: "there are seven or more cards in exile",
    /// every player's (not in a static ability's layers).
    CardsInExile(u32),
    /// `you have 7 cards in your graveyard`: `CardsInGraveyard` worded
    /// "you have seven or more cards in your graveyard" (Search for
    /// Azcanta). Wording only.
    YouHaveCardsInGraveyard(u32),
    /// `4 card types in your graveyard`: "there are four or more card
    /// types among cards in your graveyard" (delirium).
    CardTypesInGraveyard(u32),
    /// `you control 3 artifact`: "you control three or more artifacts";
    /// `you control Island`: "you control an Island".
    YouControl {
        filter: Filter,
        at_least: u32,
    },
    /// `team controls other Warrior`: "your team controls another
    /// Warrior" (Sickle Dancer). Outside a team game a player's team is
    /// that player alone (CR 810.1), so it is `you control`.
    TeamControls(Filter),
    /// `your turn`: "it's your turn"; `static during your turn, ...`
    /// prints "During your turn, ..." instead.
    YourTurn,
    /// `not your turn`: "it's not your turn"; `static during turns other
    /// than yours, ...` prints "During turns other than yours, ...".
    NotYourTurn,
    /// `not their turn`: "it's not their turn", the player the ability
    /// triggered for (Scytheclaw Raptor).
    NotTheirTurn,
    /// `target player life exactly 10` (after `if`): "target player has
    /// exactly 10 life", declaring the target (`n`); `that target 1 life
    /// 10 or less` checks a target already declared ("that player has 10
    /// or less life").
    TargetLife {
        n: usize,
        life: i32,
        cmp: antikythera_core::card::Cmp,
    },
    /// `target opponent more cards in hand than you` (after `if`): "target
    /// opponent has more cards in hand than you" (Balance of Power),
    /// declaring the target (`n`); the condition `that player more cards
    /// in hand than you` about it.
    TargetMoreHand {
        n: usize,
    },
    /// `they lost life this turn` (after `if`, with a target player
    /// declared): "they lost life this turn" (Thought-Stalker Warlock).
    TheyLostLife,
    /// `you won`: "If you won" after "Whenever you clash" (CR 701.23).
    WonClash,
    /// `you control greater mana value than that target 1 Villain`: "you
    /// control a Villain with greater mana value than that creature"
    /// (Evil's Thrall), judged as the effect resolves (`target` from 0).
    YouControlGreaterMv {
        filter: Filter,
        target: usize,
    },
    /// `it is attached to creature you control`: "it's attached to a
    /// creature you control" (the triggering object; Stolen Uniform).
    ItAttachedTo(Filter),
    /// `most life`: "you have the most life or are tied for most life"
    /// (no opponent has more life than you).
    MostLife,
    /// `attacker Rat`: "a Rat is attacking"; `attacker creature at you`:
    /// "a creature is attacking you".
    AttackerIs {
        filter: Filter,
        you: bool,
    },
    /// `cast during main phase`: "you cast this spell during your main
    /// phase" (judged as it was cast).
    CastDuringMain,
    /// `controlled Mount as cast`: "you controlled a Mount as you cast this
    /// spell".
    ControlledAsCast(Filter),
    /// `cast as spell number 2`: "it was the second spell you cast this
    /// turn" (Codespell Cleric): judged as the source was cast (its
    /// caster had cast exactly N - 1 spells this turn before it).
    CastAsNth(u32),
    /// Written `static during your turn, <filter>: ...`.
    DuringYourTurn,
    /// `attacking`, `enchanted`, `equipped`: "it's attacking" (the source).
    Attacking,
    Enchanted,
    Equipped,
    /// `monstrous`: "this creature is monstrous" (CR 701.37b).
    Monstrous,
    /// `renowned`: "it's renowned", "this creature is renowned" (CR
    /// 702.112b).
    Renowned,
    /// `suspected`: "it's suspected"; `not suspected`: "it's not
    /// suspected" (CR 701.60).
    Suspected(bool),
    /// `opponent life 10 or less`: "an opponent has 10 or less life".
    OpponentLifeAtMost(i32),
    /// `6 unspent mana`: "you have six or more unspent mana" (Ozai, the
    /// Phoenix King; CR 106.4).
    UnspentMana(u32),
    /// `a card exiled this turn`: `1 cards exiled this turn` worded "a
    /// card was put into exile this turn" (the Nightmare tokens of Ashiok,
    /// Wicked Manipulator). Wording only.
    ACardExiledThisTurn,
    /// `all four bent this turn`: "you've done all four this turn" after
    /// "Whenever you waterbend, earthbend, firebend, or airbend" (Avatar
    /// Aang): each of the four bending actions this turn.
    AllFourBent,
    /// `your life 30 or more`: "you have 30 or more life"; `your life
    /// total 5 or less`: "your life total is 5 or less" (The End; wording
    /// only).
    YourLife {
        n: i32,
        at_least: bool,
        total: bool,
    },
    /// `your life total less than 7`: "your life total is less than 7"
    /// (Elderscale Wurm; `YourLife` with 6 or less).
    YourLifeBelow(i32),
    /// `your life exactly 1`: "you have exactly 1 life".
    YourLifeExactly(i32),
    /// Your life total against your starting life total: `life above
    /// starting` ("your life total is greater than your starting life
    /// total"), `life at least starting` ("... greater than or equal to
    /// ..."), `life 10 above starting` ("your life total is at least 10
    /// greater than ..."), `life 7 more than starting` ("you have at least
    /// 7 life more than ..."), `life below starting` ("your life total is
    /// less than ..."). `wording` is 0 to 4 in that order.
    LifeVsStarting {
        at_least: i32,
        below: bool,
        wording: u8,
    },
    /// `life at most half starting`: "your life total is less than or
    /// equal to half your starting life total" (Cecil, Dark Knight).
    LifeAtMostHalfStarting,
    /// `player life 13 or less`: "a player has 13 or less life".
    AnyPlayerLifeAtMost(i32),
    /// `opponent poison 3 or more`: "an opponent has three or more poison
    /// counters" (corrupted).
    OpponentPoisonAtLeast(u32),
    /// `this has 4 or more oil counters`: "this creature has four or more
    /// oil counters on it"; `this has no arrowhead counters`: "there are
    /// no arrowhead counters on this artifact".
    SourceCounters {
        kind: CounterKind,
        n: u32,
        at_least: bool,
    },
    /// `this has 5 or more filibuster counters named`, `this has no hope
    /// counters named`: the same condition with the source named again
    /// after an effect that named it ("Then if this creature has five or
    /// more filibuster counters on it", Azor's Elocutors; "Then if this
    /// enchantment has no hope counters on it", Dawn of a New Age), where
    /// `SourceCounters` prints "it".
    SourceCountersNamed {
        kind: CounterKind,
        n: u32,
        at_least: bool,
    },
    /// `there are 3 or more brick counters on this`: "there are three or
    /// more brick counters on this artifact" (the same condition, worded
    /// from the counters).
    /// `this has fewer than 3 +1/+1 counters`: "this creature has fewer
    /// than three +1/+1 counters on it" (Runaway Steam-Kin); `this has
    /// exactly 4 +1/+1 counters` (`exact`): "it has exactly four +1/+1
    /// counters on it" (Ayara's Oathsworn).
    SourceCountersBound {
        kind: CounterKind,
        n: u32,
        exact: bool,
    },
    /// `there are 3 or more brick counters on this`: "there are three
    /// or more brick counters on this artifact" ("on it" once the effect
    /// has named the source; `on this named` names it again: "on
    /// Malcolm", Malcolm, Alluring Scoundrel).
    SourceCountersThere {
        kind: CounterKind,
        n: u32,
        named: bool,
    },
    /// `this has one or more +1/+1 counters`: "this creature has one or
    /// more +1/+1 counters on it" (Ingenious Prodigy; `1 or more` prints
    /// "a +1/+1 counter").
    SourceCountersOneOrMore(CounterKind),
    /// `this has fewer than 3 +1/+1 counters`: "this creature has fewer
    /// than three +1/+1 counters on it" (Runaway Steam-Kin); the
    /// `SourceCounters` condition `2 or fewer`, worded so.
    SourceCountersFewerThan {
        kind: CounterKind,
        n: u32,
    },
    /// `this has no charge counters on it`: "this enchantment has no
    /// charge counters on it" (Mana Bloom; `this has no charge counters`
    /// prints "there are no charge counters on this enchantment").
    SourceHasNoCounters(CounterKind),
    /// `this doesn't have flying counter`: "this creature doesn't have a
    /// flying counter on it" (Inventive Wingsmith; the same condition as
    /// `this has no flying counters`, worded from the source).
    SourceLacksCounter(CounterKind),
    /// `this has even counters`: "it has an even number of counters on
    /// it"; `odd`: "an odd number".
    SourceCounterParity(bool),
    /// `defending player controls Island`: "defending player controls an
    /// Island"; `at_least` 0, `defending player controls no Glimmer
    /// creature`: "... controls no Glimmer creatures".
    DefenderControls {
        filter: Filter,
        at_least: u32,
    },
    /// `on battlefield Mountain`, `on battlefield 5 Island`: "there is a
    /// Mountain on the battlefield", "there are five or more Islands on the
    /// battlefield".
    OnBattlefield {
        filter: Filter,
        at_least: u32,
    },
    /// `defending player poisoned`: "defending player is poisoned".
    DefenderPoisoned,
    /// `your life more than opponent`: "you have more life than an
    /// opponent".
    MoreLifeThanOpponent,
    /// `3 basic land types`: "there are three or more basic land types
    /// among lands you control" (domain, CR 305.6).
    BasicLandTypes(u32),
    /// `you don't control legendary creature`: "you don't control a
    /// legendary creature" (`YouControlNone` worded so).
    YouDontControl(Filter),
    /// `at least 2 other creatures attack` ("... block"), `black or green
    /// creature also attacks`: of "can't attack unless".
    OthersInCombat {
        filter: Filter,
        at_least: u32,
        also: bool,
        block: bool,
    },
    /// `you control more creatures than defending player` (or `attacking
    /// player`).
    MoreCreaturesThanOpponent {
        attacking: bool,
    },
    /// `you control no untapped land`.
    YouControlNone(Filter),
    /// `your opponents control no permanent with bounty counter`: "your
    /// opponents control no permanents with bounty counters on them"
    /// (Chevill, Bane of Monsters).
    OpponentsControlNone(Filter),
    /// `a player controls no creature`: "a player controls no creatures"
    /// (any player, you included; Sothera, the Supervoid).
    PlayerControlsNone(Filter),
    /// `entered 3 artifact this turn`: "three or more artifacts entered the
    /// battlefield under your control this turn" (judged as they are or
    /// last existed).
    EnteredAtLeast {
        filter: Filter,
        n: u32,
        /// `had 2 creature enter this turn`: "you had two or more creatures
        /// enter the battlefield under your control this turn" (Park
        /// Heights Pegasus); wording only.
        had: bool,
    },
    /// `you control 1 or more Egg`: "you control one or more Eggs" (the
    /// same condition as `you control Egg`).
    YouControlOneOrMore(Filter),
    /// `you control at most 2 other land`: "you control two or fewer other
    /// lands".
    YouControlAtMost {
        filter: Filter,
        n: u32,
    },
    /// `you control exactly 13 permanent`: "you control exactly thirteen
    /// permanents" (Stensia Uprising): at least and at most N.
    YouControlExactly {
        filter: Filter,
        n: u32,
    },
    /// `player discarded this turn`: "a player discarded a card this
    /// turn" (you or any one opponent).
    PlayerDiscardedThisTurn,
    /// `you control at least 5 other Forest`: "you control at least five
    /// other Forests" (Roiling Canopy; the same condition as `you control
    /// 5 other Forest`).
    YouControlAtLeast {
        filter: Filter,
        n: u32,
    },
    /// `you control Urza's Mine and Urza's Power-Plant`: "you control an
    /// Urza's Mine and an Urza's Power-Plant".
    YouControlEach(Vec<Filter>),
    /// `attacked this turn` (raid): "you attacked this turn".
    AttackedThisTurn,
    /// `2 unlocked doors`: "there are two or more unlocked doors among
    /// Rooms you control" (CR 709.5j).
    UnlockedDoors(u32),
    /// `8 unlocked door names`: "there are eight or more different names
    /// among unlocked doors of Rooms you control" (Promising Stairs).
    UnlockedDoorNames(u32),
    /// `attacked with Spacecraft this turn`: "you attacked with a
    /// Spacecraft this turn".
    AttackedWith(Filter),
    /// `attacked this combat with Pirate and Vehicle`: "a Pirate and a
    /// Vehicle attacked this combat" (Fearless Swashbuckler): for each
    /// filter, one of your creatures declared as an attacker in the
    /// current combat matches it (one creature may match several).
    AttackedThisCombat(Vec<Filter>),
    /// `entered another Knight this turn`: "another Knight entered the
    /// battlefield under your control this turn" (judged as it is or as it
    /// last existed); `had another creature enter this turn`: "you had
    /// another creature enter the battlefield under your control this
    /// turn".
    EnteredWith {
        filter: Filter,
        had: bool,
    },
    /// `attacked a battle this turn`: "it attacked a battle this turn"
    /// (the source).
    AttackedBattleThisTurn,
    /// `attacked last turn`: "it attacked during your last turn".
    AttackedLastTurn,
    /// `top card is Goblin card`, `top card is black`: "the top card of
    /// your library is a Goblin card", "... is black" (by its printed
    /// characteristics).
    TopCard(Filter),
    /// `count 5 colors among permanents`: the count is at least N ("there
    /// are five colors among permanents you control", "the number of ...
    /// plus the number of ... is three or greater").
    CountAtLeast(Box<CountExpr>, u32),
    /// `count below 5 devotion red`: the count is less than N ("your
    /// devotion to red is less than five"; `StaticCondition::Not` of
    /// `CountAtLeast`).
    CountBelow(Box<CountExpr>, u32),
    /// `creature died this turn` (morbid).
    CreatureDiedThisTurn,
    /// `opponent damaged this turn`: "an opponent was dealt damage this
    /// turn".
    OpponentDamagedThisTurn,
    /// `opponent was dealt 7 damage this turn`: "an opponent was dealt 7
    /// or more damage this turn" (`TurnEvent::DamageTaken`).
    OpponentDamageThisTurn(u32),
    /// `you were dealt 4 damage this turn`: "you were dealt 4 or more
    /// damage this turn" (Boarded Window; `TurnEvent::DamageTaken`).
    YouDamageThisTurn(u32),
    /// `player was dealt 6 combat damage this turn`: "a player was dealt 6
    /// or more combat damage this turn" (any one player's total, CR
    /// 510.2; Sidequest: Play Blitzball).
    PlayerCombatDamageThisTurn(u32),
    /// `no cards in any hand`: "each player has no cards in hand".
    EachHandEmpty,
    /// `library 20 or less`: "a library has twenty or fewer cards in it".
    LibraryAtMost(u32),
    /// `opponent lost life this turn`: "an opponent lost life this turn".
    OpponentLostLifeThisTurn,
    /// `opponent cast spell this turn`: "an opponent has cast a spell this
    /// turn" (Captain Mar-Vell, Space-Born).
    OpponentCastThisTurn,
    /// Something any one opponent did, or had happen, this turn (CR
    /// 611.3a; the Trap cards' alternative-cost conditions): `opponent had
    /// 2 land enter this turn`, `opponent had green creature enter this
    /// turn`, `opponent cast blue spell this turn`, `opponent gained life
    /// this turn`, `opponent drew 3 cards this turn`, `opponent had 3
    /// cards put into graveyard this turn`.
    /// `you control ring-bearer` ("you control a Ring-bearer"; `not` for
    /// "you don't control a Ring-bearer"), `this is your ring-bearer`
    /// ("Frodo Baggins is your Ring-bearer"; `not`: "isn't").
    RingBearer {
        this: bool,
        not: bool,
    },
    /// `4 damage dealt to it this turn`: "4 or more damage was dealt to it
    /// this turn" (the Zuberas' dies triggers: the damage marked on the
    /// source, as it last existed on the battlefield).
    DamageDealtToItAtLeast(u32),
    /// `on battlefield exactly 1 attacking creature`: "exactly one
    /// creature is attacking" (Pitfall Trap): at least that many and no
    /// more.
    OnBattlefieldExactly {
        filter: Filter,
        n: u32,
    },
    /// `this was with power 3 or greater`: `Is` in the past tense, for a
    /// leaves-the-battlefield trigger ("When this creature dies, if its
    /// power was 3 or greater", Deathknell Berserker): the source as it
    /// last existed (CR 603.10a).
    Was(Filter),
    /// `opponent has 4 more cards in hand`, `opponent controls 4 more
    /// creatures`: "an opponent has at least four more cards in hand than
    /// you" (Teachings of the Archaics), "an opponent controls at least
    /// four more creatures than you" (Avatar of Might).
    OpponentHasMoreBy {
        what: antikythera_core::card::MoreWhat,
        by: u8,
    },
    /// `you control more creatures than each other player` (Advice from
    /// the Fae); `you have more life than each other player`, `you have
    /// more cards in hand than each other player`.
    MoreThanEach(antikythera_core::card::MoreWhat),
    /// `this is only creature card in your graveyard`: "this card is the
    /// only creature card in your graveyard" (Nether Spirit, a trigger
    /// that works from the graveyard): exactly one such card there, and
    /// the source is a card in that graveyard matching the filter.
    OnlyInGraveyard(Filter),
    /// `controller of target 1 poison 3 or more`: "its controller has
    /// three or more poison counters" (Bring the Ending); `controller of
    /// target 1 poisoned`: "its controller is poisoned" (Corrupted
    /// Resolve). Only while an effect with that target resolves.
    TargetControllerPoison {
        n: u8,
        at_least: u32,
    },
    /// `you're defending player`: "you're the defending player" (Kazuul,
    /// Tyrant of the Cliffs), after an attack trigger.
    YouDefending,
    /// `enchanted or equipped`: "it's enchanted or equipped" (Warchanter
    /// Skald): either holds.
    EnchantedOrEquipped,
    /// `played land this turn`: "you played a land this turn".
    PlayedLandThisTurn,
    /// `full party`: "you have a full party" (CR 700.8: four creatures in
    /// your party). Judged where it is read; not in a static ability.
    FullParty,
    /// `you control 3 creatures that share creature type`: "you control
    /// three or more creatures that share a creature type" (Littjara
    /// Kinseekers).
    SharedCreatureType(u32),
    /// `you have less life than opponent`, `you control fewer creatures
    /// than opponent`, `you have fewer cards in hand than opponent`:
    /// `OpponentHasMore` worded from your side ("you have less life than
    /// an opponent", Timely Reinforcements).
    YouHaveLess(antikythera_core::card::MoreWhat),
    /// `you have 200 cards in your library`: "you have 200 or more cards
    /// in your library" (Battle of Wits; in digits past twenty).
    YourLibraryAtLeast(u32),
    /// `graveyard has 20 cards`: "a graveyard has twenty or more cards in
    /// it"; `10 cards in single graveyard`: "there are ten or more cards
    /// in a single graveyard" (`single`). Any one player's.
    AnyGraveyardAtLeast {
        n: u32,
        single: bool,
    },
    /// `each player life 10 or less`: "each player has 10 or less life".
    EachPlayerLifeAtMost(i32),
    /// `opponent owns card in exile`: "an opponent owns a card in exile".
    OpponentOwnsCardInExile,
    /// `fewer than 6 creature cards in your graveyard`: "there are fewer
    /// than six creature cards in your graveyard" (Shadowborn Demon).
    GraveyardFewerThan {
        filter: Filter,
        n: u32,
    },
    OpponentDid {
        what: OppDid,
        filter: Option<Filter>,
        n: u32,
    },
    /// `permanent left this turn` (revolt): "a permanent left the
    /// battlefield under your control this turn"; `permanent you
    /// controlled left this turn`: "a permanent you controlled left the
    /// battlefield this turn" (Shortcut to Mushrooms; wording only).
    PermanentLeftThisTurn {
        controlled: bool,
    },
    /// Cast with escape (internal: "escapes with").
    Escaped,
    /// Cast with kicker (internal: `kicked with`).
    Kicked,
    /// `bargained`: "this spell was bargained" (an instant or sorcery),
    /// "it was bargained", "it's bargained" (a cost) (CR 702.166b).
    Bargained,
    /// `teamwork`: "this spell was cast using teamwork".
    Teamwork,
    /// `beheld`: "a Dragon was beheld" (its behold cost was paid; the
    /// filter is the card's behold cost's).
    Beheld,
    /// `evidence collected`: "evidence was collected" (the optional
    /// additional cost, `additional cost may collect evidence 6`, paid).
    EvidenceCollected,
    /// `additional cost paid`: "this spell's additional cost was paid"
    /// (the same condition, worded for blight).
    AdditionalCostPaid,
    /// `saddled`: "it's saddled"; after a trigger, `while saddled`
    /// ("Whenever this creature attacks while saddled, ...", CR 702.171b).
    Saddled,
    /// `not saddled`: "this creature isn't saddled" (Caustic Bronco).
    NotSaddled,
    /// `land entered this turn` (landfall): "you had a land enter the
    /// battlefield under your control this turn".
    LandEnteredThisTurn,
    /// `artifact entered this turn`: "an artifact entered the battlefield
    /// under your control this turn".
    ArtifactEnteredThisTurn,
    /// `this or another artifact entered this turn`: the same, printed
    /// "this artifact or another artifact entered the battlefield under
    /// your control this turn" (Master's Manufactory, itself an artifact).
    ThisOrArtifactEnteredThisTurn,
    /// `drew 2 cards this turn`: "you've drawn two or more cards this
    /// turn".
    CardsDrawnThisTurn(u32),
    /// `hand 1 or less`: "you have one or fewer cards in hand"; `hand 0 or
    /// less`: "you have no cards in hand".
    /// `activated 4 times this turn`: "this ability has been activated
    /// four or more times this turn".
    ActivatedThisTurn(u32),
    /// `hand exactly 13 your`: "you have exactly thirteen cards in your
    /// hand".
    HandExactly(u32),
    CardsInHand {
        n: u32,
        at_most: bool,
        /// `hand 7 or more your`: "seven or more cards in your hand"
        /// (Resonating Lute); wording only.
        your: bool,
    },
    /// `hand has no land card`: "you have no land cards in hand".
    NoCardInHand(Filter),
    /// `2 instant or sorcery cards in your graveyard`: "there are two or
    /// more instant and/or sorcery cards in your graveyard"; `you have 4
    /// creature cards in your graveyard`: "you have four or more creature
    /// cards in your graveyard"; `there is land card in your graveyard`:
    /// "there is a land card in your graveyard" (`there's` prints
    /// "there's a"); `1 artifact card is in your graveyard`: "an artifact
    /// card is in your graveyard".
    GraveyardCards {
        filter: Filter,
        at_least: u32,
        wording: GraveyardWording,
    },
    /// `you control Desert or there is Desert card in your graveyard`:
    /// either holds.
    Or(Box<StaticCond>, Box<StaticCond>),
    /// The other doesn't hold: written only as a static ability's
    /// `otherwise` (`static enchanted: +2/+2 as long as attached is Vampire
    /// otherwise -2/-2`).
    Not(Box<StaticCond>),
    /// `for them you control 2 basic land` ("they control two or more
    /// basic lands", Furnace Punisher), `for that player didn't cast
    /// creature spell this turn` ("that player didn't cast a creature
    /// spell this turn", Predatory Advantage): the condition judged for
    /// the player the ability triggered for (or the targeted player) in
    /// place of you. `they` prints "they"; otherwise "that player".
    ThatPlayer {
        cond: Box<StaticCond>,
        they: bool,
    },
    /// `flash if pay {2} more`: "You may cast this spell as though it had
    /// flash if you pay {2} more to cast it." (flash, and the cost, while
    /// a sorcery couldn't be cast).
    FlashPay(u8),
    /// `flash if behold cost`: "You may cast this spell as though it had
    /// flash if you behold a Dragon as an additional cost to cast it."
    /// (Molten Exhale): the card's optional behold, paid.
    FlashBehold,
    /// `hand fewer than 10`: "you have fewer than ten cards in hand" (nine
    /// or fewer).
    HandFewerThan(u32),
    /// `if this is that entered this turn or if you control basic land`
    /// (an activation condition): either holds, printed "... or if ...".
    OrIf(Box<StaticCond>, Box<StaticCond>),
    /// `opponent graveyard 8 or more`: "an opponent has eight or more
    /// cards in their graveyard".
    OpponentGraveyard(u32),
    /// `defending player graveyard 7 or more`: "defending player has seven
    /// or more cards in their graveyard" (Vantress Gargoyle).
    DefenderGraveyard(u32),
    /// `5 mana values in your graveyard`: "there are five or more mana
    /// values among cards in your graveyard".
    ManaValuesInGraveyard(u32),
    /// `opponent controls Human`: "an opponent controls a Human".
    OpponentControls {
        filter: Filter,
        at_least: u32,
    },
    /// `this is untapped`, `this is Wall`, `this is creature`: "it's
    /// untapped", "it's a Wall", "this permanent is a creature".
    Is(Filter),
    /// `this permanent is Aura`, `this creature is Wizard`: `Is` with the
    /// source named by that noun (an index into `parse::SELF_NOUNS`), "If
    /// this permanent is an Aura" (Erebos's Emissary). Wording only.
    IsNoun(u8, Filter),
    /// `this named is with power 4 or greater`: `Is` with the source
    /// named, "Jor Kadeen's power is 4 or greater" (after "it" names it
    /// in the sentence before). Wording only.
    IsNamed(Filter),
    /// `this still on battlefield`: "if Shirei is still on the
    /// battlefield" (Shirei, Shizo's Caretaker): the source, the same
    /// object (CR 400.7), is on the battlefield.
    StillOnBattlefield,
    /// `it entered under your control`: "If it entered under your
    /// control" after a delayed return (Phelia, Exuberant Shepherd).
    EnteredUnderYourControl,
    /// `card is instant or sorcery`, an impulse permission's own
    /// condition: "you may cast it if it's an instant or sorcery spell"
    /// (Nivix, Aerie of the Firemind): the exiled card matches, judged
    /// whenever it could be cast.
    CardIs(Filter),
    /// `that creature power greater than this`: "that creature's power is
    /// greater than Yorvo's power" (Yorvo, Lord of Garenbrig): the
    /// triggering creature's power now against the source's
    /// (`StaticCondition::TriggerIs` with `SameWhat::GreaterPower`).
    TriggerPowerGreater,
    /// `this isnt token`: "it isn't a token" (Sphinx of False
    /// Conclusions); `this is nontoken` prints "it's not a token".
    IsntToken,
    /// `this isnt creature`: "this enchantment isn't a creature" (Answered
    /// Prayers): the source has none of the filter's card types.
    Isnt(Filter),
    /// `modified`: "it's modified" (CR 700.9).
    Modified,
    /// `attacking alone`: "it's attacking alone".
    AttackingAlone,
    /// `attacked or blocked this combat`: "this creature attacked or
    /// blocked this combat".
    AttackedOrBlocked,
    /// `attacked total power 6`: "you attacked with creatures with total
    /// power 6 or greater this combat" (pack tactics).
    AttackedTotalPower(u16),
    /// `blocked`: "this creature is blocked".
    Blocked,
    /// `being blocked`: "at least one creature is blocking this creature".
    BeingBlocked,
    /// `attached is legendary`: "equipped creature is legendary" (or
    /// "enchanted creature").
    AttachedIs(Filter),
    /// `drew 2 this turn`: "you've drawn two or more cards this turn".
    DrawnThisTurn(u32),
    /// `drew more than 1 this turn`: "you've drawn more than one card
    /// this turn" (Proft's Eidetic Memory): `n + 1` or more.
    DrawnMoreThan(u32),
    /// `cast instant or sorcery spell this turn`: "you've cast an instant
    /// or sorcery spell this turn"; `cast 2 spell this turn` ("you've cast
    /// two or more spells this turn"), `cast another blue spell this turn`
    /// ("you've cast another blue spell this turn").
    CastThisTurn {
        filter: Filter,
        at_least: u32,
        other: bool,
    },
    /// `cast from hand` ("you cast it from your hand"), `cast from
    /// graveyard` ("this spell was cast from a graveyard").
    CastFrom(antikythera_core::state::Zone),
    /// `cast another spell named this this game`: "you've cast another
    /// spell named Approach of the Second Sun this game".
    CastSelfNamedThisGame,
    /// `gained life this turn`, `gained or lost life this turn`.
    GainedLifeThisTurn {
        or_lost: bool,
    },
    /// `lost life this turn` ("you've lost life this turn"), `gained and
    /// lost life this turn` ("you gained and lost life this turn").
    LostLifeThisTurn {
        gained: bool,
    },
    /// `descended this turn`: "you descended this turn".
    DescendedThisTurn,
    /// `played or cast not from hand this turn`: "you've played a land or
    /// cast a spell this turn from anywhere other than your hand"
    /// (`TurnEvent::PlayedNotFromHand`).
    PlayedNotFromHandThisTurn,
    /// `3 cards left your graveyard this turn`, `1 cards exiled this
    /// turn`: a turn-log count (`Tally`) of `n` or more.
    Tally {
        what: Tally,
        n: u32,
    },
    /// What the source did or had done to it (`SourceHistory`), or with
    /// `not` didn't: `this plus counters put this turn` ("you've put one
    /// or more +1/+1 counters on this creature this turn"), `this counters
    /// put this turn` ("you put a counter on this creature this turn"),
    /// `this not dealt damage` ("it hasn't dealt damage yet"), `this not
    /// dealt combat damage`, `this not entered this turn` ("this creature
    /// didn't enter the battlefield this turn"), `this attacked this
    /// combat` ("Tolsimir attacked this combat").
    SourceHistory {
        what: antikythera_core::card::SourceHistory,
        not: bool,
    },
    /// `early turn`: "it's your first, second, or third turn of the game".
    EarlyTurn,
    /// `exiled`: "this card is exiled" (Q, Stacking the Deck's granted
    /// ability: "Activate only during your turn and only if this card is
    /// exiled.").
    SourceExiled,
    /// `suspended`: "this card is suspended" (CR 702.62b; Greater
    /// Gargadon's "Activate only if this card is suspended.", Deep-Sea
    /// Kraken's "if this card is suspended").
    SourceSuspended,
    /// `this in graveyard`: "this card is in your graveyard" (CR 113.6b;
    /// Wonder's "As long as this card is in your graveyard and you
    /// control an Island, ..."): a static ability with it works from the
    /// graveyard.
    SourceInGraveyard,
    /// `this on battlefield`: "this creature is on the battlefield" (Myr
    /// Servitor's intervening "if").
    SourceOnBattlefield,
    /// `opponent dealt noncombat damage last turn`: "an opponent was dealt
    /// noncombat damage last turn".
    OpponentNoncombatLastTurn,
    /// `lost life last turn` ("you lost life last turn"), `opponent lost
    /// life last turn` ("an opponent lost life last turn").
    LostLifeLastTurn {
        opponent: bool,
    },
    /// `had another creature enter last turn`: "you had another creature
    /// enter the battlefield under your control last turn" (Ephara, God
    /// of the Polis).
    CreatureEnteredLastTurn,
    /// `lost 2 life this turn` ("you lost 2 or more life this turn"),
    /// `opponent lost 2 life this turn` ("an opponent lost ..."), `player
    /// lost 4 life this turn` ("a player lost ...": any one player's own
    /// total, not their sum).
    LifeLostAtLeast {
        who: antikythera_core::card::TurnWho,
        n: u32,
    },
    /// `spell number 2 this turn`: the spell being cast would be your
    /// second this turn ("The second spell you cast each turn costs {1}
    /// less to cast.").
    SpellNumber(u32),
    /// `surveilled this turn`: "you've surveilled this turn".
    SurveilledThisTurn,
    /// `counter put this turn`: "a +1/+1 counter was put on a permanent
    /// under your control this turn".
    CounterPutThisTurn,
    /// `face-down creature entered this turn`: "a face-down creature
    /// entered the battlefield under your control this turn".
    FaceDownEnteredThisTurn,
    /// `face-down permanent entered this turn`: "a permanent entered the
    /// battlefield face down under your control this turn" (the same turn
    /// log, worded for any permanent; CR 708.3).
    FaceDownPermanentEnteredThisTurn,
    /// `turned face up this turn`: "you turned a permanent face up this
    /// turn" (by the special action or an effect you controlled).
    TurnedFaceUpThisTurn,
    /// `creature entered this turn`, `another creature entered this turn`
    /// ("another creature entered the battlefield under your control this
    /// turn").
    CreatureEnteredThisTurn {
        other: bool,
    },
    /// `scried or surveilled this turn`: "you've scried or surveilled this
    /// turn".
    ScriedOrSurveilledThisTurn,
    /// `2 creatures entered this turn` ("two or more creatures entered the
    /// battlefield under your control this turn"), `opponent had 2
    /// creatures enter this turn` ("an opponent had two or more creatures
    /// enter the battlefield under their control this turn").
    CreaturesEnteredThisTurn {
        n: u8,
        opponent: bool,
    },
    /// `2 nonland entered this turn` (celebration): "two or more nonland
    /// permanents entered the battlefield under your control this turn".
    NonlandEnteredThisTurn(u32),
    /// `artifact or creature to graveyard this turn`: "an artifact or
    /// creature was put
    /// into a graveyard from the battlefield this turn".
    PutIntoGraveyardThisTurn(Vec<antikythera_core::card::CardType>),
    /// `enchantment to your graveyard from battlefield this turn`: "an
    /// enchantment was put into your graveyard from the battlefield this
    /// turn" (Kami of Transience): a permanent its controller owned, by
    /// whoever controlled it.
    PutIntoYourGraveyardThisTurn(Vec<antikythera_core::card::CardType>),
    /// `discarded this turn`: "you've discarded a card this turn".
    DiscardedThisTurn,
    /// `night`: "it's night".
    Night,
    /// `gained 3 life this turn`: "you've gained 3 or more life this turn".
    LifeGainedThisTurn(u32),
    /// `committed crime this turn`: "you've committed a crime this turn".
    CrimeThisTurn,
    /// `your main phase`: "it's your main phase"; `your combat phase`:
    /// "it's your combat phase"; `first combat phase`: "it's the first
    /// combat phase of the turn".
    YourMainPhase,
    YourCombatPhase,
    FirstCombatPhase,
    /// `first end step`: "it's the first end step of the turn".
    FirstEndStep,
    /// `attached blocking or blocked by Goblin or Orc`: "it's blocking or
    /// blocked by a Goblin or Orc" (Sting, the Glinting Dagger, trailing
    /// a static ability of the equipped creature; the core
    /// `AttachedInCombatWith`).
    AttachedInCombatWith(Filter),
    /// `equipped not dealt combat damage to creature this turn`: "equipped
    /// creature didn't deal combat damage to a creature this turn"
    /// (Thirsting Axe; without `not`, "dealt"; the core
    /// `HostCombatDamagedCreature`).
    HostCombatDamagedCreature {
        not: bool,
    },
    /// `this dealt 10 or more damage to that player this turn`: "it has
    /// dealt 10 or more damage to that player this turn" (Vessel of the
    /// All-Consuming).
    SourceDamagedThatPlayer(u32),
    /// `not being declared attacker`: "it isn't being declared as an
    /// attacker" (Verity Circle).
    NotBeingDeclaredAttacker,
    /// `first upkeep`: "it's the first upkeep of the turn"; after `at
    /// beginning of enchanted controller's upkeep` on a Curse, "At the
    /// beginning of enchanted player's first upkeep each turn" (Paradox
    /// Haze).
    FirstUpkeep,
    /// `put counter this turn`: "you've put one or more +1/+1 counters on
    /// a creature this turn".
    PutCounterThisTurn,
    /// `opponent dealt noncombat damage this turn`: "an opponent has been
    /// dealt noncombat damage this turn"; `was`: `opponent was dealt
    /// noncombat damage this turn`, "an opponent was dealt ...".
    OpponentNoncombatDamagedThisTurn {
        was: bool,
    },
    /// `resolution 2`: "this is the second time this ability has resolved
    /// this turn"; `resolution 2 again`: "it's the second time" (after the
    /// first such condition).
    NthResolution {
        n: u8,
        again: bool,
    },
    /// `card left your graveyard this turn`: "one or more cards left your
    /// graveyard this turn".
    LeftGraveyardThisTurn,
    /// `creature card to your graveyard this turn`: "a creature card was
    /// put into your graveyard from anywhere this turn".
    CardToGraveyardThisTurn(Vec<antikythera_core::card::CardType>),
    /// `sacrificed artifact this turn`: "you've sacrificed an artifact this
    /// turn".
    SacrificedThisTurn(Vec<antikythera_core::card::CardType>),
    /// `sacrificed Food this turn`: "you sacrificed a Food this turn" (any
    /// filter, as the permanents last existed); `have sacrificed Food this
    /// turn`: "you've sacrificed a Food this turn"; with a number,
    /// `sacrificed 3 Clue this turn`: "you sacrificed three or more Clues
    /// this turn" (`sacrificed 1 permanent this turn`: "one or more
    /// permanents").
    SacrificedWith {
        filter: Filter,
        n: Option<u32>,
        have: bool,
    },
    /// `more cards in hand than each opponent`.
    MoreCardsInHand,
    /// `you control fewer creatures than each opponent`: "you control
    /// fewer creatures than each opponent" (Even the Odds). With the
    /// engine's one opponent, `opponent controls more creatures` in other
    /// words.
    FewerCreaturesThanEach,
    /// `opponent poisoned` ("an opponent is poisoned"), `opponent poison 3
    /// or more` ("an opponent has three or more poison counters").
    OpponentPoison(u32),
    /// `you own card in exile`: "you own a card in exile".
    OwnCardInExile,
    /// `you own adventurer card in exile`: "you own a card in exile that
    /// has an Adventure" (`<filter> card`).
    OwnInExile(Filter),
    /// `3 cards exiled with this`: "there are three or more cards exiled
    /// with this creature" (CR 607.2a).
    ExiledWith(u32),
    /// `cards exiled with this`: "there are cards exiled with this
    /// enchantment" (Valakut Exploration): one or more, as `1 cards
    /// exiled with this`.
    ExiledWithAny,
    /// `4 card types exiled with this`: "there are four or more card types
    /// among cards exiled with this creature".
    TypesExiledWith(u32),
    /// `all cards exiled with this share a card type`: "all cards exiled
    /// with this Saga share a card type" (All Good Things...).
    ExiledWithShareType,
    /// `exiled with this has same` after `has <keyword>, has <keyword>,
    /// ...`: "This creature has flying as long as a card exiled with it has
    /// flying. The same is true for first strike, ..." (Urborg
    /// Scavengers): one static ability per keyword, each while a card
    /// exiled with the source has that keyword
    /// (`StaticCondition::ExiledWithKeyword`).
    ExiledWithSameKeyword,
    /// `you are monarch`: "you're the monarch" (CR 725).
    Monarch,
    /// `completed dungeon`: "you've completed a dungeon" (CR 309.7).
    CompletedDungeon,
    /// `city's blessing`: "you have the city's blessing" (CR 702.131c).
    CityBlessing,
    /// `not begun extra turn this game`: "you haven't begun an extra turn
    /// this game" (H.M.S. Bounty).
    NoExtraTurnBegun,
    /// `extra turn`: this turn is an extra turn; only in `can't attack if
    /// extra turn` ("Medomai can't attack during extra turns.").
    ExtraTurn,
    /// `enduring story`: "you have an enduring story" (CR 702.195b).
    EnduringStory,
    /// `no enduring story`: "you don't have an enduring story"; after a
    /// static ability's `if`, "... unless you have an enduring story".
    NoEnduringStory,
    /// `max speed`: "you have max speed" (CR 702.179e). Usually written
    /// as the ability word `label "Max speed"` instead.
    MaxSpeed,
    /// `not cast this turn`: "you haven't cast a spell this turn"; `not
    /// cast from hand this turn`: "... a spell from your hand this turn".
    NoSpellsCastThisTurn {
        from_hand: bool,
    },
    /// `didn't cast this turn`: "you didn't cast a spell this turn" (the
    /// same condition, worded in the past).
    DidntCastThisTurn,
    /// `total power 8 or more` (formidable): "creatures you control have
    /// total power 8 or greater".
    TotalPower(u32),
    /// `3 different powers` (coven): "you control three or more creatures
    /// with different powers".
    DifferentPowers(u32),
    /// `during your upkeep`, `during opponent upkeep`, `during combat`,
    /// `before attackers`, `during your turn before attackers`, `during
    /// declare blockers`, `during end of combat` (CR 602.5b).
    During(antikythera_core::card::TurnTime),
    /// `spent {B}`: "{B} was spent to cast this spell" (an instant or
    /// sorcery) or "... to cast it"; `spent {R}{R}`; `spent 3 red`: "at
    /// least three red mana was spent ..." (adamant); `spent treasure`:
    /// "mana from a Treasure was spent ..." (CR 601.2h). `that spell
    /// spent 5 mana`: the spell that triggered the ability, "five or more
    /// mana was spent to cast that spell" (as a trigger's condition, "at
    /// least five mana was spent to cast it").
    ManaSpent {
        kind: antikythera_core::card::SpentKind,
        at_least: u8,
        that: bool,
    },
    /// `activation spent treasure`: "mana from a Treasure was spent to
    /// activate this ability"; `activation spent exactly 3 colors`:
    /// "exactly three colors of mana were spent to activate this ability"
    /// (`StaticCondition::ActivationSpent`).
    ActivationSpent {
        kind: antikythera_core::card::SpentKind,
        n: u8,
        exactly: bool,
    },
    /// `no mana spent`: "it wasn't cast or no mana was spent to cast it".
    NoManaSpent,
    /// `x 10 or more`: "X is 10 or more"; `x 2 or less`: "X is 2 or
    /// less" (X of the resolving spell or ability, CR 107.3).
    XIs {
        n: u32,
        at_least: bool,
    },
    /// `x 4 or greater`: "X is 4 or greater" (Vision Quest), the same as
    /// `x 4 or more`.
    XIsGreater(u32),
    /// `not kicked`: "this spell wasn't kicked"; on a card with gift, "the
    /// gift wasn't promised" (CR 702.174).
    NotKicked,
    /// `that spell kicked`: "if that spell was kicked", the spell that
    /// triggered the ability (Bloodstone Goblin).
    ThatKicked,
    /// `sneak paid`, `his sneak paid`, `her sneak paid`: "this spell's
    /// sneak cost was paid" (an instant or sorcery), "its (his, her) sneak
    /// cost was paid" (CR 702.190). The pronoun: 0 its, 1 his, 2 her.
    SneakPaid(u8),
    /// `her sneak paid this turn`: "her sneak cost was paid this turn"
    /// (Karai, Future of the Foot); the pronoun as for `SneakPaid`.
    SneakPaidThisTurn(u8),
    /// `mayhem paid`: "this spell's mayhem cost was paid".
    MayhemPaid,
    /// `prowl paid`: "its prowl cost was paid", "this spell's prowl cost
    /// was paid" (CR 702.76a).
    ProwlPaid,
    /// `spent {U}{B}`: "{U}{B} was spent to cast this spell" (the
    /// Mythos cycle): mana of each of two colors (both `ManaSpent`).
    SpentBoth(antikythera_core::mana::Color, antikythera_core::mana::Color),
    /// `kicked first`, `kicked second`: "it was kicked with its {R}
    /// kicker"; `kicked twice`: "it was kicked twice" (CR 702.33f, a card
    /// with two kickers).
    KickedWith(u8),
    /// `no mana spent it` ("no mana was spent to cast it"), `no colored
    /// mana spent that spell` ("no colored mana was spent to cast that
    /// spell"): the triggering spell's.
    ThatNoneSpent {
        colored: bool,
        that: bool,
    },
    /// `surge paid`, `spectacle paid`, `freerunning paid`, `alt cost paid`
    /// ("the {1}{B} cost was paid"), `alternative paid`, `madness paid`,
    /// `foretold`, `escaped`; `this spectacle paid`: "this creature's
    /// spectacle cost was paid" (CR 118.9).
    AltPaid {
        kind: antikythera_core::card::PaidCost,
        this: bool,
    },
    /// `more votes for death`: "death gets more votes"; `more votes for
    /// torture or tied`: "torture gets more votes or the vote is tied"
    /// (CR 701.38), after the ability's vote.
    MoreVotes {
        word: String,
        index: u8,
        ties: bool,
    },
    /// `web slung`, `he web slung`, `she web slung`, `they web slung`:
    /// "it was (he was, she was, they were) cast using web-slinging" (CR
    /// 702.188). The pronoun: 0 it, 1 he, 2 she, 3 they.
    WebSlung(u8),
    /// `impending`: "this permanent's impending cost was paid and it has
    /// a time counter on it" (CR 702.176a).
    Impending,
    /// `<cond> and <cond>`: both hold ("there is an Elf card in your
    /// graveyard and this creature has a -1/-1 counter on it").
    And(Box<StaticCond>, Box<StaticCond>),
    /// `cast both creature spell and noncreature spell this turn`:
    /// "you've cast both a creature spell and a noncreature spell this
    /// turn" (each filter at least once).
    CastBoth(Box<(Filter, Filter)>),
    /// `2 creatures died this turn`: "two or more creatures died this
    /// turn"; `creature died under your control this turn`: "a creature
    /// died under your control this turn" (`who` you, `n` 1); `creature
    /// died under an opponent's control this turn` (`who` opponent).
    CreaturesDied {
        n: u32,
        who: antikythera_core::card::TurnWho,
    },
    /// `opponent controls more lands`: "an opponent controls more lands
    /// than you".
    OpponentMoreLands,
    /// `opponent controls more creatures`, `opponent has more life`,
    /// `opponent has more cards in hand`: "an opponent controls more
    /// creatures than you", ...
    OpponentHasMore(antikythera_core::card::MoreWhat),
    /// `that player hand 2 or less`, `defending player hand 2 or less`:
    /// "that player has two or fewer cards in hand", "defending player has
    /// two or fewer cards in hand" (`or more`: "two or more").
    PlayerHand {
        who: antikythera_core::card::HandPlayer,
        n: u32,
        at_most: bool,
    },
    /// `that player more cards in hand than you`: "that player has more
    /// cards in hand than you".
    PlayerMoreHand(antikythera_core::card::HandPlayer),
    /// `you control more creatures than that spell's controller`: "you
    /// control more creatures than that spell's controller" (Unified
    /// Will); `that player or that planeswalker's controller has more life
    /// than you` (Pulse of the Forge, `you_more` false). The player is the
    /// targeted one, else the controller of the object target.
    ThatCompared {
        what: antikythera_core::card::MoreWhat,
        you_more: bool,
    },
    /// `you control land of each basic land type and creature of each
    /// color`: the same words (Coalition Victory): five basic land types
    /// among lands you control and five colors among creatures you
    /// control (a multicolored creature counts for each of its colors).
    EachBasicTypeAndColor,
    /// `they control fewer lands than you`: the same words (Waking the
    /// Trolls, after `choose target opponent`), about "that player".
    ThatFewerLands,
    /// `the player is your opponent and has 4 or more cards in hand`: the
    /// same words (Fevered Visions): "that player" isn't you and has that
    /// many cards in hand.
    ThatOpponentHand(u32),
    /// `you control each creature on the battlefield with the greatest
    /// power`: the same words (Might Makes Right).
    EachGreatestPowerYours,
    /// `that opponent controls no other creatures`: the same words
    /// (Skulking Killer), about the target's controller.
    TargetControllerNoOtherCreatures,
    /// `an Aura you controlled was attached to it`: the same words (Dawn
    /// Evangel's dies trigger).
    TriggerHadYourAura,
    /// `library empty`: "your library has no cards in it".
    LibraryEmpty,
    /// `no cards in library`: the same, printed "there are no cards in
    /// your library" (Living Conundrum).
    NoCardsInLibrary,
    /// `void`: "a nonland permanent left the battlefield this turn or a
    /// spell was warped this turn".
    Void,
    /// `not your main phase`: "it isn't your main phase".
    NotYourMainPhase,
    /// `cast from anywhere other than hand`: "this spell was cast from
    /// anywhere other than your hand".
    NotCastFromHand,
    /// `not cast from hand`: "this spell wasn't cast from your hand" (a
    /// copy wasn't cast, so it qualifies).
    WasntCastFromHand,
    /// `you cast it`: "you cast it" (from any zone).
    WasCast,
    /// `first spell this game`: "this spell is the first spell you've
    /// cast this game" (First Contact).
    FirstSpellThisGame,
    /// `you control 5 differently named land`: "you control five or more
    /// differently named lands" (Seven of Nine, Unassimilated; the filter
    /// without its controller).
    DifferentlyNamedAtLeast(Filter, u32),
    /// `x where differently named land you control 6 or more`: "X is 6 or
    /// more", where an earlier sentence said "where X is the number of
    /// ..." (The Destruction of Praxis): the count again, as it resolves.
    XWhereAtLeast(Box<CountExpr>, u32),
    /// `x where devotion blue at least library`: "X is greater than or
    /// equal to the number of cards in your library" (Thassa's Oracle).
    XWhereAtLeastLibrary(Box<CountExpr>),
    /// `that creature entered from graveyard or you cast it from
    /// graveyard` (0), `they entered or were cast from graveyard` (1),
    /// `one or more of them entered from exile or was cast from exile`
    /// (2): the triggering object was put onto the battlefield from the
    /// zone or cast from it.
    CameFrom {
        zone: antikythera_core::state::Zone,
        wording: u8,
    },
    /// `none of them cast with mana`: "none of them were cast or no mana
    /// was spent to cast them" (Satoru, the Infiltrator; every object of a
    /// batched trigger): `NoManaSpent` in other words.
    NoneCastWithMana,
    /// `it was cast` (also `he was cast`, `she was cast`, `they were
    /// cast`): "he was cast" by the card's pronoun (Anti-Venom); the same
    /// condition as `you cast it`.
    WasCastPassive,
    /// `put any counter this turn`: "you put a counter on a creature this
    /// turn" (any kind).
    PutAnyCounterThisTurn,
    /// `attacked with 3 Merfolk this turn`: "you attacked with three or
    /// more Merfolk this turn".
    AttackedWithAtLeast(Filter, u32),
    /// `total toughness 10 or more`: "creatures you control have total
    /// toughness 10 or greater".
    TotalToughness(u32),
}

/// An activation restriction, in the order written and printed ("Activate
/// only if ... and only as a sorcery").
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum Restrict {
    Sorcery,
    Once,
    /// `once ever`: "only once" (not each turn).
    OnceEver,
    /// `Cost::conditions[i]`.
    Cond(usize),
}

/// The head of a modal ability other than "choose one", "choose one or
/// both" and "choose two" (CR 700.2).
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum ModeHead {
    /// `choose one or more`: "Choose one or more —", any nonempty set of
    /// the modes.
    OneOrMore,
    /// `choose any number`: "choose any number —" (Rankle, Master of
    /// Pranks), any set of the modes, none included (CR 700.2).
    AnyNumber,
    /// `choose up to 2`: "Choose up to two —", no mode or up to that many
    /// different modes.
    UpTo(u8),
    /// `choose one or both` as a triggered or activated ability's effect:
    /// "choose one or both —" over two modes, either or both (a spell's
    /// is `Ability::ModalBoth`).
    OneOrBoth,
    /// `choose one unchosen`, `choose one unchosen this turn`: "choose one
    /// that hasn't been chosen [this turn] —" (an ability's modes, each
    /// chosen at most once for the object, or once each turn). `stop`,
    /// `choose one unchosen this turn stop`: the head ends with a period
    /// rather than a dash ("... hasn't been chosen this turn." before the
    /// bullets, Lita, Little Orphan Amphibian; wording only).
    /// `and you lose 2 life` (`lose`): "choose one that hasn't been chosen
    /// and you lose 2 life —" (Zuko, Conflicted): each mode also loses
    /// that much life.
    Unchosen {
        this_turn: bool,
        stop: bool,
        lose: u8,
    },
    /// `choose up to X`, `choose up to count where graveyard Lesson cards`:
    /// "choose up to X —" (", where X is ..."), no mode or up to X
    /// different modes, X judged as the modes are chosen.
    UpToNum(Num),
    /// `choose 3 repeat`, `choose up to 4 repeat`: "Choose three. You may
    /// choose the same mode more than once." (CR 700.2d), exactly or up
    /// to that many modes, a mode repeated allowed.
    Repeat { n: u8, up_to: bool },
    /// `choose up to 2 return targets { mode: return target artifact card
    /// from your graveyard to hand ... }`: "Choose up to two. Return those
    /// cards from your graveyard to your hand." over modes that are only
    /// their targets ("• Target artifact card."), as `choose up to 2`.
    ReturnTargets(u8),
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct Mode {
    pub targets: Vec<Target>,
    pub effects: Vec<Sentence>,
    /// `mode "Smash the Chest": ...`: a named mode, "• Smash the Chest —
    /// Destroy target artifact."
    pub name: Option<String>,
}

/// What a gift gives the chosen opponent (CR 702.174d-h).
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum GiftKind {
    /// "Gift a card": they draw a card.
    Card,
    /// "Gift a Food": they create a Food token.
    Food,
    /// "Gift a tapped Fish": they create a tapped 1/1 blue Fish creature
    /// token.
    TappedFish,
    /// "Gift a Treasure": they create a Treasure token.
    Treasure,
}

impl GiftKind {
    /// The DSL words after `gift`.
    pub const fn words(self) -> &'static str {
        match self {
            GiftKind::Card => "card",
            GiftKind::Food => "food",
            GiftKind::TappedFish => "tapped fish",
            GiftKind::Treasure => "treasure",
        }
    }

    /// The Oracle words after "Gift".
    pub const fn oracle(self) -> &'static str {
        match self {
            GiftKind::Card => "a card",
            GiftKind::Food => "a Food",
            GiftKind::TappedFish => "a tapped Fish",
            GiftKind::Treasure => "a Treasure",
        }
    }
}

/// What an `instead` sentence checks.
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum InsteadCond {
    /// `kicked`: "this spell was kicked".
    Kicked,
    /// `if it was kicked, ... instead`: the same, printed "If it was
    /// kicked" (Desolation Giant's enters trigger, Cinderclasm).
    KickedIt,
    Static(StaticCond),
    /// `target 1 is Human` ("it's a Human"), `that target 1 is Human`
    /// ("that creature is a Human"): the target as it resolves.
    Target {
        n: usize,
        that: bool,
        filter: Filter,
    },
    /// `the sacrificed creature was legendary`: "If the sacrificed
    /// creature was legendary, draw three cards instead."
    ThisWay(ThisWayCond),
    /// `if that land is Mountain, deal 2 damage instead` ("If that land
    /// is a Mountain, this creature deals 2 damage instead.", Akoum
    /// Hellkite): the triggering object (`IT_TRIGGER`), as it is or as it
    /// last existed (CR 608.2h). The check's `noun` and `tense` are the
    /// wording; `negated` is not allowed.
    It {
        filter: Filter,
        check: TargetCheck,
    },
}

/// What a dig's `instead ... if <cond>` changes (CR 608.2c: the later text
/// modifies the earlier instruction): `count 8` ("If this spell was
/// bargained, look at the top eight cards of your library instead."),
/// `take 2`, `take any`, `take all` ("Put each of those cards into your
/// hand instead if ..."), `otherwise onto battlefield` ("If this spell was
/// bargained, put the revealed cards onto the battlefield. Otherwise, put
/// the revealed cards into your hand."). `end` prints the sentence after
/// the one about the rest, `rest` repeats "and the rest ..." in it.
#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::struct_excessive_bools)] // each is one printed wording
pub struct DigAlt {
    pub cond: InsteadCond,
    /// `Lead`, `Trail`, or `After` (written `lead`, nothing, `after`).
    pub wording: InsteadWording,
    pub count: Option<Num>,
    pub take: Option<u32>,
    pub all: bool,
    /// `otherwise onto battlefield [tapped]`.
    pub onto: Option<bool>,
    pub end: bool,
    pub rest: bool,
    /// `instead label "Spell mastery" ...`: a paragraph of its own with
    /// that ability word, "Spell mastery — If ..., put up to two creature
    /// cards from among the revealed cards into your hand instead of
    /// one." (Gather the Pack; "Ferocious — If ..., you may put two
    /// creature cards onto the battlefield instead of one.", See the
    /// Unwritten). Wording only.
    pub label: Option<String>,
    /// `instead otherwise take 2 if <cond>`: "If ..., put two of those
    /// cards into your hand. Otherwise, put one of them into your hand.
    /// Then put the rest ..." (Advice from the Fae). Wording only.
    pub otherwise: bool,
}

/// A dig's `field ...` after `revealing`: the card revealed may go onto
/// the battlefield instead of into the hand. `field if your turn`: "You may
/// put it onto the battlefield if it's your turn. If you don't put it onto
/// the battlefield, put it into your hand." `field with mana value 2 or
/// less haste`: "If that card has mana value 2 or less, you may put it onto
/// the battlefield and it gains haste until end of turn. If you didn't put
/// the revealed card onto the battlefield this way, put it into your hand."
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct DigField {
    pub cond: Option<StaticCond>,
    pub max_mv: Option<u32>,
    pub haste: bool,
}

/// Where "instead" and the condition print.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum InsteadWording {
    /// `if kicked, instead ...`: "If this spell was kicked, instead ...".
    Lead,
    /// `if city's blessing, instead only ...`: "If you have the city's
    /// blessing, instead only creatures your opponents control get -2/-2
    /// until end of turn." (Golden Demise), wording only.
    LeadOnly,
    /// `if kicked, ... instead`: "If this spell was kicked, ... instead."
    Trail,
    /// `... instead if hand 0 or less`: "... instead if you have no cards
    /// in hand."
    After,
    /// `... instead bare if ...`: the same, the replaced clause without
    /// its "until end of turn" ("That creature gets -4/-4 instead if you
    /// control a creature named Bogbrew Witch", Festering Newt).
    AfterBare,
}

/// Effects that print as one sentence ("target player loses 1 life and you
/// gain 1 life").
#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::struct_excessive_bools)] // independent wording flags
pub struct Sentence {
    pub effects: Vec<Effect>,
    /// `label "Spell mastery"`: an ability word printed before the
    /// sentence ("Spell mastery — If ...", CR 207.2c).
    pub label: Option<String>,
    /// Starts a new paragraph (a new line of Oracle text).
    pub para: bool,
    /// Printed "Until end of turn, ..." with the duration first (Water
    /// Wings) rather than after each clause; with `lasting`, that duration
    /// first ("Until your next turn, ...").
    pub eot_first: bool,
    /// `... until your next turn`, `... for as long as this remains`, `...
    /// for as long as it remains tapped`, `... for as long as you control
    /// this` (CR 611.2b): what lasts until end of turn lasts this long
    /// instead.
    pub lasting: Option<antikythera_core::card::Lasting>,
    /// Printed "Then ..." (`then` before the sentence): "Then that player
    /// discards a card."
    pub then_first: bool,
    /// `for each opponent, ...`: printed "For each opponent, ..."; the
    /// game has one opponent, so it happens once (its targets are written
    /// `that opponent controls`).
    pub per_opponent: bool,
    /// `for each player, ...`: printed "For each player, ..."; its targets
    /// written `that player controls` are one for each player. With
    /// `per_opponent` too, `for each other player, ...`: printed "For each
    /// other player, ...", the same as `for each opponent` with two
    /// players.
    pub per_player: bool,
    /// How each clause after the first joins the sentence
    /// (`joins.len() == effects.len() - 1`).
    pub joins: Vec<Join>,
}

/// How a filter's "not chosen this way" (`StatusQuals::unchosen`) is
/// printed.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum UnchosenWording {
    /// `unchosen`: "other".
    #[default]
    Other,
    /// `not chosen this way`: "... not chosen this way".
    NotChosen,
    /// `except chosen this way`: "... except <noun> chosen this way".
    Except,
    /// `other than this and chosen`: "creatures other than Zenos yae
    /// Galvus and the chosen creature".
    AndChosen,
}

/// A line whose rule a two-player game makes moot (CR 104.2a: the game
/// ends as one player loses, the other winning), printed as written.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum TwoPlayerLine {
    /// `as this transforms choose opponent`: "As this creature transforms
    /// into Shinryu, choose an opponent." (the one
    /// opponent).
    AsTransformsChooseOpponent,
    /// `when chosen player loses you win`: "When the chosen player loses
    /// the game, you win the game." (that player losing ends the game,
    /// its controller winning).
    ChosenPlayerLosesYouWin,
}

/// Who makes an `Effect::ChooseFor` choice, as worded.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum ChooseBy {
    /// `each player chooses ...`: each player for their own.
    Each,
    /// `for each player, you choose ...`.
    You,
    /// `for each player, choose ...`: the controller, no "you".
    Bare,
    /// `starting with you, each player chooses up to 1 permanent with mana
    /// value 3 or greater from among permanent your opponents control`
    /// (The Legend of Yangchen): each player in turn order from the
    /// controller chooses among the permanents the filter names for the
    /// controller (`antikythera_core::card::ChooseFor::starting_with_you`).
    StartingWithYou,
    /// `for each player, destroy up to 1 nonbasic land that player
    /// controls`: "For each player, destroy up to one nonbasic land that
    /// player controls." (Krenko's Buzzcrusher; not targeted, the
    /// controller chooses, CR 608.2d), then each chosen one is destroyed.
    Destroy,
}

/// A row of a results table (CR 706.3a): `result 1 to 9`, `result 20`,
/// `result 20 or more` ("20+", `hi` `None`).
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct DieRow {
    pub lo: u32,
    pub hi: Option<u32>,
    pub effects: Vec<Sentence>,
}

/// How a conditional sentence prints its condition.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum IfWording {
    /// "If <condition>, <effect>."
    #[default]
    Lead,
    /// "If <condition>, it also <effect>."
    Also,
    /// "<Effect> if <condition>."
    After,
    /// `<sentence> also if <condition>`: "It also gets +1/+0 until end of
    /// turn if you control a Mouse." (Might of the Meek).
    AlsoAfter,
    /// `<clause> unless <condition>`: "<Effect> unless <condition>." (the
    /// effect happens only if the condition doesn't hold).
    Unless,
    /// `when resolution 3, <sentence>`: "When this ability resolves for
    /// the third time this turn, Gimli fights up to one target creature
    /// you don't control." (Gimli, Mournful Avenger): a reflexive trigger
    /// (CR 603.12, its own targets) on the `NthResolution` condition; the
    /// one sentence is a `WhenYouDo`.
    Reflexive,
}

/// How clauses of one sentence connect: "A and B", "A, then B".
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum Join {
    And,
    Then,
    /// `, and`: "and" with the subject printed again ("you draw a card and
    /// you lose 1 life").
    AndRepeat,
    /// `and then`: ", then" with the subject printed again ("each
    /// opponent discards a card, then each opponent mills a card", Siren
    /// of the Silent Song).
    ThenRepeat,
    /// `,`: a list of three or more clauses, "A, B, and C" (the last `and`
    /// takes the serial comma) or "A, B, then C".
    Comma,
}

impl Sentence {
    pub fn new(effects: Vec<Effect>) -> Self {
        let joins = vec![Join::And; effects.len().saturating_sub(1)];
        Sentence {
            effects,
            label: None,
            para: false,
            eot_first: false,
            lasting: None,
            then_first: false,
            per_opponent: false,
            per_player: false,
            joins,
        }
    }
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct Replacement {
    pub event: Replaces,
    pub outcome: Outcome,
    pub then: Vec<Sentence>,
    /// The token an outcome `plus "<token>"` adds (`Outcome::PlusToken`,
    /// whose `CardRef` the compiler fills in).
    pub token: Option<String>,
    /// How the effects after a prevention are printed (rendering only).
    pub wording: ThenWording,
    /// `replace damage to this while this has 1 or more +1/+1 counters:
    /// ...`: "If damage would be dealt to this creature while it has a
    /// +1/+1 counter on it, ..." (Ugin's Conjurant). The ability applies
    /// only while the condition holds (a static ability only).
    pub cond: Option<Box<StaticCond>>,
    /// `replace ...: may <outcome>`: an optional replacement, "you may
    /// prevent X of that damage" (Battletide Alchemist), "you may instead
    /// search ..." (Archmage Ascension).
    pub may: bool,
}

/// How a prevention's effects (`{ ... }`) are printed.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum ThenWording {
    /// A sentence of their own: "... prevent that damage. Put a +1/+1
    /// counter on that creature for each 1 damage prevented this way."
    #[default]
    Sentence,
    /// `prevent and { ... }`: joined to the prevention, "prevent that
    /// damage and put that many +1/+1 counters on him" (Anti-Venom).
    Joined,
    /// `exile that card and { ... }`: joined, the dying card named "that
    /// card" ("If a nontoken creature an opponent controls would die,
    /// instead exile that card and create a 2/2 black Zombie creature
    /// token.", Kalitas, Traitor of Ghet).
    JoinedCard,
    /// `exile that card` with no effects after it: "If a card would be put
    /// into your graveyard from anywhere this turn, exile that card
    /// instead." (Gaea's Will; wording only).
    Card,
    /// `for each { ... }` after a created prevention: "For each 1 damage
    /// prevented this way, put a +1/+1 counter on that creature." (Test of
    /// Faith).
    ForEachFirst,
    /// `when { ... }` after a created prevention: a reflexive "When damage
    /// is prevented this way, ..." (New Way Forward; CR 603.12, the
    /// effects happen as the damage is prevented).
    When,
    /// `if { ... }` after a prevention: "If damage is prevented this way,
    /// Deflecting Palm deals that much damage to that source's
    /// controller." (CR 615.5: part of the prevention effect).
    IfPrevented,
    /// `replace damage ... aslongas <condition>: double`: the condition
    /// printed first, "As long as you have no cards in hand, if a source
    /// you control would deal damage to a permanent or player, it deals
    /// double that damage to that permanent or player instead." (Anthem of
    /// Rakdos), not "... while ...". Wording only.
    CondFirst,
    /// `plus additional "Food"` on a token replacement: "those tokens plus
    /// an additional Food token are created instead" (Peregrin Took;
    /// wording only, not a prevention).
    AdditionalToken,
}

#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Replaces {
    /// `damage [from <source>] to <affects>`; `from` is an object (`this`,
    /// a filter, a target, `creature other than target creature`).
    Damage {
        from: Option<Affects>,
        to: Affects,
        combat: Option<bool>,
        /// How "Prevent all ..." names the source (rendering only).
        wording: DamageWording,
    },
    /// `damage to and from <affects>`: "dealt to and dealt by enchanted
    /// creature".
    DamageToAndBy {
        what: Affects,
        combat: Option<bool>,
    },
    GainLife {
        whose: Who,
    },
    /// `a spell or ability causes its controller to gain life`: "If a
    /// spell or ability would cause its controller to gain life, ..."
    /// (Rain of Gore).
    GainLifeByOwn,
    /// `an opponent loses life during your turn`: "If an opponent would
    /// lose life during your turn, ..." (`your_turn` sets the ability's
    /// condition).
    LoseLife {
        whose: Who,
        your_turn: bool,
    },
    Draw {
        whose: Who,
        library_empty: bool,
        /// `except first in draw step`: "except the first one you draw in
        /// each of your draw steps" (Bard, King of Dale).
        except_first: bool,
        /// `target player draws`: "if target player would draw a card"
        /// (Plagiarize), the ability's `n`th target.
        target: Option<u8>,
    },
    /// `you draw cards`: "if you would draw one or more cards".
    DrawMany {
        whose: Who,
    },
    /// `opponent mills`: "If an opponent would mill one or more cards".
    Mill {
        whose: Who,
    },
    /// `creature you control connives`, `... explores`.
    Connive {
        what: Filter,
    },
    Explore {
        what: Filter,
    },
    /// `card put into your graveyard`; `card or token put into your
    /// graveyard` ("If a card or token would be put into your graveyard
    /// from anywhere").
    ToGraveyard {
        whose: Who,
        from_battlefield: bool,
        tokens: bool,
        /// `card you didnt control put into an opponent's graveyard`: "If a
        /// card you didn't control would be put into an opponent's
        /// graveyard from anywhere" (Valgavoth, Terror Eater).
        not_yours: bool,
        /// `card put into enchanted player's graveyard` (Wheel of Sun and
        /// Moon).
        enchanted: bool,
    },
    /// `instant or sorcery card put into a graveyard`: "If an instant or
    /// sorcery card would be put into a graveyard from anywhere".
    FilteredToGraveyard(Filter),
    /// `tokens created under your control`, `creature tokens created
    /// under your control`; `effect` (`... by an effect`) prints "If an
    /// effect would create one or more tokens under your control".
    CreateTokens {
        creature: bool,
        effect: bool,
        /// `artifact tokens created under your control`.
        artifact: bool,
        /// `artifact tokens you create`: "If you would create one or more
        /// artifact tokens, instead create ...".
        you: bool,
        /// `Treasure tokens you create`: "If you would create one or more
        /// Treasure tokens, ..." (Xorn).
        treasure: bool,
    },
    /// `this put into a graveyard`: "If ~ would be put into a graveyard
    /// from anywhere" (CR 113.6b).
    ThisToGraveyard,
    /// `you flip coins`: "the first time you flip one or more coins each
    /// turn" with `first each turn win` (Edgar, King of Figaro; CR 705).
    FlipCoins,
    /// `you proliferate: double`: "If you would proliferate, proliferate
    /// twice instead." (Tekuthal, Inquiry Dominus; CR 701.27).
    Proliferate,
    /// `a player begins extra turn: skip`: "If a player would begin an
    /// extra turn, that player skips that turn instead." (Ugin's Nexus).
    BeginExtraTurn,
    /// `tapped for mana permanent you control`: "If you tap a permanent for
    /// mana, it produces ... instead" (CR 106.12; `double`, `triple`).
    TappedForMana {
        what: Filter,
    },
    /// `+1/+1 counters put on creature you control`; `+1/+1 counters you
    /// put on ...` ("If you would put one or more +1/+1 counters on ...").
    PlusCounters {
        on: Filter,
        you: bool,
        /// `: double on it`, `: plus one on that creature` (rendering
        /// only): the other of the two ways Oracle names the creature,
        /// "twice that many +1/+1 counters are put on it instead"
        /// (Corpsejack Menace), "that many plus one +1/+1 counters are put
        /// on that creature instead" (Conclave Mentor).
        named: bool,
    },
    /// `counters put on permanent you control` ("If one or more counters
    /// would be put on ..."), `counters put by effect on ...` ("If an
    /// effect would put one or more counters on ..."), `counters you put
    /// on ...` ("If you would put one or more counters on ...").
    AnyCounters {
        on: Filter,
        by: antikythera_core::card::CountersBy,
        /// `charge counters you put on artifact you control`: one kind
        /// only ("If you would put one or more charge counters on an
        /// artifact you control", Lt. Cmdr. Geordi La Forge).
        kind: Option<antikythera_core::card::CounterKind>,
    },
    Destroy {
        to: Affects,
    },
    /// `target 1 dies`: "If that creature would die".
    Dies {
        to: Affects,
    },
    Enters,
    /// `each Dragon you control enters`: "Each Dragon you control enters
    /// with an additional +1/+1 counter on it"; without `each`, `other
    /// creature you control enter` ("Other creatures you control enter
    /// with an additional +1/+1 counter on them ...").
    OthersEnter {
        what: Filter,
        each: bool,
    },
    /// `nontoken creature enter not cast`: "If a nontoken creature would
    /// enter and it wasn't cast, ..." (Containment Priest).
    EntersUncast(Filter),
}

/// Where "Prevent all damage" names a damage source (CR 609.7).
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum DamageWording {
    /// `damage from S to A this turn`: "that would be dealt to A by S this
    /// turn".
    #[default]
    Dealt,
    /// `damage to A this turn from S`: "that would be dealt to A this turn
    /// by S" (Vine Snare).
    DealtLate,
    /// `damage S would deal to A this turn`: "[that] S would deal to A this
    /// turn" (Goblin Furrier; no "that" after a target).
    WouldDeal,
    /// `damage bare S would deal ...`: the same without "that" ("prevent
    /// all combat damage non-Soldier creatures would deal this turn",
    /// Frontline Strategist).
    WouldDealBare,
    /// `damage this turn to A [from S]`: "that would be dealt this turn to
    /// A [by S]" (Divine Light).
    TurnFirst,
    /// `damage would be dealt to A` (a static replacement): "If A would be
    /// dealt damage, ..." (Unbreathing Horde).
    WouldBeDealt,
    /// `damage from source S to A`: an instant or sorcery source named
    /// "source", not "spell" ("If an instant or sorcery source you control
    /// would deal damage ...", Pyromancer's Swath).
    FromSource,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum Affects {
    /// `except from <filter>` after an effect's `prevent all ... this turn`
    /// (a damage source only): any source but those ("Prevent all combat
    /// damage that would be dealt this turn except combat damage that
    /// would be dealt by enchanted creatures and enchantment creatures.").
    Except(Filter),
    Any,
    This,
    You,
    Players(Who),
    Objects(Filter),
    YouAnd(Filter),
    /// `you andor permanent you control`: the same as `you and`, printed
    /// "you and/or permanents you control" (Harm's Way).
    YouAndOr(Filter),
    /// `you or creature you control`: the same as `you and`, printed "you
    /// or a creature you control" (Hedron-Field Purists).
    YouOr(Filter),
    /// `opponent and permanent an opponent controls`: "an opponent or a
    /// permanent an opponent controls".
    OpponentsAnd(Filter),
    Target(usize),
    /// `that target 1`: the same target named again, "that creature".
    ThatTarget(usize),
    /// `up to 2 target creature`: several targets, each locked by an
    /// effect of its own.
    Targets(usize, usize),
    /// `creature except target creature`: "creatures other than target
    /// creature" (Terrifying Presence).
    OtherThanTarget(Filter, usize),
    /// `chosen red source`: "a red source of your choice", a damage source
    /// chosen as the effect is created (CR 609.7a).
    Chosen(Filter),
    /// `creature dealt damage this way`: "a creature dealt damage this
    /// way", each permanent the resolution dealt damage to (CR 608.2c).
    DamagedThisWay,
    /// `permanent dealt damage this way`: "a permanent dealt damage this
    /// way" (Underworld Fires, Spikefield Hazard), the same permanents.
    PermanentDamagedThisWay,
    /// `that player and permanent that player controls`: "that player or
    /// a permanent that player controls", the triggering player locked in
    /// as the effect is created (Lightning, Army of One).
    ThatPlayerAnd,
    /// `permanent dealt damage by this`: "a permanent dealt damage by
    /// Torch the Tower", the same permanents worded after the spell (a
    /// paragraph of its own).
    DamagedByThis,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum Trigger {
    /// `when you control no Island`: a state trigger (CR 603.8), "When you
    /// control no Islands".
    State(StaticCond),
    Enters(TriggerObj),
    Dies(TriggerObj),
    /// `when enchanted dies or is put into exile`: leaves the battlefield
    /// for a graveyard or exile. `when this dies or is put into exile from
    /// battlefield` prints "... is put into exile from the battlefield"
    /// (the God-Eternals; wording only, the bool).
    DiesOrExiled(TriggerObj, bool),
    /// `at beginning of every upkeep`: "At the beginning of each upkeep"
    /// (each player's, worded without "player's", as werewolves are).
    EveryStep(Step),
    /// `at beginning of each of your postcombat main`: "At the beginning
    /// of each of your postcombat main phases" (Neheb, the Eternal; CR
    /// 505.1a): your postcombat main phases, an additional one too.
    EachOfYourPostcombatMain,
    /// `at beginning of each of your main`: "At the beginning of each of
    /// your main phases" (Frontier Siege; CR 505.1): every main phase of
    /// yours, an additional one too.
    EachOfYourMain,
    /// `at beginning of each player's end step`: "At the beginning of each
    /// player's end step" (`each end step` prints "the end step"); the
    /// same trigger.
    EachPlayersEndStep,
    /// `at beginning of each player's combat`: "At the beginning of combat
    /// on each player's turn" (Peace in Our Time); the same trigger as
    /// `each combat`.
    EachPlayersCombat,
    /// `whenever creature or artifact you control is put into a graveyard
    /// from the battlefield`, `when enchanted artifact is put into a
    /// graveyard`: the `Dies` trigger worded so whatever the filter
    /// ("dies" prints only for creatures). Wording only.
    PutInGraveyard {
        obj: TriggerObj,
        from_battlefield: bool,
    },
    BeginningOfStep {
        step: Step,
        whose: Who,
    },
    /// `at beginning of next upkeep`: a delayed trigger's "at the beginning
    /// of the next upkeep" (Aang, at the Crossroads), the same as `at
    /// beginning of the next turn's upkeep` printed without "turn's".
    NextUpkeep,
    /// `at beginning of your next main phase`: a delayed trigger's "at the
    /// beginning of your next main phase" (Mana Sculpt): the controller's
    /// next precombat or postcombat main phase, whichever comes first.
    NextMainPhase,
    /// `at beginning of enchanted controller's upkeep`: "At the beginning
    /// of the upkeep of enchanted creature's controller".
    AttachedStep(Step),
    /// `at beginning of chosen player's upkeep`: "At the beginning of the
    /// chosen player's upkeep" (The Rack).
    ChosenStep(Step),
    /// `at beginning of their next upkeep`: "at the beginning of their
    /// next upkeep" in a delayed trigger (Phytotitan): the step of the
    /// owner of the object it is about.
    TheirNextStep(Step),
    /// `that player's next end step`: the same, printed "at the beginning
    /// of that player's next end step" (The Eternal Wanderer, after "under
    /// its owner's control").
    ThatPlayersNextStep(Step),
    /// `at beginning of that turn's end step`: "At the beginning of that
    /// turn's end step" after "Take an extra turn after this one."
    /// (Chance for Glory): the extra turn's.
    ThatTurnsStep(Step),
    Attacks(TriggerObj),
    /// "Whenever a creature you control attacks alone".
    AttacksAlone(TriggerObj),
    /// `whenever creature you control attacks a player alone`.
    AttacksPlayerAlone(TriggerObj),
    /// `whenever you attack` (`min` 1), `whenever you attack with 3 or
    /// more creatures`, `whenever this and at least 2 other creatures
    /// attack` (battalion: `this`, `min` 3).
    AttacksWith {
        this: bool,
        min: u8,
    },
    /// `whenever you attack with creatures with total power 12 or greater
    /// first time each turn` ("... for the first time each turn": only
    /// once each turn).
    AttacksWithPower {
        power: u16,
        first: bool,
    },
    /// `whenever a player attacks with 3 or more creatures`, `whenever an
    /// opponent attacks with 2 or more creatures`.
    PlayerAttacksWith {
        whose: Who,
        min: u8,
    },
    /// `whenever one or more creatures you control attack`: the older
    /// wording of `whenever you attack` (CR 508.1m), the same trigger.
    CreaturesYouControlAttack,
    /// `when this is put into a graveyard from anywhere`: "When Purity is
    /// put into a graveyard from anywhere" (CR 603.6a), triggering from
    /// the graveyard.
    ThisToGraveyard,
    /// `whenever 2 or more creatures your opponents control attack`: the
    /// older wording of `whenever an opponent attacks with 2 or more
    /// creatures` (one opponent), the same trigger.
    OpponentCreaturesAttack(u8),
    /// `whenever 2 or more creatures attack`: "Whenever two or more
    /// creatures attack" (Argent Dais), the wording of `whenever a player
    /// attacks with 2 or more creatures` (only the active player attacks,
    /// CR 508.1), the same trigger.
    CreaturesAttack(u8),
    /// `whenever one or more suspected creature you control attack`: the
    /// older wording of `whenever you attack with one or more ...`;
    /// `... attack a player` (`true`: "Whenever one or more Merfolk you
    /// control attack a player", Attuma); the number is the least that
    /// attack (`whenever 2 or more creature you control attack a player`:
    /// "Whenever two or more creatures you control attack a player",
    /// Horn of the Mark; 1 is "one or more").
    OneOrMoreAttack(Filter, bool, u8),
    /// `whenever this attacks and isn't blocked`.
    AttacksUnblocked(TriggerObj),
    /// `whenever this attacks for the first time each turn`.
    AttacksFirstTime(TriggerObj),
    /// `whenever this becomes blocked`.
    BecomesBlocked(TriggerObj),
    /// `whenever this blocks or becomes blocked`.
    BlocksOrBlocked(TriggerObj),
    /// `whenever this blocks a creature with flying`, `whenever this
    /// becomes blocked by a creature`, `whenever this blocks or becomes
    /// blocked by a nonblack creature`: once per blocking pair, the other
    /// creature being "that creature" (CR 509.3b, 509.3d).
    BlockPair {
        obj: TriggerObj,
        other: Box<Filter>,
        blocks: bool,
        blocked: bool,
        /// `... by one or more Orc`: once, not once per pair.
        any: bool,
        /// `whenever a creature with deathtouch blocks or becomes blocked
        /// by this`: the other creature named first ("Whenever a creature
        /// with deathtouch blocks or becomes blocked by this creature",
        /// Mirror Shield); wording only.
        other_first: bool,
    },
    /// `whenever this attacks or blocks`.
    AttacksOrBlocks(TriggerObj),
    /// `when this leaves the battlefield`.
    Leaves(TriggerObj),
    /// `whenever this or creature you control leaves the battlefield
    /// without dying`.
    LeavesWithoutDying(TriggerObj),
    /// `when this is exiled while crafting`: "When this creature is
    /// exiled from the battlefield while you're activating a craft
    /// ability" (Market Gnome).
    ExiledWhileCrafting,
    /// `whenever other nonland permanent you control is returned to hand`:
    /// "... is returned to its owner's hand".
    ReturnedToHand(TriggerObj),
    /// `whenever you sacrifice other permanent`, `whenever a player
    /// sacrifices creature`, `when you sacrifice this` (CR 701.21).
    Sacrificed {
        obj: TriggerObj,
        whose: Who,
    },
    Blocks(TriggerObj),
    /// `whenever this blocks 2 or more creatures`: "Whenever this creature
    /// blocks two or more creatures" (Lairwatch Giant).
    BlocksMany(TriggerObj, u8),
    /// `whenever one or more creatures block`: "Whenever one or more
    /// creatures block" (Tide of War), any player's, once per declaration.
    CreaturesBlock,
    DealsCombatDamageToPlayer(TriggerObj),
    /// `whenever this attacks an opponent`: "Whenever Kaalia attacks an
    /// opponent" (a player, not a planeswalker or battle).
    AttacksOpponent(TriggerObj),
    /// `deals combat damage to a player or battle` (CR 310.6).
    DealsCombatDamageToPlayerOrBattle(TriggerObj),
    /// `deals combat damage to a player or planeswalker`.
    DealsCombatDamageToPlayerOrPlaneswalker(TriggerObj),
    /// `whenever this attacks a battle` (CR 310.5).
    AttacksBattle(TriggerObj),
    /// `when you unlock this door` (CR 709.5h).
    UnlocksDoor,
    /// `chapter 1, 2`: a Saga's chapter ability (CR 714.2), printed as
    /// its chapter numbers in Roman numerals, "I, II — ...".
    Chapter(Vec<u8>),
    /// `when this becomes level 2` (CR 716.2c).
    BecomesLevel(u8),
    /// `whenever you fully unlock a Room` (CR 709.5i).
    FullyUnlocks,
    /// `deals combat damage to defending player`: the same trigger, worded
    /// with "defending player" (combat damage to a player is dealt to the
    /// defending player, CR 510.1).
    DealsCombatDamageToDefending(TriggerObj),
    GainsLife {
        whose: Who,
    },
    /// `whenever an opponent loses life`, `whenever a player loses life`.
    LosesLife {
        whose: Who,
    },
    /// `whenever you gain life first time each turn`: "Whenever you gain
    /// life for the first time each turn".
    GainsLifeFirst {
        whose: Who,
    },
    /// `whenever you lose life first time each turn`: "Whenever you lose
    /// life for the first time each turn".
    LosesLifeFirst {
        whose: Who,
    },
    /// `whenever you surveil first time each turn`: "Whenever you surveil
    /// for the first time each turn" (Whispering Snitch).
    SurveilsFirst {
        whose: Who,
    },
    /// `whenever day becomes night or night becomes day` (CR 731.1a).
    DayNight,
    /// `whenever you roll dice`: "Whenever you roll one or more dice".
    RollsDice {
        whose: Who,
    },
    /// `when you roll natural 20`: "When you roll a natural 20" (Critical
    /// Hit; CR 706.2).
    RollsNatural {
        result: u8,
    },
    /// `whenever you win a coin flip`.
    WinsFlip {
        whose: Who,
    },
    /// `whenever you cast instant or sorcery spell`; `whenever you cast or
    /// copy instant or sorcery spell` (`or_copy`, magecraft).
    CastsSpell {
        whose: Who,
        noncreature: bool,
        instant_or_sorcery: bool,
        or_copy: bool,
    },
    BecomesTarget(TriggerObj),
    /// Ward's trigger: "becomes the target of a spell or ability an
    /// opponent controls".
    TargetedByOpponent,
    /// `whenever a player or permanent becomes targeted by your ability`:
    /// "Whenever a player or permanent becomes the target of an ability
    /// you control" (Loki, God of Mischief).
    TargetedByYourAbility,
    /// `whenever this becomes targeted first time each turn`: "Whenever
    /// this creature becomes the target of a spell or ability for the first
    /// time each turn" (the spell or ability is `that spell`).
    TargetedFirstTime,
    /// Valiant's trigger, `whenever this becomes targeted by you first time
    /// each turn`: "becomes the target of a spell or ability you control
    /// for the first time each turn".
    TargetedByYouFirstTime,
    /// `when this is turned face up`, `whenever permanent is turned face
    /// up`, `whenever this or Detective you control is turned face up`
    /// (CR 708.8).
    TurnedFaceUp(TriggerObj),
    /// `whenever this becomes targeted`: printed "Whenever" (most
    /// creatures) where `when ...` prints "When".
    BecomesTargetWhenever(TriggerObj),
    BecomesTapped(TriggerObj),
    /// `whenever this becomes tapped for teamwork`: "Whenever Agent Maria
    /// Hill becomes tapped to pay a teamwork cost".
    TappedForTeamwork(TriggerObj),
    BecomesUntapped(TriggerObj),
    /// `whenever one or more +1/+1 counters put on this`: "Whenever one or
    /// more +1/+1 counters are put on this creature" (CR 122.1).
    CountersPut {
        obj: TriggerObj,
        kind: CounterKind,
    },
    /// `when nth 4 plan counter put on this`: "When the fourth plan
    /// counter is put on this enchantment".
    NthCounterPut {
        kind: CounterKind,
        n: u32,
    },
    /// `when last time counter removed from this while exiled`: "When the
    /// last time counter is removed from this card while it's exiled"
    /// (Riftmarked Knight; with `triggered from exile`).
    LastCounterRemoved {
        kind: CounterKind,
    },
    /// `whenever +1/+1 counter removed from this`: "Whenever a +1/+1
    /// counter is removed from this creature" (once per counter; `counter
    /// removed from this` for any kind); `whenever one or more loyalty
    /// counters removed from this`: once per removal, `that much` their
    /// number (Chandra, Fire Artisan).
    CountersRemoved {
        obj: TriggerObj,
        kind: CounterKind,
        one_or_more: bool,
    },
    /// `whenever you put one or more +1/+1 counters on creature you
    /// control`: "Whenever you put one or more +1/+1 counters on a creature
    /// you control"; `... one or more counters on ...` (any kind).
    YouPutCounters {
        obj: TriggerObj,
        kind: Option<CounterKind>,
        /// `... on one or more other Hero you control`: "on one or more
        /// other Heroes you control" (Invisible Woman; wording only).
        many: bool,
    },
    /// `whenever Aura becomes attached to this`: "Whenever an Aura becomes
    /// attached to this creature".
    BecomesAttachedTo(Filter),
    /// `whenever Aura you control becomes attached to nonland permanent an
    /// opponent controls at most its mana value`: "Whenever an Aura you
    /// control becomes attached to a nonland permanent an opponent
    /// controls with mana value less than or equal to that Aura's mana
    /// value" (`TriggerSpec::AuraAttachedTo`).
    AuraAttachedTo {
        aura: Box<Filter>,
        to: Box<Filter>,
        mv_at_most_aura: bool,
    },
    /// `whenever enchanted land is tapped for mana: add {G}`: "Whenever
    /// enchanted land is tapped for mana, its controller adds an
    /// additional {G}." A triggered mana ability (CR 605.1b); its effects
    /// are mana for the tapped permanent's controller, nothing else.
    /// `is tapped for {C}` / `is tapped for chosen` (the kind it must
    /// make), then `passive` ("Whenever a Forest is tapped for mana, its
    /// controller adds an additional {G}.") and `additional` ("Whenever you
    /// tap a Swamp for mana, add an additional {B}."): the form.
    TappedForMana(TriggerObj, antikythera_core::card::ManaTriggerForm),
    /// `whenever you tap this for mana`, `whenever a player taps land for
    /// mana`, `whenever an opponent taps Mountain for mana`: not a mana
    /// ability (its effects use the stack, CR 605.1b).
    TapsForMana {
        what: TriggerObj,
        whose: Who,
    },
    /// `when enchanted creature becomes targeted by spell` ("When enchanted
    /// creature becomes the target of a spell"), `whenever permanent you
    /// control becomes targeted by opponent` ("... the target of a spell or
    /// ability an opponent controls"), `... by opponent spell`.
    TargetedBy {
        obj: TriggerObj,
        spells: bool,
        whose: Who,
        whenever: bool,
        /// `whenever creature you control or spell becomes targeted by
        /// opponent`: "Whenever a creature you control or a creature spell
        /// you control becomes the target of ..." (Surrak, Elusive Hunter).
        or_spell: bool,
        /// `becomes targeted by instant or sorcery spell`: "... the target
        /// of an instant or sorcery spell".
        spell: Option<Box<Filter>>,
    },
    /// `whenever this is dealt damage`.
    DealtDamage(TriggerObj),
    /// `when you discard this`: "When you discard this card".
    DiscardsThis,
    /// `when a spell or ability an opponent controls causes you to discard
    /// this`: "When a spell or ability an opponent controls causes you to
    /// discard this card" (CR 701.9b).
    DiscardedByOpponent,
    /// `whenever this is dealt 3 or more damage`.
    DealtDamageAtLeast(TriggerObj, u32),
    /// `whenever this deals 4 or more damage`: one damage event of at
    /// least that much.
    DealsDamageAtLeast(TriggerObj, u32),
    /// `whenever this deals 6 or more damage to an opponent` (`this`),
    /// `whenever an opponent is dealt 3 or more damage by a single source`
    /// (`TriggerSpec::OpponentDealtAtLeast`).
    OpponentDealtAtLeast {
        this: bool,
        n: u32,
    },
    /// `when that creature dies under your control this turn` (a delayed
    /// trigger about an object).
    DiesUnderYourControl,
    /// `when that creature is put into your graveyard this turn` (a
    /// delayed trigger about an object it owns being yours: Saffi
    /// Eriksdotter).
    DiesToYourGraveyard,
    /// `whenever this is dealt combat damage`.
    DealtCombatDamage(TriggerObj),
    /// `whenever this deals damage to creature`, `... to player`, `... to
    /// opponent`, `... deals combat damage to creature`.
    DealsDamage {
        obj: TriggerObj,
        to: antikythera_core::card::DamageTo,
        combat: bool,
    },
    /// `whenever this deals damage to Vampire`, `... to Goblin or Orc`:
    /// the damaged permanent, matching the filter, is "that creature".
    DealsDamageTo {
        obj: TriggerObj,
        filter: Box<Filter>,
    },
    /// `whenever you cast artifact spell`, `whenever a player casts
    /// multicolored spell`.
    CastsFiltered {
        whose: Who,
        filter: Filter,
        /// `from hand`: "... spell from your hand".
        from: antikythera_core::card::SpellFrom,
    },
    /// `when this exploits a creature` (CR 702.110).
    Exploits,
    /// `when this becomes plotted` (CR 702.170): "When this card becomes
    /// plotted".
    BecomesPlotted,
    /// `whenever you foretell a card` (CR 702.143a).
    Foretells,
    /// `whenever you draw your second card each turn`; `... card in a
    /// turn` prints that way ("When you draw your third card in a turn").
    DrawsNth {
        whose: Who,
        n: u8,
        in_a_turn: bool,
        /// `whenever you draw your first or second card each turn`: the
        /// `n`th card or the next.
        or_next: bool,
    },
    /// A trigger that would print "Whenever" printed "When" ("When this
    /// creature blocks, return it to its owner's hand"): written `when`.
    When(Box<Trigger>),
    /// `when you next cast instant or sorcery spell` (in a delayed
    /// trigger, followed by `this turn`): "When you next cast an instant
    /// or sorcery spell this turn" (CR 603.7c), once.
    Next(Box<Trigger>),
    /// The "one or more" form of a per-object trigger (CR 603.2c): `one or
    /// more creature card put into your graveyard from anywhere` ("one or
    /// more creature cards are put into your graveyard from anywhere"),
    /// `one or more creature you control become tapped`.
    Batch(Box<Trigger>),
    /// The per-object form of a "one or more" trigger: `a card leaves your
    /// graveyard` ("Whenever a card leaves your graveyard", once per card),
    /// `you put a +1/+1 counter on other creature` ("Whenever you put a
    /// +1/+1 counter on another creature", the older wording).
    Each(Box<Trigger>),
    /// `at beginning of the end step on your next turn` (a delayed
    /// trigger): "At the beginning of the end step on your next turn".
    OnNextTurn(Box<Trigger>),
    /// `when you cycle this` ("When you cycle this card"), `whenever you
    /// cycle a card`, `whenever you cycle another card`, `whenever you
    /// cycle or discard a card` (CR 702.29).
    Cycles {
        this: bool,
        another: bool,
        or_discard: bool,
    },
    /// `when you cast this` ("When you cast this spell", CR 603.2) and
    /// `when you cast or cycle this` ("When you cast or cycle ~").
    CastThis {
        or_cycle: bool,
    },
    /// `whenever you sacrifice other Eldrazi` ("Whenever you sacrifice
    /// another Eldrazi").
    Sacrifices(Filter),
    /// `whenever you cast your second spell each turn`, `... your first
    /// spell each turn`, `... a spell other than your first spell each
    /// turn`, `... your first spell during each opponent's turn`.
    CastsNth {
        whose: Who,
        nth: antikythera_core::card::SpellOrdinal,
    },
    /// `when this enters and whenever you cast ...`: one ability, two
    /// trigger events.
    Either(Box<Trigger>, Box<Trigger>),
    /// `whenever you cast black spell or whenever Swamp you control
    /// enters`: one ability, two trigger events, printed joined with "or"
    /// ("Whenever you cast a black spell or a Swamp you control enters",
    /// "Whenever an opponent sacrifices a nontoken permanent or discards a
    /// permanent card"). Means the same as `Either`.
    EitherOr(Box<Trigger>, Box<Trigger>),
    /// `when haunted dies`: "When the creature this card haunts dies"
    /// (CR 702.55b), a card with `haunt`; `when this enters or haunted
    /// dies`: "When this creature enters or the creature it haunts dies".
    HauntedDies,
    /// `when this enters or dies`, `whenever this enters or attacks`,
    /// `when this enters or leaves the battlefield`, `when this enters or
    /// is turned face up`: one ability, two events of the source, printed
    /// with the subject once. `whenever` is the word written (Oracle
    /// mostly says "When", "Whenever" with `attacks`).
    Or {
        first: Box<Trigger>,
        second: Box<Trigger>,
        whenever: bool,
    },
    /// `whenever one or more artifact you control enter`: once for the
    /// objects entering together (CR 603.2c); `that much` is how many.
    EntersBatch(Filter),
    /// `whenever one or more other creature you control die`, `whenever
    /// one or more permanent you control leave the battlefield` (CR
    /// 603.2c, 603.10a).
    LeavesBatch {
        filter: Filter,
        dies: bool,
    },
    /// `whenever you draw a card`, `whenever a player draws a card`,
    /// `whenever an opponent draws a card` (once per card, CR 121.2).
    /// `... except first in draw step`: "except the first one they draw in
    /// each of their draw steps" (Orcish Bowmasters).
    /// `whenever enchanted opponent draws a card` (Psychic Possession):
    /// `enchanted`; `whenever you draw a card first in draw step` ("your
    /// first card during each of your draw steps", Wiretapping):
    /// `only_first`.
    Draws {
        whose: Who,
        except_first: bool,
        enchanted: bool,
        only_first: bool,
    },
    /// `whenever a player discards a card`, `whenever you discard creature
    /// card` (CR 701.9): the discarded card is the triggering object.
    Discards {
        whose: Who,
        filter: Filter,
    },
    /// `whenever one or more cards leave your graveyard`, `... creature
    /// cards leave your graveyard`: once for the cards leaving together
    /// (CR 603.2c).
    LeavesGraveyard(Filter),
    /// `whenever land card is put into your graveyard from anywhere`.
    PutIntoGraveyard(Filter),
    /// `whenever creature is put into your graveyard from battlefield`:
    /// "Whenever a creature is put into your graveyard from the
    /// battlefield" (a permanent you own; recover, CR 702.59a).
    PutIntoGraveyardFromBattlefield(Filter),
    /// `whenever creature enters from your graveyard`.
    EntersFromGraveyard(Filter),
    /// `when this enters from graveyard`, `whenever this or permanent
    /// enters from graveyard`, `whenever this or creature enters from your
    /// graveyard`, `whenever permanent you control enters from exile`.
    EntersFrom {
        obj: TriggerObj,
        zone: antikythera_core::state::Zone,
        yours: bool,
    },
    /// `whenever you expend 4` (CR 700.14).
    Expends(u8),
    /// `whenever you collect evidence` (CR 701.59).
    CollectsEvidence,
    /// `whenever you manifest dread` (CR 701.62).
    ManifestsDread,
    /// `whenever you discover` (CR 701.57).
    Discovers,
    /// `whenever you give a gift` (CR 702.174).
    GivesGift,
    /// `whenever you solve a Case` (CR 719.3a).
    SolvesCase,
    /// `whenever you forage` (CR 701.61).
    Forages,
    /// `whenever you face a dilemma`: you chose one or more modes for a
    /// spell or ability.
    FacesDilemma,
    /// `whenever an opponent searches their library` (CR 701.19; `you
    /// search your library`, `a player searches their library`).
    Searches {
        whose: Who,
    },
    /// `whenever you play a land` (CR 305.1), `... a land from exile`,
    /// `... or cast a spell` (The Endstone: one ability with both events),
    /// `whenever you play a land from exile or cast a spell from exile`
    /// (Ghost-Spider), `whenever you play a land or cast a spell from
    /// anywhere other than your hand` (Shadow of the Goblin: both).
    PlaysLand {
        whose: Who,
        from: antikythera_core::card::SpellFrom,
        or_cast: bool,
        /// `whenever you play a card`: the older wording of "play a land
        /// or cast a spell" (Null Profusion; `or_cast` set, wording only).
        play_card: bool,
    },
    /// `whenever you untap one or more permanents during your untap
    /// step` (CR 502.3): once for the permanents untapped together, their
    /// number `that much`.
    UntapsDuringUntapStep,
    /// `whenever you cast a spell you don't own` (CR 108.3).
    CastsNotOwned {
        whose: Who,
    },
    /// `whenever enchanted player is dealt damage` (a Curse's player),
    /// `whenever you're dealt combat damage`, `whenever you're dealt
    /// damage`: that player is `that player` ("they").
    PlayerDealtDamage {
        enchanted: bool,
        combat: bool,
        /// Wording only: `whenever combat damage is dealt to you`,
        /// "Whenever combat damage is dealt to you" (Risona, Asari
        /// Commander).
        passive: bool,
    },
    /// `whenever one or more creature you control deal combat damage to a
    /// player`, `... one or more Ally you control ...` (once per player,
    /// CR 603.2c).
    CreaturesDealCombatDamage(Filter),
    /// `whenever one or more Hero you control deal damage to a player`.
    CreaturesDealDamage(Filter),
    /// `whenever a source you control deals noncombat damage to a creature
    /// equal to toughness`: "... to a creature equal to that creature's
    /// toughness" (Taii Wakeen).
    NoncombatDamageEqualToughness,
    /// `when one or more opponents are dealt combat damage during your
    /// turn`: "When one or more of your opponents are dealt combat damage
    /// during your turn" (Fblthp, Impossibly Lost).
    OpponentsDealtCombatDamage {
        your_turn: bool,
    },
    /// `whenever one or more creature your opponents control are dealt
    /// excess noncombat damage` (Magmatic Galleon).
    OpponentsCreaturesExcessNoncombat,
    /// `whenever instant or sorcery spell you control that targets only a
    /// single creature deals damage to that creature` (Imodane).
    SingleTargetSpellDamage,
    /// `whenever a source you control deals noncombat damage to an
    /// opponent` (`yours`), `whenever an opponent is dealt noncombat
    /// damage`, `whenever one or more opponents are dealt noncombat damage`
    /// (`batch`).
    NoncombatDamageToOpponent {
        yours: bool,
        batch: bool,
    },
    /// `whenever an opponent is dealt damage` (War Elemental): any damage.
    OpponentDealtDamage,
    /// `whenever you commit a crime` (CR 700.13), `... during your turn`.
    CommitsCrime {
        your_turn: bool,
    },
    /// `whenever an opponent gains control of a permanent from you`.
    OpponentGainsControl,
    /// `when you lose control of that creature` (in a delayed trigger
    /// about a target: "When you lose control of that Equipment this
    /// turn", Stolen Uniform).
    LosesControl(TriggerObj),
    /// `whenever you turn a permanent face up` (CR 708.8): a permanent you
    /// control is turned face up; it is "it".
    YouTurnFaceUp,
    /// `whenever you discard one or more cards` (CR 603.2c): their number
    /// is `that many`.
    DiscardsBatch {
        whose: Who,
    },
    /// `whenever you sacrifice one or more Food` (CR 603.2c).
    SacrificesBatch(Filter),
    /// `whenever you attack with one or more Faerie`, `whenever you attack
    /// a player with one or more creature with power 4 or greater`
    /// (`player`).
    /// `whenever this and at least 1 other Warrior attack` (Paired
    /// Tactician), `whenever you attack with this and another legendary
    /// creature` (`another`, Merry, Esquire of Rohan).
    AttacksWithOthers {
        filter: Filter,
        min: u8,
        another: bool,
    },
    AttacksWithFilter {
        filter: Filter,
        player: bool,
        /// `whenever you attack with 2 or more Spider` (0 for "one or
        /// more").
        min: u8,
        /// `whenever you attack a player or planeswalker with one or more
        /// ...` (Rigo, Streetwise Mentor; with `player`).
        planeswalkers: bool,
    },
    /// `whenever one or more creatures attack you`, `whenever one or more
    /// of your opponents are attacked`, `whenever one or more creatures
    /// attack one of your opponents` (`each`).
    PlayersAttacked {
        whose: Who,
        each: bool,
    },
    /// `whenever you gain or lose life`, `... during your turn`.
    GainsOrLosesLife {
        your_turn: bool,
    },
    /// `whenever you scry or surveil`.
    ScriesOrSurveils,
    /// `whenever you scry` (CR 701.22).
    Scries,
    /// `whenever this saddles a Mount or crews a Vehicle`.
    CrewsOrSaddles(TriggerObj),
    /// `whenever this crews a Vehicle` (CR 702.122): crew only.
    Crews(TriggerObj),
    /// `whenever this becomes saddled first time each turn`: "Whenever this
    /// creature becomes saddled for the first time each turn".
    BecomesSaddled(TriggerObj),
    /// `whenever creature you control explores` (CR 701.44); `explores
    /// land card` / `explores nonland card` (`Some(true)` / `Some(false)`):
    /// "explores a land card", by what it revealed (Nicanzil).
    Explores(TriggerObj, Option<bool>),
    /// `whenever you tap an untapped creature an opponent controls`: the
    /// filter after `tap` (`untapped` is wording: only an untapped
    /// permanent can be tapped).
    YouTap(Filter),
    /// `whenever you activate an ability of a creature`, `whenever you
    /// activate an exhaust ability`, `whenever an opponent activates a
    /// loyalty ability`.
    Activates {
        whose: Who,
        kind: antikythera_core::card::ActivationKind,
    },
    /// `whenever you activate a loyalty ability of a Chandra planeswalker`,
    /// `... an ability of a Sarkhan planeswalker`, `... an ability of an
    /// Elemental` (`TriggerSpec::ActivatesOfSubtype`).
    ActivatesOf {
        whose: Who,
        sub: String,
        loyalty: bool,
        planeswalker: bool,
    },
    /// `whenever this transforms` (CR 701.27): "Whenever this creature
    /// transforms into <the name of the face this ability is on>".
    Transforms,
    /// `whenever creature you control attacking triggers its ability`:
    /// "Whenever a creature you control attacking causes a triggered
    /// ability of that creature to trigger" (Firebender Ascension); that
    /// ability is the triggering object, "copy that ability".
    AttackTriggersAbility,
    /// `when the chosen creature leaves the battlefield`: the permanent
    /// this one chose earlier ("choose a creature an opponent controls",
    /// Zenos yae Galvus).
    ChosenLeaves,
    /// `whenever you surveil`, `whenever you proliferate`, `whenever you
    /// get one or more energy`, `when this becomes monstrous`: a keyword
    /// action (`TriggerSpec::Acts`).
    Acts {
        action: antikythera_core::card::KeywordAction,
        whose: Who,
    },
    /// `whenever creature attacks you`, `whenever creature with flying
    /// attacks you or a planeswalker you control` (`TriggerSpec::AttacksYou`).
    AttacksYou {
        obj: TriggerObj,
        planeswalkers: bool,
    },
    /// `whenever source an opponent controls deals damage to you`,
    /// `whenever creature deals combat damage to you`, `whenever source
    /// deals damage to this`, `whenever source you control other than this
    /// deals damage to an opponent` (`TriggerSpec::SourceDealsDamage`).
    /// `source`: written "a source" (the filter holds only its controller
    /// and `other`).
    SourceDealsDamage {
        from: Filter,
        source: bool,
        to: antikythera_core::card::DamageVictim,
        combat: bool,
        /// `to one of your opponents` for `to an opponent`: "deals combat
        /// damage to one of your opponents" (Gonti, Night Minister;
        /// wording only).
        one_of: bool,
    },
    /// `whenever this becomes attached to creature`, `whenever this
    /// becomes unattached from permanent` (`TriggerSpec::ThisAttachment`).
    ThisAttachment {
        attached: bool,
    },
    /// `when this is put into your graveyard from your library [named]`
    /// (`TriggerSpec::ThisToGraveyardFrom`).
    ThisToGraveyardFrom {
        from: antikythera_core::state::Zone,
        named: bool,
    },
    /// `when this is put into your hand from your graveyard`
    /// (`TriggerSpec::ThisToHandFromGraveyard`, Golgari Brownscale).
    ThisToHandFromGraveyard,
    /// `whenever card is put into an opponent's graveyard from anywhere`,
    /// `whenever one or more creature cards are put into your graveyard
    /// from your library` (`TriggerSpec::PutIntoGraveyardFrom`).
    PutIntoGraveyardFrom {
        filter: Filter,
        whose: Who,
        from: Option<antikythera_core::state::Zone>,
    },
    /// `whenever one or more cards are put into exile from graveyards andor
    /// the battlefield` (`cards`, either filter the default), `whenever one
    /// or more creature you control andor creature cards in your graveyard
    /// are put into exile` (`TriggerSpec::PutIntoExile`, batched).
    PutIntoExile {
        battlefield: Option<Box<Filter>>,
        graveyard: Option<Box<Filter>>,
        cards: bool,
    },
    /// `whenever you or permanent you control becomes targeted by
    /// opponent`, `whenever you andor permanent you control ...`
    /// (`TriggerSpec::YouOrYoursTargeted`).
    /// `whenever you or another permanent you control ...`: not the
    /// source itself (`another`).
    YouOrYoursTargeted {
        whose: Who,
        and_or: bool,
        another: bool,
    },
    /// `whenever permanent you control transforms into non-Human
    /// creature`, `when equipped creature transforms`
    /// (`TriggerSpec::PermanentTransforms`).
    PermanentTransforms {
        what: TriggerObj,
        into: Option<Box<Filter>>,
    },
    /// `whenever a spell or ability you control counters a spell`
    /// (`TriggerSpec::CountersSpell`).
    CountersSpell {
        whose: Who,
    },
    /// `whenever you become targeted by spell`, `whenever you become
    /// targeted by opponent` (`TriggerSpec::YouTargeted`).
    YouTargeted {
        whose: Who,
        spells: bool,
    },
}

#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum TriggerObj {
    This,
    Filter(Filter),
    /// `this or Ally you control`: "this creature or another Ally you
    /// control" (the filter, the source included).
    ThisOr(Filter),
}

/// How a permission to play from the top of a library words "lands and
/// spells" (`TopMore::wording`).
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum TopWording {
    /// "play lands and cast spells from the top of your library".
    #[default]
    Split,
    /// `cards`: "play cards from the top of your library".
    Cards,
    /// `card`: "play the top card of your library".
    TopCard,
}

/// The rest of a permission to play from the top of a library
/// (`Ability::PlayFromTop`, `Effect::TopPermission`).
#[derive(Clone, Eq, PartialEq, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // one per clause of the text
pub struct TopMore {
    /// `may look top and ...`: "You may look at the top card of your
    /// library any time, and you may ...".
    pub look: bool,
    /// `as long as <condition>` (after the permission): "As long as The
    /// Lunar Whale attacked this turn, you may ...".
    pub cond: Option<StaticCond>,
    /// `flash`: "If you cast a spell this way, you may cast it as though it
    /// had flash."
    pub flash: bool,
    /// `pay life`: "If you cast a spell this way, pay life equal to its
    /// mana value rather than pay its mana cost."
    pub life: bool,
    /// `counter`: "If you cast a creature spell this way, that creature
    /// enters with an additional +1/+1 counter on it." (Mikey & Don).
    pub counter: bool,
    /// `cards`, `card`: how "lands and spells" is worded.
    pub wording: TopWording,
    /// `play from top filtered lands and spells historic`: "You may play
    /// historic lands and cast historic spells from the top of your
    /// library." (Crystal Skull, Isu Spyglass): the lands match the
    /// spells' filter too.
    pub lands_filtered: bool,
}

/// `Effect::TopPermission`: what is permitted until end of turn.
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct TopPlayAst {
    pub lands: bool,
    pub spells: Option<Filter>,
    pub more: TopMore,
}

/// The word before a group in "has all activated abilities of ...":
/// wording only.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum GroupWord {
    /// "of creatures you control ..." (Marvin).
    #[default]
    Bare,
    /// "of all Elf cards in your graveyard".
    All,
    /// "of each other creature with a +1/+1 counter on it".
    Each,
    /// "of the exiled card" (one card exiled with this, Territory Forge).
    The,
    /// "each activated ability of the exiled cards used to craft it"
    /// (Locus of Enlightenment): the cards exiled with this, which craft
    /// links to it (CR 702.167c).
    Crafted,
}

#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Mod {
    AddTypes(Vec<CardType>),
    /// `set type creature`: "is a creature" (its other card types go,
    /// layer 4).
    SetTypes(Vec<CardType>),
    AddLandType(Color),
    SetLandType(Color),
    /// `set land Mountain Forest Plains`: "is a Mountain, Forest, and
    /// Plains" (it has all of them and no others).
    SetLandTypes(Vec<Color>),
    /// `set land chosen`: "is the chosen type" (the basic land type the
    /// source chose as it entered).
    ChosenLandType,
    /// `add chosen type`: "is the chosen type in addition to its other
    /// types"; `add chosen creature type` (`creature`): "the chosen
    /// creature type" (Lifecraft Engine; wording only).
    AddChosenType {
        creature: bool,
    },
    /// `add supertype snow`: "is snow" (CR 205.4).
    AddSupertype(Supertype),
    /// `named "Legitimate Businessperson"`: "... named Legitimate
    /// Businessperson" after what it is (CR 201.1: its other names go).
    SetName(String),
    AddSubtype(String),
    /// `set subtype Spirit`: "is a Spirit" (it loses its other creature
    /// types, CR 205.1b).
    SetSubtype(String),
    /// `add land all`: "is every basic land type in addition to its other
    /// types".
    AddAllLandTypes,
    Control,
    AddColors(Vec<Color>),
    SetColors(Vec<Color>),
    AddKeywords(Vec<Keyword>),
    /// `has ability { <ability line> }`: "has \"{T}: Add {G}.\"" (a quoted
    /// ability, layer 6).
    AddAbility(Box<Ability>),
    /// `loses flying`.
    LosesKeywords(Vec<Keyword>),
    /// `cant have first strike`: "can't have or gain first strike" (the
    /// Archetypes): removed, and applied after every other ability effect,
    /// so nothing gives them back (layer 6).
    CantHaveKeywords(Vec<Keyword>),
    /// `goaded`: "is goaded" (CR 701.15): attacks each combat if able,
    /// and a player other than the source's controller if able.
    Goaded,
    RemoveAllAbilities,
    /// `loses all abilities except mana abilities` (Blood Sun).
    RemoveAllButManaAbilities,
    /// `add subtype every`: "is every creature type"; `add subtype all`:
    /// "is all creature types" (`every` false). Layer 4.
    AllCreatureTypes {
        every: bool,
    },
    /// `same off battlefield`, last: "The same is true for creature spells
    /// you control and creature cards you own that aren't on the
    /// battlefield." (Leyline of Transformation): the static's creature
    /// type parts also apply off the battlefield
    /// (`Modification::OffBattlefieldToo`).
    OffBattlefieldToo,
    /// `loses all creature types` (layer 4).
    NoCreatureTypes,
    /// `loses all land types` (layer 4, CR 205.3i).
    NoLandTypes,
    /// `isnt creature`: "isn't a creature" (layer 4: the card type goes,
    /// its others stay; the Theros Gods).
    RemoveTypes(Vec<CardType>),
    /// `isnt legendary`: "isn't legendary" (Aeve, Progenitor Ooze; layer
    /// 4).
    NotLegendary,
    SetPt {
        power: PtValue,
        toughness: PtValue,
    },
    ModifyPt {
        power: i32,
        toughness: i32,
    },
    /// `additional +5/+5`: "gets an additional +5/+5" (Elenda, Saint of
    /// Dusk), the same modification.
    ModifyPtAdditional {
        power: i32,
        toughness: i32,
    },
    /// `+1/+1 count each creature you control`: "gets +1/+1 for each
    /// creature you control".
    ModifyPtPer {
        power: i32,
        toughness: i32,
        count: Num,
    },
    SwitchPt,
    CdaColors(Vec<Color>),
    /// `set color chosen`: "is the chosen color" (chosen as the source
    /// entered).
    ChosenColor,
    /// `has protection from chosen color`.
    ProtectionFromChosen,
    /// `has protection from chosen quality`: "has protection from each
    /// mana value of the chosen quality" (Lavabrink Venturer, after `as
    /// this enters choose odd or even`).
    ProtectionFromChosenQuality,
    /// `has protection from each color among permanent you control`
    /// (Empty-Shrine Kannushi; `Modification::ProtectionFromColorsYouControl`).
    ProtectionFromColorsYouControl,
    /// `has all activated abilities of [all|each] <count>`: "has all
    /// activated abilities of all Elf cards in your graveyard" (layer 6):
    /// those of the objects the count counts (permanents, cards in a
    /// graveyard or all graveyards, cards exiled with this). `the exiled
    /// card` is `exiled with this` printed "the exiled card".
    /// `has all activated abilities as long as on battlefield of ...`
    /// prints "As long as this creature is on the battlefield, it has
    /// ..." (Necrotic Ooze; wording only).
    ActivatedOf {
        from: CountExpr,
        word: GroupWord,
        while_here: bool,
        /// `once each turn`: "You may activate each of those abilities
        /// only once each turn." (`CardDef::granted_once`).
        once: bool,
        /// `except mana abilities`: "... except mana abilities" (Sharkey,
        /// Tyrant of the Shire; `Modification::AddNonmanaActivatedOf`).
        except_mana: bool,
    },
    /// `base X <count>`, `base each <count>`: "has base power and
    /// toughness X/X, where X is your life total" (Aettir and Priwen),
    /// "have base power and toughness each equal to the number of
    /// creatures you control" (Porcelain Gallery): base power and
    /// toughness set from a count in layer 7b (CR 613.4b), counted for
    /// the static ability's controller as the layer applies. `each` is
    /// wording only.
    BaseCount {
        count: CountExpr,
        each: bool,
    },
    /// `cda pt <count> [+N]`, `cda power <count>`, `cda toughness
    /// <count>`: a characteristic-defining ability (CR 604.3).
    CdaPt {
        count: CountExpr,
        sets: antikythera_core::card::CdaSets,
        plus_toughness: i32,
        /// `cda noun power ...`: "This creature's power is equal to ..."
        /// where Oracle names the card's noun rather than the card
        /// (wording only).
        noun: bool,
    },
}

/// How a back-reference to a group named earlier in the ability is
/// printed (`Recipient::Those`).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum Those {
    /// `them`: "them" as an object, "they" as a subject.
    Them,
    /// `exiled them`: the cards this resolution exiled, still in exile,
    /// printed "them" ("Exile any number of creatures you control, then
    /// return them to the battlefield ...", Another Round).
    Exiled,
    /// `all exiled this way`: `Exiled` printed "all cards exiled this
    /// way" ("Then put all cards exiled this way into their owners'
    /// hands.", Worlds Within Worlds).
    ExiledAll,
    /// `those spells`: the spell copied and its copies, after `copy that
    /// spell` ("If you do, those spells gain wither.", Spinerock Tyrant).
    Spells,
    /// `those creatures`.
    Creatures,
    /// `those permanents`.
    Permanents,
    /// `controlled this way`, a count after "target opponent gains
    /// control of ...": "for each one they gained control of this way"
    /// (Coveted Falcon).
    Controlled,
}

/// Where `Effect::CopySpells` prints "You may choose new targets for the
/// copy." (wording only).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default)]
pub enum NewTargetsAt {
    /// Right after the copy ("Copy it. You may choose new targets for the
    /// copy.").
    #[default]
    Copy,
    /// `new targets if you do`: "you may copy it. If you do, you may choose
    /// new targets for the copy." and a keyword the copy gains after it:
    /// "If the copy is a permanent spell, it gains haste." (Spider-Verse).
    IfYouDo,
    /// `new targets later`: after the sentence that follows ("you may copy
    /// it. If you do, those spells gain wither. You may choose new targets
    /// for the copy.", Spinerock Tyrant).
    Later,
    /// `and new target`: "you may copy this spell and may choose a new
    /// target for the copy" (Sevinne's Reclamation; wording only).
    AndOne,
    /// `additional new targets`: "copy that spell an additional time. You
    /// may choose new targets for the copy." (Howl of the Horde: one
    /// copy, after another effect's; wording only).
    Additional,
}

#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum Recipient {
    /// The `n`th target (0-based), declared by its first mention; printed
    /// as "it" after that.
    Target(usize),
    /// `each creature blocking it`: the creatures blocking the triggering
    /// creature (or this one).
    BlockingIt,
    /// `each creature that convoked it` (CR 702.51c).
    Convoked,
    /// Targets `first..first + count` as one subject ("up to two target
    /// creatures each get +1/+0").
    Targets(usize, usize),
    /// `controller of that target 1`: "that creature's controller".
    ThatControllerOf(usize),
    /// `controller of target instant or sorcery spell`: "the controller of
    /// target instant or sorcery spell" (Meletis Charlatan), the target
    /// declared there.
    TargetController(usize),
    /// "that player" after "Return target permanent to its owner's hand":
    /// the owner of the `n`th target, printed "that player" (Recoil's
    /// "Then that player discards a card").
    ThatOwner(usize),
    /// "that player" after a target permanent "an opponent controls": the
    /// controller of the `n`th target, printed "that player" (Boseiju, Who
    /// Endures: "That player may search their library ...").
    ThatController(usize),
    /// `that opponent` after a target permanent "an opponent controls":
    /// its controller as it was targeted, printed "that opponent" (Rules
    /// of Acquisition: "Gain control of target nonland permanent an
    /// opponent controls. That opponent draws three cards.").
    ThatOpponent(usize),
    /// `controller of the target 1`: "the creature's controller".
    TheControllerOf(usize),
    /// `the target 1`: the `n`th target, "the creature" (Dark Temper's
    /// "destroy the creature instead").
    TheTarget(usize),
    /// `the chosen target 1`: "the chosen creature", a target declared by
    /// "choose target creature" (Vengeful Villagers).
    ChosenTarget(usize),
    /// `the full target 1`, `the chosen full target 1`: the `n`th target
    /// named by its whole filter, "the creature you control", "the chosen
    /// creature you control" (after "Choose target creature you control
    /// and target creature you don't control.").
    TheTargetFull(usize, bool),
    /// `the chosen targets`: targets `first..first + count`, "the chosen
    /// creatures" ("Then the chosen creatures fight each other.").
    ChosenTargets(usize, usize),
    /// `each chosen targets`: the same targets, "each chosen creature"
    /// ("Return each chosen creature to your hand.", The Eagles Are
    /// Coming!).
    EachChosenTargets(usize, usize),
    /// `controller of the creature` in a triggered ability: the triggering
    /// object's controller, "the creature's controller" (Creature Bond).
    TheTriggeringController,
    /// The `n`th target again, printed as "that creature" (Act of
    /// Treason's "Untap that creature").
    ThatTarget(usize),
    /// `the other target 2`: the `n`th target, printed "the other" (after
    /// `Effect::PickTarget`: "put two +1/+1 counters on the other").
    OtherTarget(usize),
    /// `its controller`: the controller of the `n`th target (the last one
    /// declared when written).
    ControllerOf(usize),
    /// `its owner`.
    OwnerOf(usize),
    /// The source's owner: the subject carried after `owner shuffles
    /// this into library` (`... and draws 3 cards`: "Gandalf's owner
    /// shuffles him into their library and draws three cards").
    SourceOwner,
    You,
    EachOpponent,
    /// `each opponent who doesn't control Elf`: "each opponent who doesn't
    /// control an Elf" (the group's filter).
    OpponentsWithout(u16),
    /// `each player who controls multicolored creature`, `each opponent
    /// with poison 3` ("each opponent who has three or more poison
    /// counters"), `each player with life exactly 13` ("each player with
    /// exactly 13 life"): `Recipient::PlayersWhere` (a `Controls` test's
    /// number is the group's index).
    PlayersWhere {
        opponents: bool,
        test: antikythera_core::card::PlayerTest,
    },
    /// `each player who doesn't have max speed` (CR 702.179e).
    WithoutMaxSpeed,
    /// `all spells and abilities your opponents control`: "all spells your
    /// opponents control and all abilities your opponents control" (Glen
    /// Elendra's Answer), every one on the stack.
    OpponentsStack,
    /// `all other spells`: every spell on the stack but this one ("Counter
    /// all other spells.", Swift Silence).
    OtherSpells,
    /// `all abilities`: every ability on the stack ("counter all
    /// abilities", Summary Dismissal).
    StackAbilities,
    /// `countered source artifact or creature or planeswalker`: "If an
    /// ability of an artifact, creature, or planeswalker is countered this
    /// way, that permanent" (Tishana's Tidebinder), as the subject of the
    /// sentence after the counter; the `n`th of the card's `groups`.
    CounteredSources(u16),
    /// `each player who controls most creature`: "each player who controls
    /// the most creatures" (ties included), judged as it happens.
    MostControl(u16),
    /// `each opponent who didn't`, `each player who doesn't`, `each
    /// opponent who can't`: the players who didn't (or couldn't) do what
    /// the last per-player act asked ("Zoyowa deals 3 damage to each
    /// opponent who didn't", "Each opponent who can't loses 3 life.").
    Declined(Declined),
    /// `creature dealt damage this way`: "a creature dealt damage this
    /// way" (each permanent the resolution has dealt damage to).
    DamagedThisWay,
    /// `each creature dealt damage this way`, `creatures dealt damage this
    /// way`: the same objects, printed "Each creature dealt damage this
    /// way" (Aggravate) and "Creatures dealt damage this way" (Huatli,
    /// Warrior Poet; a plural subject).
    DamagedThisWayEach,
    DamagedThisWayPlural,
    /// `those targeted creatures`: "those creatures" after "Whenever you
    /// cast a spell that targets one or more creatures" (Storm,
    /// Windrider): the triggering spell's creature targets.
    TriggerSpellCreatures,
    /// `the chosen creatures`: "the chosen creatures" after `choose ...
    /// chosen` (Spry and Mighty): what it chose, still on the battlefield
    /// (`ThoseObjects`).
    TheChosenCreatures,
    /// `the rest`: after a choice, what wasn't chosen ("Destroy the
    /// rest.", "then sacrifices the rest").
    Rest,
    /// `each other player`: "each other player", the same players as
    /// each opponent.
    EachOtherPlayer,
    /// `each of your opponents`: "each of your opponents" (each opponent;
    /// wording only, Everything Pizza).
    EachOfYourOpponents,
    /// `an opponent` as the subject of `gains control of`: "An opponent
    /// gains control of this artifact." (the first opponent; the game
    /// has one).
    AnOpponent,
    /// `another player` as the subject of `gains control of`: "Choose
    /// another player. That player gains control of target Treasure you
    /// control." (Discerning Financier: the controller's choice; the game
    /// has two players, so it is the opponent).
    AnotherPlayer,
    /// `this`: the source, "this creature" (a spell's or a legendary
    /// permanent's name, CR 201.5) at its first mention, "it" after.
    Source,
    /// `this creature` (the noun the card uses for itself): the source
    /// named in full even after a mention ("..., you may sacrifice it. If
    /// you do, this creature deals 3 damage to that player.").
    SourceNamed,
    /// `this card`: the source printed "this card" (its card in a
    /// graveyard: "When this creature dies, ... Exile this card.").
    SourceCard,
    /// `it` in a spell or an activated ability: the source as "it" even at
    /// its first mention ("If this spell was kicked, it deals 2 damage").
    SourceIt,
    TriggeringObject,
    /// `triggering card`: the card the triggering object became, "that
    /// card" ("When enchanted creature dies, return that card to its
    /// owner's hand").
    TriggeringCard,
    /// `its controller` in a triggered ability with no targets: the
    /// triggering object's controller ("When enchanted creature dies, its
    /// controller draws a card"); `controller of that creature` (`that`)
    /// prints "that creature's controller" (or "that land's").
    TriggeringController {
        that: bool,
    },
    /// The triggering object written `it` in a triggered ability ("Whenever
    /// another creature you control attacks, it gets +0/+1").
    TriggeringIt,
    /// The triggering player written `they` ("Whenever a player casts a
    /// noncreature spell, they lose 2 life"; "deals 2 damage to them").
    TriggeringThey,
    /// The triggering object written `the creature` in a triggered
    /// ability: "If the player does, untap the creature." (Paralyze).
    TheTriggeringObject,
    /// `one of them` in a batched trigger ("Whenever one or more other
    /// creatures you control enter, ..., create a token that's a copy of
    /// one of them"): the triggering object, the first of the batch that
    /// made it trigger (the engine picks it for the player).
    TriggeringOneOfThem,
    /// `one of the other creatures`: the same, worded after "one or more
    /// other creatures ... enter" ("you may suspect one of the other
    /// creatures", Frantic Scapegoat).
    TriggeringOneOfOthers,
    TriggeringPlayer,
    DefendingPlayer,
    /// `that defending player`: the defending player, printed "defending
    /// player" where `defending player` as an object prints "the player
    /// or planeswalker it's attacking" (Tormentor's Helm's older wording).
    DefendingPlayerWord,
    /// `attacking player`: "the attacking player" (the active player in
    /// combat, CR 506.2).
    AttackingPlayer,
    EachCreature,
    EachPlayer,
    EachCreatureYouControl,
    EachPermanentYouControl,
    SameObject,
    /// `that card` inside a delayed trigger: the object it is about
    /// (`SameObject`), returned as "that card" ("Return that card to the
    /// battlefield ..."), where `it` prints "it".
    SameCard,
    /// `that creature` inside a delayed trigger about a target: the object
    /// the trigger is about (`SameObject`), printed "that creature".
    SameThat,
    /// `that token` inside a delayed trigger about a created token: that
    /// token (`SameObject`), printed "that token" ("Exile that token at
    /// the beginning of the next end step").
    SameToken,
    /// `the token` inside a delayed trigger about a created token: that
    /// token (`SameObject`), printed "the token" ("Exile the token at end
    /// of combat.").
    SameTheToken,
    CreatedObject,
    /// `that created creature`: the created token (`CreatedObject`),
    /// printed "that creature" ("Create a 1/1 ... Otter creature token
    /// ... put a +1/+1 counter on that creature").
    CreatedThat,
    /// `that created token`: the token just created, printed "that token"
    /// ("Then if this spell was cast from a graveyard, put two +1/+1
    /// counters on that token.", Retrieve the Esper); `that token` prints
    /// "it".
    CreatedThatToken,
    /// `that created land`: the land card just put onto the battlefield,
    /// printed "that land" ("Then if you control four or more lands, untap
    /// that land.", Fabled Passage).
    CreatedThatLand,
    /// `that created card`: the card the effect before it moved (the
    /// core `CreatedObject`), printed "that card" ("you may exile a
    /// creature card from your graveyard. If you do, create a token that's
    /// a copy of that card", God-Pharaoh's Gift).
    CreatedThatCard,
    /// `that created nonland card`: `CreatedThatCard` printed "that
    /// nonland card" ("... until you exile a nonland card. That nonland
    /// card gains ...", Q, Stacking the Deck).
    CreatedThatNonland,
    /// `that created it`: `CreatedThatCard` printed "it" ("you may choose
    /// a creature card from among them. Until end of turn, target token
    /// you control becomes a copy of it", Kaya, Spirits' Justice).
    CreatedIt,
    /// `that exiled card`: `CreatedThatCard` printed "the exiled card"
    /// ("Then you may exile an artifact or creature card from your hand.
    /// If you do, create a token that's a copy of the exiled card", Nexus
    /// of Becoming); `exiled card` is a linked ability's (CR 607.2a).
    CreatedExiledCard,
    /// `blighted creature`: the creature the blight just before it put
    /// its counters on (the core `CreatedObject`, CR 701.68a), printed
    /// "the blighted creature" ("you may blight 1. If you do, create a
    /// tapped and attacking token that's a copy of the blighted
    /// creature", Grub, Notorious Auntie).
    Blighted,
    /// `a card exiled with this`: the card the source's linked ability
    /// exiled (the core `ExiledCard`, CR 607.2a), printed "a card exiled
    /// with this Saga" ("Create a token that's a copy of a card exiled
    /// with this Saga", The Cloning of Shredder).
    ACardExiledWith,
    /// `each card exiled this way` (`each creature card exiled this
    /// way` when `.2`): the targets `.0` to `.0 + .1` (the core
    /// `Targets`), found in exile after the effect before it moved them;
    /// a token copy of them prints "For each card exiled this way, create
    /// a token that's a copy of that card" ("For each creature card
    /// exiled this way, ... a copy of it", Foggy Swamp Visions).
    EachExiledThisWay(usize, usize, bool),
    /// `those tokens`: every token the last token-creating sentence
    /// created; inside a delayed trigger about them, each in turn
    /// (`SameTokens`, the core `SameObject`).
    CreatedTokens,
    SameTokens,
    /// `those lands`: the permanents this resolution put onto the
    /// battlefield (Will Riker, First in the Field: "Put those land cards
    /// onto the battlefield ... Sacrifice those lands at the beginning of
    /// your next end step."); inside a delayed trigger about them, each in
    /// turn (`SameLands`, the core `SameObject`).
    PutLands,
    SameLands,
    /// `the creature tapped to pay`: "the creature tapped to pay this
    /// spell's additional cost" (Swallow Whole): what the spell's
    /// additional cost tapped (the core `TappedThisWay`).
    TappedToPay,
    /// `those cards` inside a delayed trigger about several targets: each
    /// in turn (the core `SameObject`), printed "those cards" ("Return
    /// those cards to the battlefield under their owner's control at the
    /// beginning of the next end step.").
    SameCards,
    /// `the exiled cards` inside a delayed trigger about several targets:
    /// `SameCards` printed "the exiled cards" ("Return the exiled cards to
    /// the battlefield under their owners' control ...", Hide on the
    /// Ceiling).
    SameExiledCards,
    /// `the exiled card` inside a delayed trigger about one target:
    /// `SameCards` for it, printed "the exiled card" ("Return the exiled
    /// card to the battlefield under its owner's control at the beginning
    /// of the next end step.", Identity Thief).
    SameExiledCard,
    /// `them` inside a delayed trigger about created tokens: those tokens
    /// (`SameTokens`), printed "them" ("Exile them at the beginning of the
    /// next end step").
    SameThem,
    /// `those creatures` inside a delayed trigger about a group the
    /// resolution put onto the battlefield (`delayed them:`): each in turn
    /// (the core `SameObject`), printed "those creatures" ("At the
    /// beginning of the next end step, return those creatures to their
    /// owner's hand.", Random Encounter).
    SameCreatures,
    /// `them` after creating tokens: `those tokens` printed "them" ("Put
    /// X +1/+1 counters on each of them").
    CreatedThem,
    /// `those copies`: `those tokens` printed "those tokens" as a subject
    /// too ("Those tokens gain haste until end of turn.", where `those
    /// tokens` prints "They gain ...").
    CreatedThose,
    /// `those creatures` after creating creature tokens, with no group
    /// named: `those tokens` printed "those creatures" ("Create two 1/1
    /// green Elf Warrior creature tokens. Clash with an opponent. If you
    /// win, those creatures gain deathtouch until end of turn.", Gilt-Leaf
    /// Ambush).
    CreatedCreatures,
    /// `manifested creature`: the creature the resolution manifested
    /// (manifest dread, CR 701.62), printed "that creature" ("manifest
    /// dread, then put three +1/+1 counters on that creature").
    Manifested,
    /// `each <filter>` / `all <filter>`: the `n`th of the card's `groups`.
    Group(u16),
    /// `deal 2 damage to 1 chosen other creature you control`: "deal 2
    /// damage to another creature you control" (Wicked Guardian), one
    /// permanent of the `n`th group the controller chooses as the effect
    /// happens (not targeted, CR 608.2d); with none, nothing is done.
    ChosenOne(u16),
    /// `all other creature except target 1`: the group without that target,
    /// printed as the group ("Choose up to one target creature, then
    /// airbend all other creatures.", Avatar's Wrath).
    GroupExceptTarget(usize, u16),
    /// `random <filter>`: one of the `n`th group's permanents, picked at
    /// random ("a creature an opponent controls chosen at random").
    RandomOf(u16),
    /// `chosen <filter>` after `becomes a copy of`: one of the `n`th
    /// group's permanents, chosen by the controller as the effect
    /// resolves, not targeted ("you may have it become a copy of another
    /// creature you control", CR 608.2d).
    ChosenOf(u16),
    /// `enchanted creature`, `equipped creature`: what the source is
    /// attached to.
    Attached,
    /// `controller of enchanted`: "enchanted creature's controller".
    AttachedController,
    /// `owner of enchanted`: "its owner" after the enchanted creature,
    /// "enchanted creature's owner" otherwise (Enslave).
    AttachedOwner,
    /// `chosen player`: "the chosen player" (the source's choice as it
    /// entered).
    ChosenPlayer,
    /// `the chosen creature`: "the chosen creature" (Dauntless Bodyguard:
    /// what `as this enters choose other creature you control` chose).
    ChosenLinked,
    /// `target creature and all other creature with same name as target
    /// 1`: the `n`th target and the `g`th group, whose filter relates to
    /// that target.
    TargetAnd(usize, u16),
    /// `enchanted creature and each other creature that share creature
    /// type`: what this is attached to and the `g`th group, the creatures
    /// that share a creature type with it, "Enchanted creature and other
    /// creatures that share a creature type with it" (Crown of Vigor).
    AttachedAnd(u16),
    /// `you and all permanent you control gain hexproof`: the controller
    /// and the `g`th group as one subject, "You and permanents you control
    /// gain hexproof until end of turn." (Dawn's Truce).
    YouAnd(u16),
    /// `you and target opponent each draw 1 card`: you and the `n`th
    /// target as one subject, "You and target opponent each draw a card."
    /// (Sky Crier); the effect happens to each, you first.
    YouAndTarget(usize),
    /// `this and up to 1 other target creature each get +3/+3`: the
    /// source and the `n`th target as one subject, "This creature and up
    /// to one other target creature each get +3/+3 until end of turn."
    /// (Razorgrass Invoker).
    SourceAndTarget(usize),
    /// `this and each other creature named this`: the source and the
    /// `g`th group as one subject, "This creature and each other creature
    /// with the same name as it get +3/+3 until end of turn." (Cylian
    /// Sunsinger); only for `gets`.
    SourceAnd(u16),
    /// `exiled card`: "the exiled card", what this permanent's linked
    /// ability exiled (CR 607.2a).
    ExiledCard,
    /// `exiled card owner`: "the exiled card's owner".
    ExiledCardOwner,
    /// `exiled cards`: "the exiled cards", `ExiledCard` where the linked
    /// ability may exile several (The Spot, Living Portal).
    ExiledCards,
    /// `granter`: in an ability an Aura or Equipment grants the permanent
    /// it is attached to, that Aura or Equipment, printed by its name
    /// ("Return Trusty Boomerang to its owner's hand").
    Granter,
    /// `each entering <filter>` in a "one or more ... enter" trigger: the
    /// permanents of the batch, the `n`th group's (the core `Batch`),
    /// printed "for each of them, ... it" (Kambal, Profiteering Mayor).
    Batch(u16),
    /// `the batch` in a batched "one or more ..." trigger: the objects of
    /// the batch, kept as it triggered (the core `BatchKept`), printed
    /// "them" ("put them onto the battlefield tapped", Hedge Shredder).
    BatchKept,
    /// `granter as it`: the `Granter` printed "it" ("{T}, Unattach Razor
    /// Boomerang: It deals 1 damage to any target"; "Hold for Ransom's
    /// controller sacrifices it").
    GranterIt,
    /// `controller of granter`: "Hold for Ransom's controller".
    GranterController,
    /// `controller of this`: "This Aura's controller" (Soul Ransom), the
    /// source's controller rather than the activating player.
    SourceController,
    /// `each other than that player`: "each other player" after a
    /// trigger on a player's action (Hive Mind): every player but the
    /// triggering one, not the controller's opponents.
    OthersThanTriggeringPlayer,
    /// `each opponent of that player`: "each of that player's opponents"
    /// (Heartwood Storyteller): the same players (CR 102.2: in a
    /// two-player or free-for-all game every other player is an
    /// opponent), worded so.
    TriggeringPlayersOpponents,
    /// `all card exiled with this`, `each creature card exiled with this`:
    /// "all cards exiled with this artifact", what this permanent's
    /// abilities exiled (CR 607.2a) matching the `n`th group's filter.
    ExiledWith(u16),
    /// `1 creature card exiled with this` (`exiled with it` when `.1`):
    /// "a creature card exiled with this land" ("... exiled with it"),
    /// one of the cards this permanent's abilities exiled matching the
    /// `n`th group's filter, chosen as the effect resolves (CR 607.2a,
    /// 608.2d; the core `ChooseAct::ExiledWith`, then `CreatedObject`).
    /// `1 creature card used to craft` (`ExiledWord::Craft`) prints "an
    /// exiled creature card used to craft The Grim Captain" (CR 702.167c).
    OneExiledWith(u16, ExiledWord),
    /// `1 card exiled with this at random`: as `OneExiledWith`, the card
    /// picked at random ("choose a card at random exiled with this
    /// enchantment and put it onto the battlefield tapped", Omenpath
    /// Journey; the core `ChooseAct::ExiledWithRandom`).
    RandomExiledWith(u16),
    /// `those cards`: the targets declared so far (`first`, `count`),
    /// after an effect moved them ("Exile two target creatures you
    /// control, then return those cards to the battlefield").
    ThoseCards(usize, usize),
    /// `those targets`: every target declared so far, named again by
    /// their kind ("If this spell was kicked, put a stun counter on each
    /// of those creatures").
    ThoseTargets(usize, usize),
    /// `those targets you don't control`: of every target declared so far
    /// (from the first), those the group (`you don't control`) holds
    /// ("Put a stun counter on each of those creatures you don't
    /// control", Lost in the Maze).
    ThoseTargetsWhere(usize, u16),
    /// `one of them at random`: one of the targets declared so far
    /// (`first`, `count`), picked at random as the effect happens ("Choose
    /// three target nonenchantment permanents. Destroy one of them at
    /// random.", Wild Swing; the core `RandomTarget`).
    RandomTarget(usize, usize),
    /// `them`, `those creatures`, `those permanents` after a group (`each
    /// <filter>`, `creatures you control`) named earlier in the ability:
    /// the objects that group denoted, even those that no longer match it
    /// ("Gain control of all artifacts your opponents control until end of
    /// turn. Untap them. They gain haste until end of turn.").
    Those(Those),
}

/// How a delayed "dies this turn" trigger about a target names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiesWord {
    /// `when that creature dies this turn`: "When that creature dies this
    /// turn".
    #[default]
    That,
    /// `when creature dealt damage this way dies this turn`: "When a
    /// creature dealt damage this way dies this turn" (Skeletonize), the
    /// target dealt damage.
    DamagedThisWay,
    /// `when the permanent dies this turn`: "When the permanent you don't
    /// control dies this turn" (Devouring Tendrils), the target by its
    /// noun and controller.
    The,
    /// `when first you cast <spell> this turn`: "When you cast a spell
    /// with the chosen name for the first time this turn" (Medomai's
    /// Prophecy): `when next you cast` in other words (CR 603.7c).
    FirstTime,
    /// `delayed target 1: when this leaves the battlefield this turn, ...`:
    /// "When this artifact leaves the battlefield this turn, destroy that
    /// creature." (War Barge): about the target, triggered by the source
    /// leaving (`watch_source`).
    Source,
    /// `delayed target 1: when this leaves the battlefield or becomes
    /// untapped, ...`: "When Merieke Ri Berit leaves the battlefield or
    /// becomes untapped, destroy that creature." (no duration): about the
    /// target, triggered once by the source leaving or untapping.
    SourceOrUntapped,
    /// `delayed that token: when that token leaves the battlefield, ...`,
    /// `... when that token dies`: with no duration, the object it is
    /// about leaving or dying (Ugin, the Ineffable; Tatsumasa, the
    /// Dragon's Fang), once (CR 603.7c).
    About,
}

/// How "can't be regenerated" names what was destroyed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RegenNoun {
    /// "It can't be regenerated."
    #[default]
    Pronoun,
    /// "That creature can't be regenerated."
    That,
    /// "The creature can't be regenerated."
    The,
}

#[derive(Clone, Eq, PartialEq, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Effect {
    /// "deals N damage to A and B" (one effect per recipient once compiled).
    /// `deal x damage divided evenly among any number of targets`:
    /// "deals X damage divided evenly, rounded down, among any number of
    /// targets" (Fireball).
    DealDamageEvenly {
        amount: Num,
        to: Recipient,
    },
    DealDamage {
        amount: Num,
        to: Vec<Recipient>,
        /// How the source is named as the subject: `deal` is `Source`
        /// ("Shock deals", then "it deals"); `this creature deals` and
        /// `it deals` choose the form (`SourceNamed`, `SourceIt`).
        by: Recipient,
        /// `deal that amount of damage to ...`: "that amount of damage"
        /// for "that much damage" (Fear of Burning Alive). Wording only;
        /// the amount is `Num::ThatMuch`.
        that_amount: bool,
    },
    Pump {
        power: i32,
        toughness: i32,
        to: Recipient,
    },
    /// `this gets +1/+1 count each creature you control`.
    PumpVar {
        power: i32,
        toughness: i32,
        times: Num,
        to: Recipient,
    },
    /// `this gets +1/+1 count where power of the exiled card y count where
    /// toughness of the exiled card`: "this creature gets +X/+Y until end
    /// of turn, where X is the exiled creature card's power and Y is its
    /// toughness" (Bioplasm): the power by `x`, the toughness by `y`,
    /// each fixed as it resolves.
    PumpXy {
        x: Num,
        y: Num,
        to: Recipient,
    },
    Destroy {
        to: Vec<Recipient>,
        no_regen: bool,
        /// `without regeneration joined`: "Destroy target Knight and it
        /// can't be regenerated." in one sentence.
        joined: bool,
        /// `without regeneration this way`: "Destroy target creature. A
        /// creature destroyed this way can't be regenerated." (Damn).
        this_way: bool,
        /// `without regeneration that`: "That creature can't be
        /// regenerated." (Nekrataal); `without regeneration the`: "The
        /// creature can't be regenerated." (Mephitic Ooze). The same rule
        /// as the pronoun.
        named: RegenNoun,
    },
    GainLife {
        amount: Num,
        who: Recipient,
    },
    LoseLife {
        amount: Num,
        who: Recipient,
    },
    /// `that player loses half life`: "that player loses half their life,
    /// rounded up" (`you lose half life`: "you lose half your life,
    /// rounded up").
    /// `each single creature deals 1 damage to its controller`: "Each
    /// creature deals 1 damage to its controller" (Rakdos Charm); `each
    /// single Aura attached to creature deals 2 damage to attached
    /// creature`: "each Aura attached to a creature deals 2 damage to the
    /// creature it's attached to" (Aura Barbs). Each object of the group
    /// is the source of its own damage.
    GroupDamagesOwn {
        by: Recipient,
        amount: Num,
        attached: bool,
    },
    LoseHalfLife {
        who: Recipient,
    },
    /// `you lose game`: "You lose the game." (CR 104.3e).
    LoseGame {
        who: Recipient,
    },
    /// `who` is `None` for the imperative "Draw a card" (the controller).
    DrawCards {
        count: Num,
        who: Option<Recipient>,
    },
    /// `who` is `None` for the imperative "Mill two cards" (the controller).
    Mill {
        count: Num,
        who: Option<Recipient>,
    },
    AddCounters {
        kind: CounterKind,
        count: Num,
        to: Recipient,
    },
    /// `put 1 +1/+1 counter on 1 chosen Snail you control`: "put a +1/+1
    /// counter on a Snail you control" (Wick, the Whorled Mind): the
    /// controller chooses one of their permanents matching the filter as
    /// it resolves, not targeted (CR 608.2d); with none, nothing happens.
    AddCountersChosen {
        kind: CounterKind,
        count: Num,
        filter: Filter,
    },
    /// `for each color put 1 +1/+1 counter on chosen Dragon you control of
    /// that color win 5`: "for each color, put a +1/+1 counter on a Dragon
    /// you control of that color. If you put +1/+1 counters on five
    /// Dragons this way, you win the game." (Call the Spirit Dragons; no
    /// `win`, `win_at` 0).
    CountersEachColor {
        kind: CounterKind,
        count: Num,
        filter: Filter,
        win_at: u8,
    },
    /// `put 1 stun counter on one of them`: "Put a stun counter on one of
    /// them." (Aerith Rescue Mission): on one of the targets so far
    /// (`of`, all of them), chosen by the controller as it resolves.
    AddCountersOneOf {
        kind: CounterKind,
        count: Num,
        of: Recipient,
        /// `on either of them`: "either of them" (wording only).
        either: bool,
    },
    /// `put up to x +1/+0 counters on this capped 4`: "Put up to X +1/+0
    /// counters on this creature. This ability can't cause the total
    /// number of +1/+0 counters on this creature to be greater than
    /// four."
    AddCountersCapped {
        kind: CounterKind,
        count: Num,
        to: Recipient,
        cap: u32,
    },
    /// `put 1 +1/+1 counter and 1 reach counter on target creature`:
    /// several kinds at once ("Put a +1/+1 counter, a reach counter, and a
    /// deathtouch counter on target creature"), at least two.
    AddCounterList {
        counters: Vec<(CounterKind, Num)>,
        to: Recipient,
    },
    /// `deal 3 damage divided among 1 to 3 targets`: "deals 3 damage
    /// divided as you choose among one, two, or three targets" (CR
    /// 601.2d); `to` is a variable target group.
    DealDamageDivided {
        amount: Num,
        to: Recipient,
    },
    /// `distribute 2 +1/+1 counters among 1 to 2 target creatures`.
    DistributeCounters {
        kind: CounterKind,
        count: Num,
        to: Recipient,
    },
    /// `distribute 3 stun counters among any number of tapped creature
    /// your opponents control`: "distribute three stun counters among any
    /// number of tapped creatures your opponents control" (Crashing Wave):
    /// untargeted, divided as the effect happens (CR 608.2d), one counter
    /// at a time on a matching permanent the controller chooses.
    DistributeCountersChosen {
        kind: CounterKind,
        /// A number, or a count (`count that many creature died this
        /// turn`: "that many", Feast of the Victorious Dead; `count equal
        /// +1/+1 counters on this`: "a number of +1/+1 counters equal to
        /// ...", Vastwood Hydra), evaluated once as the effect begins.
        count: Num,
        filter: Filter,
    },
    RemoveCounters {
        kind: CounterKind,
        count: Num,
        to: Recipient,
    },
    RemoveAllCounters {
        to: Recipient,
    },
    /// `remove all hatchling counters from this worded all of them`:
    /// `RemoveCounters` of every counter of that kind, worded after a
    /// condition that counted them: `all of them` "remove all of them"
    /// (Ludevic's Test Subject), `them` "remove them" (Heirloom Mirror),
    /// `them all` "remove them all" (Strixhaven Stadium, `them_all`).
    /// Wording only.
    RemoveAllWorded {
        kind: CounterKind,
        to: Recipient,
        all: bool,
        them_all: bool,
    },
    /// `keyword counters haste, flying from target 1`: "If that creature
    /// has haste and Super-Adaptoid doesn't, put a haste counter on
    /// Super-Adaptoid. Do the same for flying."
    KeywordCountersFrom {
        from: Recipient,
        kinds: Vec<CounterKind>,
    },
    /// `remove 1 counter from target permanent`: "remove a counter from
    /// target permanent" (of a kind the controller chooses); `remove up to
    /// 3 counters from target creature` (`up_to` 3).
    RemoveCounterChosen {
        to: Recipient,
        up_to: u8,
        /// `remove up to X counters from target permanent` (Hex
        /// Parasite): the limit is X; X is then the number removed.
        up_to_x: bool,
        /// `remove up to 4 charge counters from target noncreature
        /// artifact` (Gremlin Mine): that kind only.
        kind: Option<CounterKind>,
    },
    /// `put another counter of chosen kind on target enchantment you
    /// control`: "Choose a counter on target enchantment you control. Put
    /// another counter of that kind on it." (Dathon, His Heart Open).
    /// `add or remove counter of each kind on target permanent`: "for each
    /// kind of counter on target permanent, put another counter of that
    /// kind on it or remove one from it" (Quarry Hauler).
    AddOrRemoveEachKind {
        to: Recipient,
    },
    /// `random counter kind on this from flying, first strike, +1/+1`:
    /// "choose a kind of counter at random that this creature doesn't
    /// have on it from among flying, first strike, and +1/+1. Put a
    /// counter of that kind on this creature." (Crystalline Giant).
    /// `put choice reach, vigilance, trample counter on them`: "For each
    /// of them, put your choice of a reach counter, a vigilance counter,
    /// or a trample counter on it." (Invoke the Ancients); on `it`, "Put
    /// your choice of ... on it." (Vivien, Monsters' Advocate).
    ChosenCounterKind {
        kinds: Vec<CounterKind>,
        to: Recipient,
    },
    RandomCounterKind {
        kinds: Vec<CounterKind>,
        to: Recipient,
    },
    AddCounterChosen {
        to: Recipient,
        /// `put additional counter of chosen kind on target permanent`:
        /// "Choose a counter on target permanent. Put an additional
        /// counter of that kind on that permanent." (Ichormoon Gauntlet;
        /// wording only).
        additional: bool,
    },
    /// `trigger again while tapped another target creature you control`:
    /// "Choose another target creature you control. For as long as
    /// Lwaxana Troi remains tapped, if a triggered ability of that
    /// creature triggers, that ability triggers an additional time."
    TriggerAgainWhileTapped {
        to: Recipient,
    },
    ReturnToHand {
        what: Vec<Recipient>,
        /// `to owner's hand`: a group returned "to their owner's hand"
        /// (Oracle's singular, River's Rebuke); wording only.
        owner_hand: bool,
        /// `to your hand`: "Return it to your hand" (Anzrag's Rampage: a
        /// card you own); wording only.
        your_hand: bool,
        /// `put exiled card into hand`: "put the exiled card into its
        /// owner's hand" (Watcher for Tomorrow); `put all card exiled with
        /// this into hand`: "Put all cards exiled with this creature into
        /// their owners' hands."; wording only.
        put: bool,
    },
    /// `return that card to battlefield tapped under your control`;
    /// `return this to battlefield attached to triggering object`: "...
    /// to the battlefield attached to that creature" (an Aura, CR 303.4f).
    ReturnToBattlefield {
        what: Recipient,
        counters: Option<(CounterKind, u32)>,
        tapped: bool,
        under_you: bool,
        /// `under an opponent's control`: "return him to the battlefield
        /// under an opponent's control" (Zuko, Conflicted).
        under_opponent: bool,
        attached: Option<Recipient>,
        /// `put that target 1 onto battlefield`: "put that card onto the
        /// battlefield" (wording only).
        put: bool,
        /// `... to battlefield tapped and attacking` (CR 508.4).
        attacking: bool,
        /// `with 2 additional +1/+1 counters`: "with two additional
        /// +1/+1 counters on it" (wording only).
        additional: bool,
        /// `with 1 hexproof counter and 1 indestructible counter`.
        more: Option<(CounterKind, u32)>,
        /// `with 1 additional +1/+1 counter if creature`: "If it enters as
        /// a creature, it enters with an additional +1/+1 counter on it."
        if_creature: bool,
        /// `... if creature late`: the condition printed last, "It enters
        /// with two additional +1/+1 counters on it if it's a creature."
        /// (What Must Be Done). Wording only.
        if_creature_late: bool,
        /// `... if creature this way`: "If a creature enters this way, it
        /// enters with an additional +1/+1 counter on it." (Recommission).
        /// Wording only.
        if_creature_way: bool,
        /// `... to battlefield transformed`, `tapped and transformed`:
        /// "return it to the battlefield transformed under your control"
        /// (CR 712.14a).
        transformed: bool,
        /// `... under owners' control`: "return the exiled cards to the
        /// battlefield tapped under their owners' control" (Realm Razer;
        /// without it, "the exiled cards" take Oracle's singular "their
        /// owner's control", Detention Sphere). Wording only.
        owners: bool,
        /// `... to battlefield front face up`: "Exile Shiva, then return
        /// it to the battlefield (front face up)." (wording only: a card
        /// put onto the battlefield is front face up unless told
        /// otherwise, CR 712.14).
        front_up: bool,
        /// `return target ... card from your graveyard to battlefield
        /// first`: "Return to the battlefield target ... card in your
        /// graveyard with ..." (Squirming Emergence). Wording only.
        first: bool,
        /// `...; it enters tapped and attacking that player`: "It enters
        /// tapped and attacking that player." as a sentence of its own
        /// (Shark Shredder; with `tapped` and `attacking`, wording only).
        enters_attacking: bool,
        /// `return that card under your control ...` (no `to
        /// battlefield`): "return that card under your control with a
        /// finality counter on it" (Meathook Massacre II's Oracle wording;
        /// wording only).
        no_zone: bool,
    },
    Regenerate {
        to: Recipient,
    },
    /// `assimilate target creature card from a graveyard`, `assimilate 1
    /// creature card exiled with this`: "To assimilate a card, put it onto
    /// the battlefield under your control with a +1/+1 counter. It's a
    /// Borg artifact creature and loses all other creature types." (the
    /// Star Trek set; `Effect::ReturnToBattlefield` then
    /// `CoreEffect::Assimilated`).
    Assimilate {
        what: Recipient,
    },
    Exile {
        what: Vec<Recipient>,
    },
    /// `exile target creature until this leaves`: "... until this
    /// enchantment leaves the battlefield" (CR 610.3).
    ExileUntil {
        what: Recipient,
    },
    /// `exile target creature until target enchantment you control
    /// leaves`: "... until target enchantment you control leaves the
    /// battlefield" (Calix, Destiny's Hand; CR 610.3).
    ExileUntilHost {
        what: Recipient,
        host: Recipient,
    },
    ExileAllGraveyards,
    /// `exile that spell suspended 4`:
    /// "exile the spell you cast with four time counters on it. If it
    /// doesn't have suspend, it gains suspend." (Taigam, Master
    /// Opportunist; CR 702.62): the triggering spell, if still on the
    /// stack, is exiled suspended with that many time counters.
    SuspendSpell(u32),
    /// `exile this suspended 3`: "Exile Festering March with three time
    /// counters on it." (CR 702.62a): the resolving spell, suspended.
    SuspendSelf(u32),
    /// `exile target creature suspended 2`: "Exile target creature and put
    /// two time counters on it. If it doesn't have suspend, it gains
    /// suspend." (Suspend); `exile it suspended 3` after a dies trigger:
    /// "exile it with three time counters on it and it gains suspend"
    /// (Epochrasite). CR 702.62.
    SuspendCard {
        what: Recipient,
        n: u32,
    },
    /// `exile all cards from all graveyards`: "Exile all cards from all
    /// graveyards" (Lantern of the Lost): the same effect, worded so.
    ExileAllCardsFromAllGraveyards,
    /// `exile all cards from all hands and graveyards` ("Exile all cards
    /// from all hands and graveyards.", Worldfire): each player's hand,
    /// then every graveyard.
    ExileAllHandsAndGraveyards,
    /// `exile all <filter> from battlefield and graveyards` ("Exile all
    /// creatures and planeswalkers with mana value 3 or less from the
    /// battlefield and all creature and planeswalker cards with mana value
    /// 3 or less from all graveyards.", Shadows' Verdict), `return all
    /// creature from battlefield and graveyards to hand` ("Return all
    /// creatures on the battlefield and all creature cards in graveyards
    /// to their owners' hands.", Soulquake): the permanents and the cards
    /// in every graveyard matching the filter, moved at once.
    BattlefieldAndGraveyards {
        filter: Filter,
        to_hand: bool,
    },
    /// `exile graveyards of all opponents`: "Exile all opponents'
    /// graveyards." (Kaya's Guile): `exile graveyard of each opponent`,
    /// worded so.
    ExileOpponentsGraveyards,
    /// `exile graveyard of target player`: "Exile target player's
    /// graveyard."
    /// `exile all creature card from graveyard of target player`: "Exile
    /// all creature cards from target player's graveyard."
    ExileGraveyard {
        who: Recipient,
        filter: Option<Filter>,
        /// `exile all card from hand and graveyard of target player`:
        /// "Exile all cards from target player's hand and graveyard."
        /// (Identity Crisis): the filter must be given.
        hand: bool,
    },
    Sacrifice {
        what: Recipient,
    },
    /// `each blocking creature is sacrificed by its controller`: "each
    /// blocking creature is sacrificed by its controller" (Tide of War):
    /// the group sacrificed, each by its controller.
    SacrificedByController {
        what: Recipient,
    },
    /// `that player sacrifices that creature`: a sacrifice of one named
    /// permanent, worded with its controller as the subject (the same
    /// effect, CR 701.21a: only its controller can sacrifice it).
    SacrificeBy {
        who: Recipient,
        what: Recipient,
    },
    Tap {
        to: Vec<Recipient>,
    },
    /// `tap or untap target creature`.
    /// `next spell costs {1} less`: "the next spell you cast this turn
    /// costs {1} less to cast".
    NextSpellLess(u32),
    /// `next creature spell free`: "The next creature spell you cast this
    /// turn can be cast without paying its mana cost." (any filter before
    /// `spell`).
    NextSpellFree(Filter),
    /// `may cast spells from hand free this turn`: "Until end of turn, you
    /// may cast spells from your hand without paying their mana costs."
    /// (Chandra, Flame's Catalyst).
    SpellsFreeThisTurn,
    /// `may play outside this turn`: "You may play a card you own from
    /// outside the game this turn." (Wish).
    OutsidePlayThisTurn,
    /// `spells they cast cost {2} more this turn`: "spells they cast this
    /// turn cost {2} more to cast" (Academy Loremaster, after "that player
    /// may draw an additional card. If they do"): the triggering player's.
    SpellsMoreThisTurn(u32),
    /// `spells your opponents cast cost {1} more`, `spells noncreature your
    /// opponents cast cost {2} more`, `spells instant or sorcery you cast
    /// cost {1} less`: "spells your opponents cast cost {1} more to cast"
    /// (each opponent's, `opponents`), "instant and sorcery spells you
    /// cast cost {1} less to cast", for the sentence's duration (Tax
    /// Collector, Elspeth Conquers Death, Ral, Leyline Prodigy: `until your
    /// next turn`; CR 601.2f, 611.2b).
    SpellsCost {
        filter: Filter,
        opponents: bool,
        n: u32,
    },
    /// `next sorcery spell flash`: "The next sorcery spell you cast this
    /// turn can be cast as though it had flash." (Quicken); with `play`
    /// (`next creature card flash play`): "The next creature card you play
    /// this turn can be played as though it had flash." (Scout's Warning).
    NextSpellFlash {
        filter: Filter,
        play: bool,
    },
    /// `next spell can't be countered`: "the next spell you cast this turn
    /// can't be countered".
    NextSpellUncounterable,
    /// `that spell gains bloodthirst 3`: "it gains bloodthirst 3"
    /// (Bloodlord of Vaasgoth, CR 702.54), the cast trigger's spell.
    SpellBloodthirst(u32),
    /// `that spell gains deathtouch and lifelink`: "That spell gains
    /// deathtouch and lifelink." (the triggering spell, while it is on the
    /// stack).
    SpellGains {
        what: Recipient,
        keywords: Vec<Keyword>,
    },
    /// `that spell enters with count where colors spent that spell
    /// additional +1/+1 counters`: "that creature enters with X additional
    /// +1/+1 counters on it, where X is ..." (Wildgrowth Archaic): the
    /// triggering spell, as the permanent it becomes.
    SpellEntersWith {
        what: Recipient,
        count: Num,
        /// `that spell enters with 1 additional loyalty counter`: "That
        /// planeswalker enters with an additional loyalty counter on it."
        kind: CounterKind,
    },
    /// `enters with 1 +1/+1 counter` in an `as this enters:` body: "this
    /// creature enters with a +1/+1 counter on it" (`Ability::AsEntersDo`).
    EntersWith {
        kind: CounterKind,
        count: Num,
    },
    /// `spells artifact cost {1} less this turn`: "Artifact spells you
    /// cast this turn cost {1} less to cast."; `spells black or red cost
    /// {X} less this turn count where life you lost this turn`: "Spells
    /// you cast this turn that are black and/or red cost {X} less to cast,
    /// where X is the amount of life you lost this turn" (X fixed as it
    /// resolves); `next noncreature spell has affinity for artifact`
    /// (`next`): "the next noncreature spell you cast this turn has
    /// affinity for artifacts".
    SpellsThisTurn {
        filter: Filter,
        less: Num,
        affinity: Option<Filter>,
        next: bool,
    },
    /// `play additional land this turn`, `play 2 additional land this
    /// turn`: "You may play an additional land this turn.", "You may play
    /// up to two additional lands this turn." (CR 305.2).
    ExtraLandPlays(u32),
    /// `face-down spells cost {1} less this turn`: "face-down spells you
    /// cast this turn cost {1} less to cast".
    FaceDownSpellsLess(u32),
    TapOrUntap {
        to: Recipient,
    },
    /// `exile same name as target 1 from its controller zones`: "Search its
    /// controller's graveyard, hand, and library for all cards with the
    /// same name as that spell and exile them. Then that player
    /// shuffles." `exile any number same name as target 1 from its
    /// controller zones then draws for each from hand`: "... for any number
    /// of cards with the same name as that permanent and exile them. That
    /// player shuffles, then draws a card for each card exiled from their
    /// hand this way." (The End).
    ExileSameName {
        what: Recipient,
        any: bool,
        draw: bool,
    },
    /// `exile up to 4 with chosen name from zones of target opponent`
    /// (`any number`, `all`): "Search target opponent's graveyard, hand,
    /// and library for up to four cards with that name and exile them.
    /// Then that player shuffles." after `choose card name`.
    ExileChosenName {
        who: Recipient,
        limit: antikythera_core::card::NameSearch,
        /// `then draws for each from hand`, `then creates "2/2 black
        /// Zombie creature" for each from hand`: "That player shuffles,
        /// then draws a card for each card exiled from their hand this
        /// way."
        per_hand: Option<PerHand>,
    },
    /// `ban chosen name until your next turn [opponents|your opponents]
    /// [and lands] [late]`: "Until your next turn, your opponents can't
    /// cast spells with the chosen name." (`late`: "Opponents can't cast
    /// spells with the chosen name until your next turn."), "Until your
    /// next turn, spells with the chosen name can't be cast and lands with
    /// the chosen name can't be played." (`and lands`).
    /// `ban name of target 1 for owner until your next turn`: "That
    /// creature's owner can't cast spells with the same name as that
    /// creature until your next turn." (Reflector Mage).
    BanOwnerName {
        what: Recipient,
    },
    BanChosenName {
        /// `None`: every player; `Some(true)`: "your opponents";
        /// `Some(false)`: "opponents".
        opponents: Option<bool>,
        lands: bool,
        late: bool,
    },
    /// `turn face up target face-down creature opponent controls` (CR
    /// 708.8): "Turn target face-down creature an opponent controls face
    /// up."
    TurnFaceUp {
        what: Recipient,
    },
    /// `turn face down target creature with morph` (CR 708.2a): "Turn
    /// target creature with a morph ability face down."
    TurnFaceDown {
        what: Recipient,
    },
    /// `look at face-down target face-down creature` (CR 708.5): "Look at
    /// target face-down creature."
    LookAtFaceDown {
        what: Recipient,
    },
    /// `reveal face-down target face-down permanent`: "Reveal target
    /// face-down permanent. If it's a creature card, you may turn it face
    /// up." (Hauntwoods Shrieker).
    RevealFaceDown {
        what: Recipient,
    },
    /// `return it face down then turn face up`: "return it to the
    /// battlefield face down under its owner's control if it's a permanent
    /// card, then turn it face up" (Yarus).
    ReturnFaceDownTurnUp {
        what: Recipient,
    },
    /// `return it face down`, `return it face down yours`: "return it to
    /// the battlefield face down under its owner's control" (under your
    /// control).
    ReturnFaceDown {
        what: Recipient,
        yours: bool,
        /// `return this face up or face down`: its controller's choice.
        either: bool,
    },
    /// `flicker this and up to 1 creature saddled it chosen`: "exile it and up to one creature that saddled it this
    /// turn, then return those cards to the battlefield under their
    /// owner's control" (Fortune, Loyal Steed).
    FlickerWith {
        also: Filter,
    },
    /// `look at hand top and face-down of target player`: "Look at target
    /// player's hand, the top card of that player's library, and any
    /// face-down creatures they control."
    LookAtPlayer {
        who: Recipient,
    },
    /// `goad target creature` (CR 701.15). `spelled`: `goad spelled each
    /// creature` prints what goad does, "Until your next turn, each
    /// creature attacks each combat if able and attacks a player other
    /// than you if able." (Maximum Carnage).
    Goad {
        what: Recipient,
        spelled: bool,
    },
    /// `leaving exiles it`: "If it would leave the battlefield, exile it
    /// instead of putting it anywhere else." (CR 702.84a's replacement).
    /// `leaving exiles target 1 granted`: "It gains \"If this creature
    /// would leave the battlefield, exile it instead of putting it
    /// anywhere else.\"" (Geth, Thane of Contracts), wording only.
    ExileOnLeave {
        what: Recipient,
        granted: bool,
    },
    /// `detain target creature an opponent controls` (CR 701.35); `detain
    /// spelled target nonland permanent`: "Choose target nonland
    /// permanent. Until your next turn, it can't attack or block, and its
    /// activated abilities can't be activated." (Academic Probation).
    Detain {
        what: Recipient,
        spelled: bool,
    },
    /// `you untap all lands you control`: "and you untap all lands you
    /// control" (`you`, Sword of Feast and Famine: wording only).
    Untap {
        to: Vec<Recipient>,
        you: bool,
    },
    /// `remove target 1 from combat`: "remove it from combat" (CR 506.4).
    RemoveFromCombat {
        what: Recipient,
    },
    /// `target 1 becomes blocked`: "Target unblocked attacking creature
    /// becomes blocked." (CR 509.1h).
    BecomeBlocked {
        what: Recipient,
    },
    /// `<grant> if you control creature with flying same for first strike,
    /// trample`: "... gains flying until end of turn if you control a
    /// creature with flying. The same is true for first strike and
    /// trample." (Thunderous Orator): the conditional grant once for each
    /// keyword, the keyword put in both the grant and the condition.
    /// `same has for ...`: the condition printed "if a creature you
    /// control has first strike" (Odric, Lunarch Marshal). Wording only.
    SameFor {
        base: Box<Effect>,
        keywords: Vec<Keyword>,
        has: bool,
    },
    Grant {
        keywords: Vec<Keyword>,
        to: Recipient,
        /// `one or two target creature each gain haste`: "each" after a
        /// variable target group, as some Oracle texts print it.
        each: bool,
        /// `noalso each Warrior creature you control gains lifelink`: no
        /// "also" after a pump of a wider group ("Warrior creatures you
        /// control gain lifelink until end of turn", Rush of Battle).
        /// Wording only.
        no_also: bool,
        /// `this must be blocked each combat this turn if able`: "each
        /// combat this turn" for "this turn" (Anzrag, the Quake-Mole).
        /// Wording only.
        each_combat: bool,
    },
    /// `gain control of target creature` (until end of turn); with
    /// `indefinitely`, for good.
    GainControl {
        of: Recipient,
        forever: bool,
        /// `you gain control of ...` until end of turn: "you gain control
        /// of target creature" (Grab the Reins); wording only.
        you: bool,
    },
    /// `attach to <to>` (this), `attach <what> to <to>`.
    Attach {
        what: Recipient,
        to: Recipient,
    },
    /// `unattach all Equipment attached to target creature`: "Unattach all
    /// Equipment from target creature".
    Unattach {
        what: Recipient,
    },
    /// `create 2 "Soldier"`; `create 1 tapped "Powerstone"`.
    CreateToken {
        token: String,
        count: Num,
        tapped: bool,
        /// `create 1 tapped and attacking "..."`: "create a ... token
        /// that's tapped and attacking" (CR 508.4: never declared as an
        /// attacker); it attacks what the source attacks, else an
        /// opponent.
        attacking: bool,
        /// Who creates them, worded with its subject: `you create` ("...
        /// sacrifices it and you create a 1/1 ... token"), `its controller
        /// creates` ("Its controller creates a Treasure token"), `each
        /// player creates`. `None` is "create", by the ability's
        /// controller.
        who: Option<Recipient>,
        /// `it has`: the token's abilities print after the sentence ("...
        /// creature token. It has \"Sacrifice this token: Add {C}.\"";
        /// "They have" for more than one) instead of "with ...".
        it_has: bool,
        /// `attached to up to 1 target creature you control`: an Aura token
        /// (a Role, CR 303.7) enters attached to it.
        attached: Option<Recipient>,
        /// `sized <num>`: the token is X/X, X fixed as it is created ("an
        /// X/X green Elemental creature token, where X is ..."); its
        /// definition's power and toughness print as "X/X".
        sized: Option<Num>,
        /// `blocking that creature`: "a ... token that's blocking that
        /// creature" (Brimaz, `CreatedBlock`).
        blocking: Option<Recipient>,
    },
    /// `create token copy of <what>`, `create 2 token copies of this`
    /// ("create two tokens that are copies of it"), `create x token copies
    /// of target ...` ("Create X tokens that are copies of ...").
    CreateTokenCopy {
        of: Recipient,
        except: bool,
        count: Num,
        /// `create tapped token copy of ...`: "create a tapped token
        /// that's a copy of ..." (CR 614.1c).
        tapped: bool,
        /// `create tapped and attacking token copy of ...`: "create a
        /// tapped and attacking token that's a copy of ..." (CR 508.4).
        attacking: bool,
        /// `create token copy of <what> entering tapped and attacking`: the older
        /// wording "create a token that's a copy of ... and that's tapped
        /// and attacking". Wording only.
        trailing: bool,
        /// `create tapped and attacking token copy of ... entering after`:
        /// "create a token that's a copy of ... . The token enters tapped
        /// and attacking." (Thousand-Faced Shadow). Wording only.
        token_enters: bool,
        /// `target player creates token copy of ...`: "Target player
        /// creates a token that's a copy of ..." (that player's token).
        who: Option<Recipient>,
        /// `create tapped token copy of a card exiled with this attacking
        /// each opponent`: "for each opponent, create a tapped token
        /// that's a copy of the exiled card attacking that opponent"
        /// (Mardu Siegebreaker; one token, the game has one opponent): it
        /// attacks the opponent, not what the source attacks.
        each_opponent: bool,
        /// `with exceptions alt`: the card's `except alt` block instead of
        /// its `except` block (Ember Island Production's second mode).
        alt_except: bool,
    },
    /// `copy target instant or sorcery spell you control [times N] [new
    /// targets] [with exceptions]` (CR 707.10): "Copy target instant or
    /// sorcery spell you control. You may choose new targets for the
    /// copy."; `copy this times x new targets`: "copy it X times. You may
    /// choose new targets for the copies."
    CopySpells {
        what: Recipient,
        times: Num,
        new_targets: bool,
        except: bool,
        /// `copy it and new targets`: "copy it and you may choose new
        /// targets for the copy" (one sentence). Wording only.
        and_may: bool,
        /// Where "You may choose new targets for the copy." is printed
        /// (`new targets if you do`, `new targets later`). Wording only.
        targets_at: NewTargetsAt,
    },
    /// `copy target 1 may cast [free]`: "Copy it. You may cast the copy
    /// [without paying its mana cost]." (CR 707.12); `then`: "Copy it,
    /// then you may cast the copy ..."; `may copy`: "You may copy the
    /// exiled card. If you do, you may cast the copy ..."; `copy target 1
    /// times <n> may cast`: "Copy that card X times, where X is .... You
    /// may cast the copies ..." (Infinite Diversity).
    CastCopy {
        what: Recipient,
        free: bool,
        wording: CopyCastWording,
        many: CopyMany,
        times: Num,
    },
    /// `this becomes a copy of <what> [with exceptions]`; another subject
    /// (`target artifact becomes ...`, `each other creature becomes ...`)
    /// and `until end of turn` / `until your next turn` after it.
    BecomeCopy {
        of: Recipient,
        except: bool,
        who: Recipient,
        until: antikythera_core::card::CopyUntil,
    },
    CreateEmblem {
        /// `for target opponent`: "Target opponent gets an emblem with
        /// ..." (Garruk, Apex Predator).
        who: Option<Recipient>,
        emblem: String,
    },
    /// `counter target spell [to exile | to library top]`.
    Counter {
        to: Recipient,
        dest: CounteredTo,
    },
    /// `change target of target spell or ability with a single target`:
    /// "Change the target of target spell or ability with a single
    /// target." (CR 115.7a).
    ChangeTarget {
        what: Recipient,
    },
    /// `change a target of target spell or ability to this`: "Change a
    /// target of target spell or ability to this creature." (Spellskite,
    /// CR 115.7b); `change target of ... to this`: "Change the target of
    /// ... to this creature." (Muck Drubb).
    ChangeTargetToThis {
        what: Recipient,
        a: bool,
    },
    /// `target snow permanent isnt snow`, `... becomes blue and isnt
    /// artifact`: "Target snow permanent isn't snow until end of turn.",
    /// "... and isn't an artifact" (Thermal Flux, Neurok Transmuter);
    /// `target nonsnow permanent becomes snow` (`add`): "... becomes snow
    /// until end of turn". Until end of turn.
    TypeChange {
        to: Recipient,
        add: bool,
        types: Vec<CardType>,
        supertype: Option<Supertype>,
    },
    /// `change target of that spell to enchanted`: "change the target to
    /// enchanted creature if able" (Captured by the Consulate, after a
    /// cast trigger; "Change the target of X to Y." otherwise).
    ChangeTargetTo {
        what: Recipient,
        to: Recipient,
    },
    /// `choose new targets for that spell`: "you may choose new targets for
    /// that spell" (CR 115.7d). `how` 1: `change any targets of X`, "you
    /// may change any targets of X" (CR 115.7c); 2: `change the targets of
    /// X`, "you may change the targets of X" (CR 115.7a).
    NewTargets {
        what: Recipient,
        how: u8,
    },
    /// `counter target spell unless its controller pays {X} [count ...]
    /// [to exile]`: an {X} is `x` (the spell's X when no count is given).
    CounterUnlessPays {
        to: Recipient,
        mana: ManaCost,
        x: Num,
        dest: CounteredTo,
        /// `counter that spell unless its controller discards 1 card`,
        /// `... discards hand` (`u8::MAX`): a discard instead of mana.
        discard: u8,
    },
    Scry(Num),
    /// `next spell has improvise`, `next spell has convoke`: "The next
    /// spell you cast this turn has improvise." (Archway of Innovation;
    /// CR 702.126, 702.51).
    NextSpellHas {
        filter: Filter,
        keyword: Keyword,
    },
    /// `redistribute life totals`: "Redistribute any number of players'
    /// life totals." (Reverse the Sands).
    RedistributeLife,
    /// `exchange hand and graveyard`: "Exchange your hand and graveyard."
    /// (Harness Infinity; CR 701.12a).
    ExchangeHandGraveyard,
    /// `fateseal 2` (CR 701.29a): scry an opponent's library.
    Fateseal(Num),
    /// `it becomes night`, `it becomes day`, `it becomes day if night
    /// else night` (`None`; CR 731.1).
    BecomeDayNight {
        night: Option<bool>,
    },
    /// `each player may scry 1`, `each opponent may scry 1`: each in turn
    /// order scries their own library. `may` is wording: declining to scry
    /// leaves the library as scrying and keeping every card on top does.
    ScryEach {
        who: Recipient,
        count: Num,
        may: bool,
    },
    /// "Investigate" (CR 701.16): create a Clue token; `investigate
    /// twice` ("investigate twice") does it two times.
    Investigate(u32),
    /// `investigate count each opponents lost life this turn`
    /// ("investigate for each opponent who lost life this turn"); `once`,
    /// `investigate once count each ...`, prints "investigate once for
    /// each ...".
    InvestigateCount {
        count: Num,
        once: bool,
    },
    /// `target player investigates`: another player creates the Clue
    /// ("Target player investigates.").
    Investigates(Recipient),
    /// `put target creature on top of library`, `on bottom of library`,
    /// `into library 2 from top`; `owner puts target creature on top or
    /// bottom of library` ("Target creature's owner puts it on their
    /// choice ..."); `owner of target creature puts it into library 2
    /// from top or bottom`; `shuffle enchanted creature into library`.
    PutInLibrary {
        what: Recipient,
        place: LibraryPlace,
        wording: LibraryWording,
    },
    /// `put target creature card exiled with this into graveyard`, `put
    /// each card exiled with this into graveyard`: "Put ... into its
    /// owner's graveyard", from exile (CR 400.3).
    /// `return exiled cards to graveyard` (`.1`): "return the exiled cards
    /// to their owner's graveyard" (Gravegouger).
    PutInGraveyard(Recipient, bool),
    /// `each opponent sacrifices 1 creature`: "Each opponent sacrifices a
    /// creature of their choice."
    SacrificeChosen {
        who: Recipient,
        count: Num,
        filter: Filter,
        /// `target player sacrifices 1 artifact and 1 land`: "sacrifices an
        /// artifact and a land of their choice" (two choices, one
        /// sentence).
        and: Option<Box<(Num, Filter)>>,
        /// `sacrifices 1 creature of their choice with flying`: the filter's
        /// "with" qualities print after "of their choice".
        choice_first: bool,
        /// `sacrifices 1 creature bare`: "target opponent sacrifices a
        /// creature." without "of their choice" (Bearer of Silence; the
        /// same choice).
        bare: bool,
    },
    /// `return 1 land you control`: "return a land you control to its
    /// owner's hand" (the controller chooses).
    ReturnChosen {
        count: Num,
        filter: Filter,
        /// `each player returns 1 creature they control`: "Each player
        /// returns a creature they control to its owner's hand", each
        /// choosing one of their own (CR 101.4).
        who: Option<Recipient>,
    },
    /// `cast free noncreature spell from hand`, `cast free spell from hand
    /// with mana value up to that much`, `cast free target instant or
    /// sorcery card from your graveyard exile instead` (CR 608.2g): "you
    /// may cast ... without paying its mana cost".
    CastFree {
        what: Option<Recipient>,
        filter: Option<Filter>,
        max: Option<Num>,
        exile: bool,
        /// `play free exiled card`: "you may play the exiled card without
        /// paying its mana cost" (a land may be played).
        play: bool,
        /// `cast now target instant card from your graveyard` (paid, no
        /// "without paying its mana cost"), `cast now artifact or instant
        /// or sorcery spell from graveyard` (`from`), `any type` (",
        /// and mana of any type can be spent to cast that spell"), `exile
        /// instant or sorcery instead` (Bilbo).
        more: antikythera_core::card::CastFreeMore,
        /// How "exile it instead" is worded.
        exile_words: CastExileWords,
        /// `cast now Ally spell from among owned cards exiled with this`:
        /// "an Ally spell from among cards you own exiled with this
        /// creature" rather than "a card exiled with ..." (wording only;
        /// `owned` is `more.owned`).
        among: bool,
    },
    /// `it is now enchantment`: "It's an enchantment." (the Enduring
    /// cycle's returned permanent; "They're an artifact." with `pronoun
    /// they`): its card types become these, indefinitely (layer 4), so it
    /// loses its creature types.
    IsNow {
        to: Recipient,
        types: Vec<CardType>,
    },
    /// `target creature loses all abilities` (until end of turn; layer
    /// 6); `... indefinitely`: no duration ("up to one other target
    /// creature loses all abilities").
    LoseAllAbilities {
        to: Recipient,
        indefinite: bool,
    },
    /// `target creature loses flying`: until end of turn.
    Strip {
        keywords: Vec<Keyword>,
        to: Recipient,
    },
    /// `target player reveals hand`.
    RevealHand {
        who: Recipient,
    },
    /// `target opponent reveals 1 card at random from hand`: "reveals a
    /// card at random from their hand".
    RevealRandom {
        who: Recipient,
    },
    /// `look at hand of target player`: "Look at target player's hand."
    /// (Information only: compiled as a reveal.)
    LookAtHand {
        who: Recipient,
    },
    /// `target player discards 1 card at random`.
    DiscardRandom {
        count: Num,
        /// `None`: `discard 1 card at random` ("discard a card at random",
        /// the controller).
        who: Option<Recipient>,
        /// `discards another card at random`: wording for a second one.
        another: bool,
    },
    /// `roll d20`, then a `result 1 to 9: <effects>` line per row of its
    /// results table: "Roll a d20." and "1—9 | ..." paragraphs (CR 706.3).
    /// The rows are the ability's last paragraphs.
    RollDie {
        sides: u32,
        rows: Vec<DieRow>,
    },
    /// `choose target creature an opponent controls`: "Choose target
    /// creature ..., then roll a d20.", the target named before the roll
    /// whose results act on it. Wording only: the target is the ability's.
    ChooseTarget(Recipient),
    /// `vote sprout or harvest`: "starting with you, each player votes for
    /// sprout or harvest" (CR 701.38); `count each votes for sprout` counts
    /// the votes.
    Vote(Vec<String>),
    /// `vote return artifact or creature or enchantment card`: "starting
    /// with you, each player votes for an artifact, creature, or
    /// enchantment card in your graveyard. Return each card with the most
    /// votes or tied for most votes to your hand."
    VoteReturn(Filter),
    /// `flip coin`: "flip a coin" (CR 705); what happens if the flip is won
    /// is the next sentence, `if you win the flip, <sentence>`.
    FlipCoin,
    /// `flip 5 coins`: "Flip five coins." (CR 705; no call).
    FlipCoins(u8),
    /// `flip coin until lose`: "flip a coin until you lose a flip"
    /// (Mirror March); `count foreach flip you won` counts the flips won.
    FlipUntilLose,
    /// `flip coin until lose or stop`: "Flip a coin until you lose a flip
    /// or choose to stop flipping. If you lose a flip, Fiery Gambit has no
    /// effect." Then `if won 1 flips, <sentence>`, `if won 2 flips, ...`
    /// (`IfWonFlips`), in order.
    FlipUntilLoseOrStop,
    /// `if won 2 flips, <sentence>`: "If you win two or more flips, ...".
    IfWonFlips(u8, Vec<Sentence>),
    /// `destroy on tails each creature that isnt Demon or Devil or Imp`:
    /// "flip a coin for each creature that isn't a Demon, Devil, or Imp.
    /// Destroy each creature whose coin comes up tails." (Rakdos, the
    /// Showstopper).
    DestroyOnTails(Recipient),
    /// `scramble control of each nonland permanent`: "For each nonland
    /// permanent, choose a player at random. Then each player gains
    /// control of each permanent for which they were chosen. Untap those
    /// permanents." (Scrambleverse).
    ScrambleControl(Recipient),
    /// `put random card from your graveyard onto battlefield if creature
    /// else hand`: "choose a card at random in your graveyard. If it's a
    /// creature card, put it onto the battlefield. Otherwise, put it into
    /// your hand." (Deadbridge Chant).
    RandomGraveyardCard,
    /// `that player reveals 1 card at random from hand then land onto
    /// battlefield else cast free`: "that player reveals a card at random
    /// from their hand. If it's a land card, the player puts it onto the
    /// battlefield. Otherwise, the player casts it without paying its mana
    /// cost if able." (Wild Evocation).
    RevealRandomLandOrCast(Recipient),
    /// `reorder your graveyard`: "reorder your graveyard as you choose"
    /// (Fossil Find).
    ReorderGraveyard,
    /// `search 3 creature card reveal random of different names`: "Search
    /// your library for three creature cards and reveal them. If you
    /// reveal three cards with different names, choose one of them at
    /// random and put that card into your hand. Shuffle the rest into your
    /// library." (Signal the Clans).
    SearchRandomOfDifferent {
        filter: Filter,
        n: u8,
    },
    /// `if any result 10 or higher, <sentence>`: "If any of those results
    /// was 10 or higher, draw a card." (Farideh, Devil's Chosen), after
    /// `whenever you roll dice`.
    IfRolledAtLeast(u32, Vec<Sentence>),
    /// `target opponent sacrifices at random until land`: "target
    /// opponent chooses a permanent they control at random and sacrifices
    /// it. If a nonland permanent is sacrificed this way, repeat this
    /// process." (Tyrant of Discord).
    SacrificeRandomUntilLand(Recipient),
    /// `flip coins with target opponent damaging tails until both heads`:
    /// "You and target opponent each flip a coin. Mana Clash deals 1
    /// damage to each player whose coin comes up tails. Repeat this
    /// process until both players' coins come up heads on the same flip."
    FlipDamageUntilHeads(Recipient),
    /// `look at top 8 exile 4 at random rest top`: "Look at the top eight
    /// cards of your library. Exile four of them at random, then put the
    /// rest on top of your library in any order." (Orcish Librarian).
    LookExileRandom {
        look: u8,
        exile: u8,
    },
    /// `target player reveals 2 cards at random from hand then discards
    /// nonland`: "Target player reveals two cards at random from their
    /// hand, then discards each nonland card revealed this way." (Fall).
    RevealRandomDiscardNonland {
        who: Recipient,
        count: u8,
    },
    /// `if you win the flip, <sentence>`, after `flip coin`.
    IfWonFlip(Vec<Sentence>),
    /// `if you lose the flip, <sentence>`, after `flip coin` (Goblin
    /// Kaboomist).
    IfLostFlip(Vec<Sentence>),
    /// `if heads, <sentence>` after `flip coin`: "If it comes up heads,
    /// ..." (Odds // Ends; no call is made).
    IfFlipHeads(Vec<Sentence>),
    /// `if tails, <sentence>`: "If it comes up tails, ...".
    IfFlipTails(Vec<Sentence>),
    /// `when you win the flip, <sentences>`, `when you lose the flip,
    /// <sentences>` after `flip coin` (Breeches, the Blastmaker): a
    /// reflexive trigger (CR 603.12) on the flip's result, with targets of
    /// its own; `reflexive` is its `WhenYouDo`.
    WhenFlip {
        won: bool,
        reflexive: Box<Effect>,
    },
    /// `clash`: "clash with an opponent" (CR 701.23); what happens if the
    /// clash is won is the next sentence, `if you win, <sentence>`.
    Clash,
    /// `if you win, <sentence>`, after `clash`.
    IfWonClash(Vec<Sentence>),
    /// `draw 2 cards then discard 1 of them`: "Draw two cards, then
    /// discard one of them." (only cards drawn this way).
    DrawDiscardDrawn {
        draw: Num,
        discard: Num,
    },
    /// `target opponent exiles 1 creature they control`: "Target opponent
    /// exiles a creature they control" (the player chooses); `... and
    /// their graveyard`: "... and their graveyard", their whole graveyard
    /// after.
    ExileChosen {
        who: Recipient,
        count: Num,
        filter: Filter,
        graveyard: bool,
        /// `<who> chooses and exiles 1 creature they control`: "Each
        /// opponent chooses a creature they control and exiles it."
        /// (Sothera, the Supervoid), the same effect so worded.
        chooses: bool,
    },
    /// `target opponent chooses creature they control`: "Target opponent
    /// chooses a creature they control." (not targeted); the chosen one is
    /// `that created creature` after it ("Destroy that creature.").
    PlayerChooses {
        who: Recipient,
        filter: Filter,
    },
    /// Permanents chosen for each player and remembered
    /// (`antikythera_core::card::ChooseFor`): `each player chooses each of
    /// artifact, creature, enchantment, planeswalker from among nonland
    /// permanent they control` ("Each player chooses an artifact, a
    /// creature, an enchantment, and a planeswalker from among the
    /// nonland permanents they control"), `each player chooses 3
    /// permanent they control`, `that player chooses up to 2 creature
    /// they control`, `each opponent chooses permanent they control of
    /// each permanent type`, `for each player, you choose creature that
    /// player controls`, `for each player, you choose from among
    /// permanent that player controls each of artifact, ...`, `for each
    /// player, choose creature with power 2 or less that player controls`.
    /// Followed by `the rest` (`Recipient::Rest`) or a filter's
    /// `unchosen`.
    ChooseFor {
        who: Recipient,
        by: ChooseBy,
        /// The one kind chosen, `count` of them (unused with `types`).
        filter: Filter,
        count: Num,
        up_to: bool,
        /// `each of artifact, creature, ...`: one of each card type.
        types: Vec<antikythera_core::card::CardType>,
        /// `of each permanent type`: one `filter` of each permanent type
        /// (CR 110.4).
        each_type: bool,
        /// `from among <filter> they control`.
        among: Option<Filter>,
        /// `any number creature they control with total power 4 or less`:
        /// "any number of creatures they control with total power 4 or
        /// less" (Destined Confrontation).
        total_power: Option<i32>,
    },
    /// `target 1 can't be targeted by opponents this turn`: "Target
    /// creature can't be the target of spells or abilities your opponents
    /// control this turn."; `by spells`: "... can't be the target of
    /// spells this turn."
    CantBeTargeted {
        what: Recipient,
        ban: antikythera_core::card::TargetBan,
    },
    /// After `choose 2 target ...` (the last two targets declared): `that
    /// player chooses one of those targets` ("That player chooses one of
    /// those creatures."), `that player sacrifices one of them of their
    /// choice`, `that player chooses and sacrifices one of those
    /// targets`, `their controller chooses and sacrifices one of them`,
    /// `exile one of those targets` (the controller picks). The picked
    /// one is target `first` after it (`that target 1`), the other `the
    /// other target 2`.
    PickTarget {
        first: usize,
        by_controller: bool,
        act: antikythera_core::card::PickAct,
        wording: antikythera_core::card::PickWording,
    },
    /// `target opponent exiles 2 cards from hand`: "Target opponent exiles
    /// two cards from their hand" (the player chooses); `... from
    /// graveyard`: "from their graveyard".
    ExileFromHand {
        count: Num,
        who: Recipient,
        graveyard: bool,
        /// `... face down` (CR 406.3): "exile a card from your hand face
        /// down" (`exile 1 card from hand face down`, the controller).
        face: antikythera_core::card::ExileFace,
        /// `exile hand face down`: "Exile all cards from your hand face
        /// down."; `target player exiles hand face down`.
        all: bool,
        /// `exile all cards from hand`: "exile all cards from your hand"
        /// where `exile hand` prints "all the cards" (Invasion of
        /// Kaldheim); wording only.
        all_cards: bool,
        /// `that player exiles 1 nonland card from graveyard`: "they exile
        /// a nonland card from their graveyard".
        filter: Option<Filter>,
    },
    /// `exile library face down`: "Exile all cards from your library face
    /// down."; `each player exiles library but bottom 6 face down`: "each
    /// player exiles all but the bottom six cards of their library face
    /// down".
    ExileLibrary {
        who: Option<Recipient>,
        keep: u32,
        face: antikythera_core::card::ExileFace,
        /// `exile library but bottom 1 of each opponent`: "Exile all but
        /// the bottom card of each opponent's library." (Jace, Reality
        /// Sculptor): the same, imperative (wording only).
        of_each: bool,
    },
    /// `target opponent reveals hand exiling nonland card from graveyard
    /// or hand`: "Target opponent reveals their hand. You choose a nonland
    /// card from that player's graveyard or hand and exile it."
    ExileFromGraveyardOrHand {
        who: Recipient,
        filter: Filter,
        /// `... nonland card from hand or graveyard`: "You choose a nonland
        /// card from it or a card from their graveyard. Exile that card."
        /// (Agonizing Remorse): the filter is the hand's only.
        hand_only: bool,
    },
    /// `target opponent reveals hand discarding nonland card`: "Target
    /// opponent reveals their hand. You choose a nonland card from it.
    /// That player discards that card."
    DiscardChosen {
        who: Recipient,
        filter: Option<Filter>,
        /// `target player reveals 3 cards discarding card`: "Target
        /// player reveals three cards from their hand and you choose one
        /// of them. That player discards that card." (Blackmail); `... 3
        /// cards discarding 2 card`: "... You choose two of them. That
        /// player discards those cards." (the count revealed, the number
        /// chosen).
        reveal: Option<(Num, u8)>,
        /// `discarding may ...`: "You may choose ...".
        may: bool,
        /// `look at hand of target player discarding ...`: "Look at
        /// target player's hand" rather than "reveals their hand".
        look: bool,
        /// `reveals hand exiling nonland card`: "You choose a nonland card
        /// from it and exile that card." (`Some(true)`); with `split`
        /// after it, "You choose a nonland card from it. Exile that card."
        /// (`Some(false)`).
        exile: Option<bool>,
        /// `... until this leaves`: "Exile that card until this creature
        /// leaves the battlefield." (CR 610.3; `exile` is `Some`).
        until: bool,
        /// `reveals hand and exiling ...`: "reveals their hand and you
        /// choose ... from it. Exile that card ..." (Brain Maggot); `and
        /// discarding` likewise, "That player discards that card." (Addle).
        and_choose: bool,
        /// `look at hand of target opponent topping card`: "Put that card
        /// on top of that player's library." (Painful Memories) instead of
        /// a discard.
        top: bool,
        /// `reveals hand shuffling card`: "You choose a card from it. That
        /// player shuffles that card into their library." (Perish the
        /// Thought); `reveals hand third nonland card`: "That player puts
        /// that card into their library third from the top." (Lost Hours).
        place: Option<antikythera_core::card::LibraryPlace>,
        /// Wording only: `reveals hand exiling card split they exile` ("You
        /// choose a card from it. That player exiles that card.", Ghastlord
        /// of Fugue; with `may`, "You may choose ... from it. If you do,
        /// that player exiles that card.", Specter's Shriek); `reveals hand
        /// discarding nonland card joined` ("... reveals their hand, you
        /// choose a nonland card from it, then that player discards that
        /// card.", River's Grasp).
        words: HandWords,
    },
    /// `target player chooses a card in hand and discards the rest`:
    /// "Target player chooses a card in their hand and discards the rest."
    /// (Monomania).
    DiscardAllButOne(Recipient),
    /// `transform this`: "transform this creature" (CR 701.27).
    Transform {
        what: Recipient,
    },
    /// `meld with "Midnight Scavengers" into "Chittering Host"`: "if you
    /// both own and control this creature and a creature named Midnight
    /// Scavengers, exile them, then meld them into Chittering Host." (CR
    /// 701.42a); in a triggered ability, an intervening "if" too.
    Meld {
        partner: String,
        into: String,
        /// `... paying {3}{B}{G}`: "if you both own and control Vanille and
        /// a creature named Fang, Fearless l'Cie, you may pay {3}{B}{G}. If
        /// you do, exile them, then meld them into Ragnarok, Divine
        /// Deliverance." (the payment first, then the meld).
        pay: Option<ManaCost>,
    },
    /// `flip this`: "flip this creature", "flip it" (CR 710).
    Flip {
        what: Recipient,
    },
    /// `search basic land card to hand`, `search up to 2 basic land card
    /// to battlefield tapped`, `... to top`: "Search your library for a
    /// basic land card, reveal it, put it into your hand, then shuffle"
    /// (CR 701.19). `reveal` prints "reveal it"; `that card` names the
    /// card that way instead of "it".
    Search {
        filter: Filter,
        count: Num,
        up_to: bool,
        to: antikythera_core::card::SearchTo,
        reveal: bool,
        that_card: bool,
        /// `search basic land card or Gate card ...`: the filter's
        /// alternative printed as its own card noun ("a basic land card or
        /// a Gate card").
        or_card: OrCard,
        /// `its controller may search ...`: another player searches their
        /// own library ("Its controller may search their library for
        /// ..."); `None` is you.
        who: Option<Recipient>,
        /// `<who> may search`: the searcher may choose not to.
        may: bool,
        /// `search library or graveyard ...`: "search your library and/or
        /// graveyard for ... If you search your library this way,
        /// shuffle."
        graveyard: bool,
        /// `card named "Ajani, Valiant Protector"`: "a card named ...".
        name: Option<String>,
        /// `... to battlefield that card then`: the older wording "and put
        /// that card onto the battlefield. Then shuffle." (wording only).
        old: bool,
        /// `... to battlefield tapped those`: a count-sized search's
        /// newer wording, "..., where X is .... Put those cards onto the
        /// battlefield tapped" ("Reveal those cards, put them into your
        /// hand") (wording only).
        those: bool,
        /// Several differently-filtered cards, more zones, `with different
        /// names`, a destination by the found card, and more wordings.
        more: Option<Box<SearchMore>>,
    },
    /// `add {B}{B}`, `add any`: "Add {B}{B}.", "Add one mana of any
    /// color." (CR 106.4).
    AddMana(Vec<Mana>),
    /// `add {R} or {W}`: "Add {R} or {W}." (one, chosen).
    AddManaOneOf(Vec<Mana>),
    /// `add {G} count each Elf you control`: "Add {G} for each Elf you
    /// control."
    AddManaTimes {
        mana: Mana,
        count: Num,
    },
    /// `add chosen color count each 3 artifact sacrificed this way` after
    /// `choose color`: "adds three mana of the chosen color for each
    /// artifact sacrificed this way" (Radiant Lotus), the color the
    /// resolution chose (CR 608.2d), so inside `<player> does` the
    /// controller's choice, not that player's.
    AddManaResolvedColor {
        count: Num,
    },
    /// `add 2 mana any combination`, `add 3 mana any combination of
    /// {R}{G}`, `add 2 mana different colors`: "Add two mana in any
    /// combination of colors.", "... of {R} and/or {G}.", "Add two mana of
    /// different colors."
    AddManaCombination {
        count: Num,
        colors: antikythera_core::mana::ColorSet,
        different: bool,
        /// `add {W}{W} or {W}{U} or {U}{U}`: two mana of two colors, the
        /// combinations listed ("Add {W}{W}, {W}{U}, or {U}{U}.", the
        /// filter lands); the same mana as `add 2 mana any combination
        /// of {W}{U}`. Wording only.
        listed: bool,
    },
    /// `add any 2 and any 2 other`: "Add two mana of any one color and two
    /// mana of any other color."
    AddManaTwoColors(u8),
    /// `add any that land opponent controls could produce`, `add any that
    /// basic land you control could produce`: "Add one mana of any color
    /// that a land an opponent controls could produce." (CR 106.7).
    AddManaLandCould {
        whose: Who,
        basic: bool,
        /// `add any type that ...`: "one mana of any type".
        any_type: bool,
        /// `... that Gate you control could produce` (Plaza of Harmony).
        gate: bool,
        /// `... could produce 3`: "add three mana of that type" (the
        /// `instead` of Incubation Druid).
        times: u8,
    },
    /// `add commander`, `add commander rider counters`, `add commander
    /// rider scry`: "Add one mana of any color in your commander's color
    /// identity." (no mana: the game has no commanders, CR 903.4f), with
    /// Opal Palace's or Path of Ancestry's rider as wording.
    AddManaCommander {
        rider: u8,
    },
    /// `add {R} or {G} count each Raccoon you control` (`each`): "add {R}
    /// or {G} for each Raccoon you control", each mana's color chosen;
    /// `add x {G} or x {W} count where ...`: "Add X {G} or X {W}, where X
    /// is ...", one color chosen for all of it.
    AddManaOneOfTimes {
        mana: Vec<Mana>,
        count: Num,
        each: bool,
    },
    /// `add produced`: in a triggered mana ability, "add one mana of any
    /// type that land produced" (Mana Flare, CR 106.12): a kind of the mana
    /// the tapped permanent made.
    AddManaProduced,
    /// `add exiled color`: "Add one mana of any of the exiled cards'
    /// colors."
    AddManaExiledColors,
    /// `add each color among permanent you control`: "For each color among
    /// permanents you control, add one mana of that color."
    AddManaColorsAmong(Filter),
    /// `add any color among legendary creature or planeswalker you
    /// control`: "Add one mana of any color among legendary creatures and
    /// planeswalkers you control." (`graveyard`: "... among legendary
    /// creature cards in your graveyard").
    AddManaColorAmong {
        filter: Filter,
        graveyard: bool,
    },
    /// `add own color`: "Add one mana of any of this creature's colors."
    AddManaSourceColor,
    /// `double unspent mana`: "Double the amount of each type of unspent
    /// mana you have." (Doubling Cube).
    DoublePool,
    /// `that spell gains haste indefinitely` in a spent-on rider: "it
    /// gains haste" (Hall of the Bandit Lord), for good.
    SpellGainsForever(Vec<Keyword>),
    /// `that spell can't be countered` in a spent-on rider (Boseiju, Who
    /// Shelters All).
    SpellUncounterable,
    /// `target spell can't be countered`: "Target spell can't be
    /// countered." (Vexing Shusher).
    TargetUncounterable(Recipient),
    /// `add each color among exiled cards used to craft`: "For each color
    /// among the exiled cards used to craft this creature, add one mana of
    /// that color." (CR 702.167c; the core `AddManaEachExiledColor`).
    AddManaCraftColors,
    Surveil(Num),
    /// `you surveil 1`: "... and you surveil 1" after another player's
    /// clause (Tell Me What You See), `Surveil` with an explicit "you".
    SurveilYou(Num),
    /// `learn` (CR 701.48): there is no sideboard here, so "you may
    /// discard a card; if you do, draw a card" (CR 701.48a's other
    /// choice; no Lesson card is ever outside the game).
    Learn,
    /// `double this power`, `double target creature power and toughness`:
    /// "double its power until end of turn", "Double target creature's
    /// power and toughness until end of turn" (CR 701.10a-c); with `of`,
    /// `double the power of target creature`: "Double the power of target
    /// creature until end of turn".
    DoublePt {
        to: Recipient,
        toughness: bool,
        of: bool,
        /// `triple ...`: "Triple target creature's power and toughness
        /// until end of turn" (Tifa's Limit Break).
        triple: bool,
        /// `double target creature power x times`: "double target
        /// creature's power X times" (Exponential Growth), each doubling
        /// reading the power the one before left (`Effect::Repeat` with
        /// `exact`).
        times: Option<Num>,
    },
    /// `double the number of +1/+1 counters on this`, `double the number
    /// of each kind of counter on target permanent` (`kind` None) (CR
    /// 701.10e).
    DoubleCounters {
        kind: Option<CounterKind>,
        to: Recipient,
    },
    /// `double your life total`, `double target player life total`,
    /// `double its controller life total` (CR 701.10d).
    DoubleLife {
        who: Recipient,
    },
    /// `your life total becomes half starting`: "your life total becomes
    /// half your starting life total, rounded up" (CR 119.5, The Endstone).
    LifeBecomesHalfStarting {
        who: Recipient,
    },
    /// `your life total becomes 26`, `each player life total becomes
    /// count equal creature they control`, `... becomes starting`,
    /// `... becomes highest`, `... becomes lowest` (CR 119.5).
    LifeBecomes {
        who: Recipient,
        to: antikythera_core::card::LifeTo,
    },
    /// `you win game`: "you win the game" (CR 104.2b).
    WinGame {
        who: Recipient,
    },
    /// `create 3 "..."; if sneak paid, they enter tapped and attacking`
    /// (The Last Ronin's Technique, CR 508.4): only after a sentence
    /// creating tokens, inside `if <condition>,`: the tokens enter tapped
    /// and attacking while the condition holds (compiled as the creation
    /// with an `instead`).
    EnterTappedAttacking,
    /// `you have no maximum hand size for the rest of the game` (CR
    /// 402.2; Spirit Water Revival); `... until your next turn` (Deep
    /// Space Scan).
    NoMaxHandSize {
        who: Recipient,
        until_next_turn: bool,
    },
    /// `maximum hand size reduced by 3 for the rest of the game`: "Your
    /// maximum hand size is reduced by three for the rest of the game."
    /// (Inspired Idea).
    ReduceMaxHandSize(u8),
    /// `choose per opponent land card to play remains`: "For each
    /// opponent, choose a land card that player owns exiled this way. You
    /// may play the chosen cards for as long as they remain exiled."
    /// (Ensign Pavel Chekov).
    ChooseExiledPlay(Filter),
    /// `who` is `None` for the imperative "discard a card".
    Discard {
        count: Num,
        who: Option<Recipient>,
    },
    /// `put 1 card from hand on bottom of library`: "put a card from your
    /// hand on the bottom of your library"; `target opponent puts 1 card
    /// from hand on top of library`: "Target opponent puts a card from
    /// their hand on top of their library". Two or more on top print "in
    /// any order". `who` is `None` for the imperative. With `shuffle`,
    /// `shuffle 1 card from hand into library`: "shuffle a card from your
    /// hand into your library".
    HandToLibrary {
        count: Num,
        who: Option<Recipient>,
        bottom: bool,
        shuffle: bool,
    },
    /// `shuffle graveyard into library` ("Shuffle your graveyard into your
    /// library"), `target player shuffles graveyard into library` ("Target
    /// player shuffles their graveyard into their library"), `shuffle all
    /// creature card from graveyard of target player into library`
    /// ("Shuffle all creature cards from target player's graveyard into
    /// that player's library"), `shuffle cards from hand into library`
    /// ("shuffle the cards from your hand into your library"). `who` is the
    /// subject, `of` the player whose zone it is in the imperative.
    ShuffleZone {
        who: Option<Recipient>,
        of: Option<Recipient>,
        hand: bool,
        /// `hand and graveyard`: "shuffles their hand and graveyard into
        /// their library" (both zones).
        both: bool,
        filter: Option<Filter>,
        cards: bool,
        /// `shuffle this and graveyard into library`: "Shuffle this
        /// artifact and your graveyard into their owner's library."
        /// (Elixir of Immortality): the source goes in too.
        this: bool,
        /// `hand and graveyard and permanents`: "their hand, graveyard,
        /// and all permanents they own" (Sway of the Stars): the
        /// permanents each player owns too.
        permanents: bool,
    },
    Fight {
        a: Recipient,
        b: Recipient,
    },
    /// `those targets each deal toughness damage to the other`: "Each of
    /// those creatures deals damage equal to its toughness to the other."
    /// (Grim Contest): the first two targets of the group.
    ToughnessEachOther(Recipient),
    /// `<what> bites <what>`: "deals damage equal to its power to"; `bites
    /// itself` when `to == source`; `bites twice <what>` is "deals damage
    /// equal to twice its power to".
    Bite {
        source: Recipient,
        to: Recipient,
        twice: bool,
    },
    /// `this becomes 4/4 green Bear artifact creature`, `target creature
    /// becomes Dragon base 4/4`, `this becomes artifact creature`, `this
    /// becomes 2/2 Gargoyle creature with flying indefinitely`.
    Animate {
        to: Recipient,
        types: Vec<CardType>,
        subtypes: Vec<String>,
        /// Its base power and toughness, if it gets new ones.
        pt: Option<(i32, i32)>,
        /// The P/T written `base 5/5`: "with base power and toughness 5/5"
        /// after the types.
        base: bool,
        /// Colors it becomes, if any ("4/4 green Bear artifact creature").
        colors: Vec<Color>,
        /// `with flying`: "a 2/2 Gargoyle creature with flying".
        keywords: Vec<Keyword>,
        /// `indefinitely`: no duration (Opal Caryatid).
        indefinite: bool,
        /// `loses all abilities and becomes green Snake base 1/1`
        /// (Snakeform).
        loses_abilities: bool,
        /// `becomes black Demon in addition`: "in addition to its other
        /// colors and types".
        in_addition: bool,
        /// `target 1 is Spirit in addition`: "It's a Spirit in addition to
        /// its other types" (indefinitely; `with flying` prints "It has
        /// flying and is an Angel ...", `and has no abilities` loses them
        /// last). Wording only.
        is_word: bool,
        /// `this becomes 2/4 Wizard creature with ability { ... }`: "it
        /// becomes a 2/4 Wizard creature with \"Whenever ...\"" (Great
        /// Hall of the Biblioplex): it gains the ability for as long as the
        /// rest lasts (layer 6).
        ability: Option<Box<Ability>>,
        /// `becomes legendary Spider Hero`: "a legendary Spider Hero" (CR
        /// 205.4: added to its supertypes).
        supertype: Option<Supertype>,
        /// `named "Mileva, the Stalwart"`: the name it has instead of its
        /// own (CR 201.1).
        name: Option<String>,
        /// `base 4/4 and gains vigilance`: "with base power and toughness
        /// 4/4 and gains vigilance" (Tenth District Hero); with `is_word`
        /// and not `in_addition`, `and loses other types`, the loss of the
        /// other types printed only as reminder text (Supper for Spiders).
        /// Wording only.
        gains: bool,
        /// `target 1 is 3/3 Robot artifact creature with flying` (with
        /// `is_word`, neither `in addition` nor `and loses other card
        /// types`): "it's a 3/3 Robot artifact creature with flying"
        /// (Brilliance Unleashed), its card types set as `in_addition`
        /// false; wording only.
        bare: bool,
    },
    /// `this becomes blue`, `becomes colorless` (until end of turn).
    BecomeColor {
        to: Recipient,
        colors: Vec<Color>,
        /// `indefinitely`: no duration.
        indefinite: bool,
        /// `target permanent becomes blue in addition`: "becomes blue in
        /// addition to its other colors until end of turn" (Indigo
        /// Faerie).
        in_addition: bool,
    },
    /// `target land becomes Island` (until end of turn); `target land
    /// becomes Forest indefinitely`, with no duration.
    BecomeLandType {
        to: Recipient,
        land: Color,
        indefinite: bool,
    },
    /// `choose creature type`, `choose color`, `choose land type`, `choose
    /// creature type except Wall`: "Choose a creature type." as the effect
    /// resolves, for `of that type` and `becomes that type` after it.
    Choose(ChoiceKind),
    /// `choose land card name for this`: "Choose a land card name." as
    /// the effect resolves, the choice kept as the source permanent's
    /// (`with chosen name` in its statics), as an "as this enters" one.
    ChooseKept(ChoiceKind),
    /// `secretly choose creature type among Human, Merfolk, Goblin`:
    /// "secretly choose Human, Merfolk, or Goblin" (A Killer Among Us):
    /// `ChooseKept`, hidden from the other players (`CardDef::
    /// secret_choice`).
    ChooseSecretly(ChoiceKind),
    /// `wish` ("put a card you own from outside the game into your
    /// hand"), `wish reveal 2 keep 1` ("reveal exactly two cards you own
    /// with different names from outside the game. An opponent chooses one
    /// of them. You put that card into your hand"), `wish search legendary
    /// creature reveal 4 keep 2` (Turtles Forever: from the library and/or
    /// outside the game, the rest shuffled into the library).
    FromOutside {
        reveal: u8,
        keep: u8,
        legendary_creature: bool,
        library: bool,
    },
    /// `wish reveal multicolored card`: "reveal a multicolored card you
    /// own from outside the game and put it into your hand" (Glittering
    /// Wish); `wish reveal card named this` ("reveal a card you own named
    /// Legion Angel from outside the game ..."); `wish reveal Eldrazi card
    /// or exile`: "reveal an Eldrazi card you own from outside the game or
    /// choose a face-up Eldrazi card you own in exile. Put that card into
    /// your hand"; `wish top`: "put a card you own from outside the game on
    /// top of your library" (The Raven's Warning).
    WishCard {
        filter: Option<Filter>,
        exile: bool,
        top: bool,
    },
    /// `each land you control becomes that type`: the type chosen earlier
    /// (until end of turn).
    BecomeChosen {
        to: Recipient,
        /// `becomes that color`.
        color: bool,
        /// `becomes chosen color indefinitely`: "becomes the chosen
        /// color" (Puca's Eye), with no duration.
        indefinite: bool,
    },
    /// `each creature you control gains protection from chosen color`
    /// (until end of turn).
    ProtectionFromChosen {
        to: Recipient,
    },
    /// `target creature gains protection from color of its controller's
    /// choice`: "... the color of its controller's choice until end of
    /// turn" (Pale Wayfarer).
    ProtectionOfControllersChoice {
        to: Recipient,
    },
    /// `target creature becomes color of choice`, `... gains protection
    /// from color of choice`, `target land becomes land type of choice`,
    /// `target land becomes Plains or Island`, `enchanted creature becomes
    /// creature type of choice [except Wall]` (until end of turn): chosen
    /// as the effect resolves.
    OfChoice {
        to: Recipient,
        kind: ChoiceKind,
        protection: bool,
        /// `becomes creature type of choice in addition`: "... in addition
        /// to its other types".
        in_addition: bool,
    },
    YouMay(Vec<Sentence>),
    /// `then repeat x more times`: "Then repeat this process X more times."
    /// (Another Round): everything before it in the ability, then that
    /// many more times (`Effect::Repeat`).
    Repeat(Num),
    /// `repeat this process`, `repeat this process once` (inside a
    /// condition: `if it is land card, repeat this process`): "repeat
    /// this process" (Sin, Spira's Punishment), "repeat this process
    /// once" (Claim Jumper): everything before the sentence holding it in
    /// the ability, done again each time it is reached
    /// (`Effect::RepeatProcessWhile`).
    RepeatProcess {
        once: bool,
        /// `repeat this process any number of times` (after `you may`):
        /// "You may repeat this process any number of times." (Ad
        /// Nauseam). Wording only: a `you may` repeat already asks again
        /// each time it is reached.
        any_number: bool,
    },
    /// `that player may pay {4}`: "that player may pay {4}" (the player
    /// decides and acts); a following `if they do` prints "If the player
    /// does".
    PlayerMay {
        who: Recipient,
        inner: Vec<Sentence>,
        /// `target opponent may have you create 2 "Lander"`: "Target
        /// opponent may have you create two Lander tokens." The player
        /// decides; the effect's controller acts.
        have_you: bool,
    },
    /// `controller of target 1 amasses Goblins count where power of that
    /// target 1`, `that player discovers count where ...`, `target player
    /// discards any number cards chosen then draws ...`: "Its controller
    /// amasses Goblins X, where X is that creature's power." (the player
    /// does what the inner sentence, written for "you", says).
    PlayerDoes {
        who: Recipient,
        inner: Vec<Sentence>,
    },
    /// `any player may pay 5 life`, `any opponent may sacrifice 1 creature
    /// chosen`, `any player may this deals 6 damage to you`: "Any player
    /// may pay 5 life", "any opponent may sacrifice a creature of their
    /// choice", "Any player may have ~ deal 6 damage to them" (each player
    /// in turn order until one does, acting as the one who does it); a
    /// following `if you do` prints "If a player does", `otherwise` "If no
    /// one does".
    AnyPlayerMay {
        opponents: bool,
        inner: Vec<Sentence>,
        /// `any opponent worded they may ...`: the following `if you do`
        /// prints "If they do" (Reservoir Kraken); wording only.
        they: bool,
        /// `any opponent may have you <sentence>`: "Any opponent may have
        /// you put that card into your hand." (Distant Memories): the
        /// player decides, the controller acts; a following `otherwise`
        /// prints "If no player does".
        have_you: bool,
    },
    /// `<clause> unless any player may this deals 4 damage to you`: "...
    /// unless a player has this creature deal 4 damage to them" (the
    /// clause happens if no player does it; `AnyPlayerMay`).
    UnlessAnyPlayer {
        act: Box<Effect>,
        effect: Box<Effect>,
    },
    /// `destroy target permanent unless controller of target 1 may this
    /// deals count equal power damage to you`: "... unless its controller
    /// has Combustion Man deal damage to them equal to his power" (that
    /// player decides, `you` in the act being them; the clause happens
    /// if they don't: `PlayerMay`, then `Otherwise`).
    UnlessPlayer {
        who: Recipient,
        act: Box<Effect>,
        effect: Box<Effect>,
    },
    /// "If this spell was kicked, ..." (CR 702.33c).
    IfKicked(Vec<Sentence>),
    /// `each player puts 1 creature card from graveyard onto battlefield`:
    /// "Each player puts a creature card from their graveyard onto the
    /// battlefield."
    EachPutsFromGraveyard {
        who: Recipient,
        filter: Filter,
        /// `each player returns 2 land card from their graveyard to
        /// battlefield`: "Each player returns two land cards from their
        /// graveyard to the battlefield." (Fall of the Thran): that many
        /// each, printed with "returns"; 1 is Exhume's `puts 1`.
        count: u32,
    },
    /// `for each opponent who can't, you gain 4 life` (after `each
    /// opponent discards 1 card`): the sentence once for each player who
    /// couldn't. `opponent` is the word printed ("opponent" or "player").
    ForEachCouldnt {
        opponent: bool,
        inner: Vec<Sentence>,
    },
    /// `for each creature exiled this way its controller: create 1 "2/2
    /// green Boar creature"`: "For each creature exiled this way, its
    /// controller creates a 2/2 green Boar creature token." The sentence
    /// is written for "you" and done by each object's controller.
    /// `repeat count each blight counters on this, <sentence>`: "for each
    /// blight counter on it, ..." (Rottenmouth Viper): the sentence that
    /// many times.
    RepeatEach {
        times: Num,
        inner: Vec<Sentence>,
    },
    ForEachMovedController {
        verb: antikythera_core::card::ThisWay,
        filter: Filter,
        inner: Vec<Sentence>,
    },
    /// `for each of those targets its controller: <sentence>`: "For each
    /// of those permanents, its controller creates ..." (Soul of
    /// Emancipation): written for "you", done by each legal object
    /// target's controller.
    ForEachTargetController(Vec<Sentence>),
    /// `if target 1 was Human, ...`: "If that creature was a Human, ...";
    /// `if target 1 is Vampire, also ...`: "If it's a Vampire, it also
    /// ..." (the target as it resolves).
    IfTarget(usize, Filter, Vec<Sentence>, TargetCheck),
    /// `if you control Treefolk, draw 1 card`: a static condition,
    /// judged as it resolves. With `also` after the comma (`if that spell
    /// spent 5 mana, also this gains double strike`), "this creature also
    /// gains double strike". `<sentence> if <condition>` prints the
    /// condition last ("Draw a card if you control a creature with a +1/+1
    /// counter on it.").
    IfCondition(StaticCond, Vec<Sentence>, IfWording),
    /// `if kicked, deal 4 damage instead`: the sentence before it happens
    /// unless the condition holds, and these effects happen instead
    /// (CR 608.2c). Always a sentence of its own, after the one it
    /// replaces; an ability word (`label "Hellbent"`) may precede it.
    Instead {
        cond: InsteadCond,
        wording: InsteadWording,
        label: Option<String>,
        effects: Vec<Sentence>,
    },
    /// `pay {2}`, `pay 2 life` (inside `you may`).
    Pay {
        mana: ManaCost,
        life: u32,
        /// `pay {1}{G} any times`: "pay {1}{G} any number of times".
        any_times: bool,
        /// `pay life count equal power of it`: "pay life equal to its
        /// power" (in place of `life`).
        life_count: Option<Num>,
        /// `pay {1} up to 3 times`: "pay {1} up to three times" (with
        /// `any_times`; 0: no limit).
        max_times: u8,
    },
    /// `if you do, ...`: only if the optional action before happened.
    IfYouDo(Vec<Sentence>),
    /// `if you do or you control Dragon, ...`: "If you do or if you
    /// control a Dragon, ..." (Dragon's Disciple): if the optional action
    /// before happened, or the condition holds.
    IfYouDoOr(StaticCond, Vec<Sentence>),
    /// `otherwise, ...`: only if the conditional sentence just before (`if
    /// <condition>, ...`, `if you win, ...`) didn't happen (CR 608.2c).
    Otherwise(Vec<Sentence>),
    /// `copy that spell for each other creature you control the spell
    /// could target`: "copy that spell for each other creature you control
    /// that the spell could target. Each copy targets a different one of
    /// those creatures." (Zada, Hedron Grinder); `... that spell could
    /// target` prints "that spell" (Precursor Golem). `among` is a group.
    /// `copy that spell for one other creature you control that spell
    /// could target` (`one`): "if you control one or more other creatures
    /// that spell could target, choose one of those creatures. Copy that
    /// spell. The copy targets the chosen creature." (Beamsplitter Mage).
    CopyForEachTarget {
        among: Recipient,
        the: bool,
        one: bool,
    },
    /// `when you do, <sentence>`: a reflexive triggered ability (CR
    /// 603.12) with targets of its own, chosen as it triggers.
    WhenYouDo {
        targets: Vec<Target>,
        effects: Vec<Sentence>,
        /// `when you discard nonland card this way, ...`: "When you
        /// discard a nonland card this way, ..." (Glacial Dragonhunt): it
        /// triggers only if a card the resolution discarded matches.
        discarded: Option<Filter>,
        /// `when you search library this way, ...`, `when you put
        /// Equipment onto battlefield this way, ...`: "When you search your
        /// library this way, ..." (Prishe's Wanderings), "When you put one
        /// or more Equipment onto the battlefield this way, ..."
        /// (Gilgamesh): it triggers only if the "this way" check holds.
        when: Option<ThisWayCond>,
        /// `when you discard one or more nonland card this way, ...`:
        /// "When you discard one or more nonland cards this way, ..."
        /// (Seasoned Cryomancer); `that much` in it is the number of them.
        many: bool,
    },
    /// `<clause> unless you pay {2}`, `... unless they pay {2}`: the payer
    /// may pay to stop it.
    UnlessPays {
        payer: Recipient,
        mana: ManaCost,
        life: u32,
        /// `unless that player discards 1 card`: cards the payer
        /// discards, of their choice, as the payment.
        discard: u32,
        /// `unless that player pays waterbend {4}` ("Ward—Waterbend {4}",
        /// CR 701.67a): artifacts and creatures may be tapped for the
        /// generic part.
        waterbend: bool,
        /// `ward discard 1 card at random`: the cards are chosen at
        /// random (CR 701.9b).
        discard_random: bool,
        /// `ward {2}, pay 2 life`: the mana and the life together (else
        /// mana with life is "{1} or 1 life", either).
        both: bool,
        /// `unless you pay 2 energy`: "unless you pay {E}{E}" (CR 107.14),
        /// compiled to `Effect::UnlessPaysCost`.
        energy: u32,
        /// `unless you pay {X} count each other creature you control`:
        /// "unless you pay {1} for each other creature you control"
        /// (Fettergeist), `{X} count equal power`: "{X}, where X is this
        /// creature's power" (Esper Sentinel): X as the effect resolves.
        /// `Num::X` for the spell's own X.
        x: Num,
        effect: Box<Effect>,
    },
    /// A ward cost of any kind, from `Mechanic::WardCost` and
    /// `Mechanic::WardAlts` only (no syntax of its own): "counter it
    /// unless that player pays" one of the alternatives (CR 702.21a).
    UnlessPaysCost {
        payer: Recipient,
        alts: Vec<WardAlt>,
        effect: Box<Effect>,
    },
    /// `<clause> unless they sacrifice nonland permanent or discard 1
    /// card`, `<clause> unless target 1 sacrifices creature`: "unless they
    /// sacrifice a nonland permanent of their choice or discard a card".
    UnlessSacrifices {
        payer: Recipient,
        filter: Filter,
        or_discard: bool,
        /// `unless they discard 1 card else sacrifice creature`: "unless
        /// they discard a card or sacrifice a creature" (wording only).
        discard_first: bool,
        /// `<clause> unless target 1 sacrifices creature else pays 3 life`:
        /// "... or pays 3 life".
        or_life: u32,
        effect: Box<Effect>,
    },
    /// `each opponent may discard 1 card or sacrifice permanent`: "Each
    /// opponent may discard a card or sacrifice a permanent of their
    /// choice."; `... may sacrifice nonland permanent or discard 1 card`
    /// (`sacrifice_first`). Those who do neither are `each opponent who
    /// didn't` after it.
    MayOr {
        who: Recipient,
        sacrifice: Filter,
        sacrifice_first: bool,
    },
    /// `<clause> unless you <clause>`: "sacrifice it unless you discard
    /// a card at random", "... unless you return two Forests you control
    /// to their owner's hand" (the controller may act to stop it).
    UnlessYou {
        act: Box<Effect>,
        effect: Box<Effect>,
    },
    /// "<what> has base power and toughness 4/4 until end of turn".
    SetBasePt {
        to: Recipient,
        power: i32,
        toughness: i32,
    },
    /// `<what> has base power and toughness X`: "... have base power and
    /// toughness X/X until end of turn" (Biomass Mutation).
    SetBasePtVar {
        to: Recipient,
        n: Num,
    },
    /// `target creature becomes green blue Fractal base X plus 1`: "...
    /// becomes a green and blue Fractal with base power and toughness each
    /// equal to X plus 1" (Fractalize): the `Animate` (no P/T of its own,
    /// until end of turn), then base power and toughness `n` (layer 7b),
    /// fixed as it resolves (CR 608.2h).
    AnimateBase {
        animate: Box<Effect>,
        n: Num,
        /// `... becomes Elemental creature with haste size count where
        /// enchantment you control`: "becomes an X/X Elemental creature
        /// with haste until end of turn, where X is the number of
        /// enchantments you control" (Destiny Spinner; `size x`, Chimeric
        /// Staff): one effect, its size in place of a printed P/T, any
        /// keywords and duration allowed.
        xx: bool,
    },
    /// `<what> base pt becomes <num> [and <num>]`: "Its base power and
    /// toughness become equal to Galion's power and toughness until end
    /// of turn", "the base power and toughness of each other creature you
    /// control become equal to Sita Varma's power until end of turn"
    /// (layer 7b, CR 613.4b): the power `power`, the toughness
    /// `toughness` (or `power` again), both fixed as the effect resolves
    /// (CR 608.2h).
    BasePtBecome {
        to: Recipient,
        power: Num,
        toughness: Option<Num>,
    },
    /// `<what> has base power 4` ("has base power 4 until end of turn"),
    /// `<what> base power becomes count equal ...` (`becomes`: "this
    /// creature's base power becomes equal to ...").
    SetBasePower {
        to: Recipient,
        n: Num,
        becomes: bool,
    },
    /// `... becomes 4/4 Spirit artifact creature no longer Equipment`:
    /// "becomes a 4/4 Spirit artifact creature that's no longer an
    /// Equipment" (Haunted Plate Mail): the `Animate`, then the subtype
    /// removed for as long.
    AnimateNoLonger {
        animate: Box<Effect>,
        subtype: String,
    },
    /// `<what> has base toughness 1`: "has base toughness 1 until end of
    /// turn" (Vhati il-Dal, after `or`).
    SetBaseToughness {
        to: Recipient,
        n: Num,
    },
    /// A delayed triggered ability (CR 603.7) about `about`; `trigger_first`
    /// records whether the text puts the trigger before the effects.
    Delayed {
        about: Recipient,
        trigger: Trigger,
        effects: Vec<Sentence>,
        trigger_first: bool,
        /// `when that creature dies this turn` / `when that creature leaves
        /// the battlefield this turn` (CR 603.7c): the trigger is
        /// `Dies(This)` / `Leaves(This)` about the recipient, and ends with
        /// the turn.
        this_turn: bool,
        /// `when it dies this turn`: the same, printed "When it dies this
        /// turn" (wording only).
        it: bool,
        /// How a `when that creature dies this turn` names the target it
        /// is about (wording only).
        dies_word: DiesWord,
        /// `delayed target 1: { when ..., <effects> }; <more>`: a
        /// trigger-first body closed by braces, so the sentences after it
        /// are the spell's, not the delayed trigger's (wording only: both
        /// print the same).
        closed: bool,
        /// The targets its own text declares ("Whenever you attack this
        /// turn, target creature you control gets +1/+1"): the first's
        /// index among the ability's targets and their number. The delayed
        /// ability chooses them as it triggers (CR 603.7), not the ability
        /// that creates it; they must be the ability's last targets.
        own_targets: Option<(usize, usize)>,
    },
    /// A replacement or prevention effect that lasts until end of turn.
    CreateReplacement(Replacement),
    /// `this turn, replace next time each enchantment creature you
    /// control enters: with 2 +1/+1 counter`: "The next time one or more
    /// enchantment creatures you control enter this turn, each enters
    /// with two additional +1/+1 counters on it." (Storyweave): used up by
    /// the first event it applies to.
    CreateReplacementNext(Replacement),
    Rule(RuleKind),
    /// `target player can't play lands this turn`, `... can't cast
    /// creature spells this turn`.
    PlayerRule {
        who: Recipient,
        kind: antikythera_core::card::PlayerRuleKind,
    },
    /// `players can't cast noncreature spell this turn`, `opponents can't
    /// cast instant or sorcery spell during their next turn`, `each player
    /// can't cast creature or planeswalker spell until end of your next
    /// turn`, `target player can't cast noncreature spell until your next
    /// turn` (`CoreEffect::CastBan`).
    CastBan {
        who: Recipient,
        filter: Filter,
        until: antikythera_core::card::BanUntil,
    },
    /// `you can cast only one more spell this turn` (Irencrag Feat).
    OneMoreSpell,
    /// `proliferate` (CR 701.27); `proliferate X times`: "Proliferate X
    /// times." (`count where ...` for X).
    Proliferate {
        times: Option<Num>,
        /// `proliferate twice again`: "proliferate, then proliferate
        /// again" (Roalesk, Apex Hybrid); wording only.
        again: bool,
    },
    /// `the ring tempts you` (CR 701.54): "the Ring tempts you".
    RingTempts,
    /// `become monarch` (CR 725): "you become the monarch".
    BecomeMonarch,
    /// `take initiative` (CR 726): "you take the initiative".
    TakeInitiative,
    /// `venture` (CR 701.49): "venture into the dungeon"; `venture into
    /// undercity`: "venture into Undercity".
    Venture {
        undercity: bool,
    },
    /// `this explores` (CR 701.44); `explores twice`: "explores, then it
    /// explores again".
    Explore {
        what: Recipient,
        twice: bool,
        /// `explores X times`: "it explores X times".
        times: Option<Num>,
    },
    /// `this endures 2`, `that creature endures X` (CR 701.63): "endures
    /// N": N +1/+1 counters on it or an N/N white Spirit token, as its
    /// controller chooses.
    Endure {
        what: Recipient,
        count: Num,
    },
    /// `put 1 +1/+1 counter or loyalty counter on it`: "Put a +1/+1
    /// counter or a loyalty counter on it." (Elspeth Conquers Death): the
    /// first kind on a creature, the second on a planeswalker.
    AddCounterByType {
        creature: CounterKind,
        other: CounterKind,
        to: Recipient,
    },
    /// `they can't phase in`, `it can't phase in`: "Until the end of your
    /// next turn, they can't phase in." (Teferi, Timeless Voyager), "It
    /// can't phase in for as long as you control this Saga." (The Phasing
    /// of Zhalfir): what the last `phases out` phased out stays phased
    /// out for the sentence's duration (CR 702.26a).
    NoPhaseIn {
        what: Recipient,
    },
    /// `target creature phases out` (CR 702.26).
    PhaseOut {
        what: Recipient,
    },
    /// `amass Zombies 2` (CR 701.47): the token is "0/0 black <kind> Army
    /// creature".
    Amass {
        kind: String,
        count: Num,
    },
    /// Mobilize's expansion only: the tokens just created are attacking.
    CreatedAttack,
    /// `created pt count equal power of that target 1 and count equal
    /// toughness of that target 1`, after a `create`: "Its power is equal
    /// to that card's power and its toughness is equal to that card's
    /// toughness." (Ritual of the Returned): the created tokens' base
    /// power and toughness, fixed as it resolves.
    CreatedPt {
        power: Num,
        toughness: Num,
    },
    /// `empower jace 3`: "Empower Jace 3." (needs the token "Jace
    /// planeswalker").
    EmpowerJace {
        count: Num,
    },
    /// Echo's bookkeeping (from its expansion).
    ClearEcho,
    /// `manifest`: "manifest the top card of your library" (CR 701.34).
    Manifest,
    /// `manifest 2`: "manifest the top two cards of your library" (CR
    /// 701.34c).
    ManifestTop(u8),
    /// `play 1 card exiled with this this turn`: "until end of turn, you
    /// may play a card exiled with Raphael" (one of them).
    PlayOneExiledWith,
    /// `choose creature card exiled with this`: "Choose a creature card
    /// exiled with Koh." (the last chosen card, `CountExpr::LastChosen`).
    ChooseLinked(Filter),
    /// `reveal hand of target 1 and exile may nonland card or target 2
    /// until this leaves`: "They reveal their hand. You may exile a
    /// nonland card from their hand or the chosen creature until Cloak
    /// and Dagger leave the battlefield." (CR 610.3).
    ExileHandOrTarget {
        who: Recipient,
        filter: Option<Filter>,
        or: Recipient,
    },
    /// `manifest dread` (CR 701.62).
    ManifestDread,
    /// `manifest one of top 2 rest top or bottom`: "Look at the top two
    /// cards of your library. Manifest one of those cards, then put the
    /// other on the top or bottom of your library." (Write into Being).
    ManifestOneOfTopTwo,
    /// `its controller manifests dread` (CR 701.62a): a player other than
    /// the controller manifests dread.
    /// `manifest dread x times`: "Manifest dread X times" (each a separate
    /// manifest dread); `those creatures` after it are the manifested
    /// permanents.
    ManifestDreadTimes(Num),
    ManifestDreadBy {
        who: Recipient,
    },
    /// `behold Dragon`, `behold 2 Elf`: behold as an effect (CR 701.69a),
    /// "you may behold a Dragon. If you do, ...".
    Behold {
        filter: Filter,
        n: u32,
        /// `reveal Dinosaur card from hand`: "reveal a Dinosaur card from
        /// your hand" (the hand only, never a permanent).
        hand: bool,
    },
    /// `reduce speed of <player>`: "If that opponent's speed is greater
    /// than each other player's speed, reduce that opponent's speed by 1.
    /// This effect can't reduce their speed below 1." (CR 702.179).
    ReduceSpeed {
        who: Recipient,
    },
    /// `dread card to hand`: "put a card you put into your graveyard
    /// this way into your hand" in a "whenever you manifest dread" trigger
    /// (the triggering card).
    DreadCardToHand,
    /// `suspect target creature` (CR 701.60a); `<what> no longer
    /// suspected` (`on` false): "... are no longer suspected".
    Suspect {
        what: Recipient,
        on: bool,
    },
    /// `each opponent blights 1` (CR 701.68a).
    BlightBy {
        who: Recipient,
        n: u32,
    },
    /// `forage` (CR 701.61): exile three cards from your graveyard or
    /// sacrifice a Food.
    Forage,
    /// `become aura`: "it becomes an Aura with enchant creature"
    /// (Lightform).
    BecomeAura,
    /// `manifest and attach this`: "manifest the top card of your library
    /// and attach this enchantment to it" (Lightform).
    ManifestAttach,
    /// `collect evidence 4` (CR 701.59).
    CollectEvidence(u32),
    /// `blight 2` (CR 701.68).
    Blight(u32),
    /// `adapt 2` (CR 701.46).
    Adapt(u32),
    /// `bolster 2` (CR 701.39).
    Bolster(Num),
    /// `monstrosity 3` (CR 701.37): "Monstrosity 3."
    Monstrosity(Num),
    /// Firebending's effect (CR 702.189a), from its expansion: "add N {R}
    /// that lasts until end of combat".
    Firebend(Num),
    /// `keep mana add {R}`: "Add {R}. Until end of turn, you don't lose
    /// this mana as steps and phases end."
    KeepMana(Vec<Sentence>),
    /// `keep red mana this turn`: "Until end of turn, you don't lose
    /// unspent red mana as steps and phases end."
    KeepRedManaThisTurn,
    /// `add 2 mana any combination only to cast legendary spells`: "Add
    /// two mana in any combination of colors. Spend this mana only to
    /// cast legendary spells." (CR 106.6): the mana is restricted.
    SpendOnly {
        inner: Vec<Sentence>,
        restriction: ManaRestriction,
    },
    /// `add {G} spent on Dragon creature spell: you gain 2 life`: "Add
    /// {G}. When you spend this mana to cast a Dragon creature spell, you
    /// gain 2 life."
    SpendRider {
        inner: Vec<Sentence>,
        spells: Filter,
        then: Vec<Sentence>,
        /// Wording only: 0, `spent on`; 1, `when spent on`: "When that
        /// mana is spent to cast a red instant or sorcery spell, ...";
        /// 2, `if spent on`: "If that mana is spent on a creature spell,
        /// ..."; 3, `if any spent on`: "If any of that mana is spent on
        /// ...".
        wording: u8,
    },
    /// `waterbend {2}` (CR 701.67a), inside "unless" or "you may": pay
    /// the mana, artifacts and creatures tapped to help.
    Waterbend(ManaCost),
    /// `earthbend 2` (CR 701.66): "Earthbend 2." `to` is the implicit
    /// "target land you control" the parser declares.
    Earthbend {
        count: Num,
        to: Recipient,
        /// `you earthbend 4` in a delayed trigger ("When that creature
        /// dies this turn, you earthbend 4.", Fatal Fissure): the land is
        /// the delayed ability's own target, chosen as it triggers; `to`
        /// is unused.
        delayed: bool,
    },
    /// `cloak top` (CR 701.58a): "cloak the top card of your library".
    CloakTop,
    /// `cloak top of that player` (CR 701.58a): "cloak the top card of
    /// that player's library" (Etrata, Deadly Fugitive): the card is the
    /// controller's, face down.
    CloakTopOf(Recipient),
    /// `cloak from hand`: "cloak a card from your hand" (Vannifar);
    /// `cloak disguised`: "exile any number of face-up creatures you
    /// control with disguise in a face-down pile, shuffle that pile, then
    /// cloak them" (Expose the Culprit). CR 701.58a.
    Cloak(antikythera_core::card::CloakFrom),
    /// `exile pile this and top 1 then manifest`: "exile it and the top
    /// card of your library in a face-down pile, shuffle that pile, then
    /// manifest those cards" (Jeskai Infiltrator); `exile pile creature
    /// card from graveyard of target player then manifest` (Ghastly
    /// Conscription); `exile pile target nontoken creature you own and top
    /// 2 then cloak tapped` ("... then cloak those cards. They enter
    /// tapped.", Become Anonymous). CR 701.34a, 701.58a.
    ExilePile {
        what: Option<Recipient>,
        graveyard_of: Option<(Recipient, Filter)>,
        top: u8,
        cloak: bool,
        tapped: bool,
    },
    /// `airbend target nonland permanent` (CR 701.65a): "Airbend target
    /// nonland permanent."
    Airbend {
        what: Vec<Recipient>,
    },
    /// `exchange control of 2 target creature`, `exchange control of this
    /// and target nonland permanent` (CR 701.12): "Exchange control of two
    /// target creatures."
    ExchangeControl {
        what: Vec<Recipient>,
    },
    /// `target opponent gains control of target permanent you control`,
    /// `an opponent gains control of this` (CR 613.1b): another player
    /// gains control indefinitely.
    GiveControl {
        of: Recipient,
        to: Recipient,
        /// `... gains control of this and untaps it`: "the attacking player
        /// gains control of this artifact and untaps it" (Contested Game
        /// Ball): the permanent is untapped after.
        untap: bool,
        /// `each player gains control of all nontoken permanent they own`:
        /// "Each player gains control of all nontoken permanents they own."
        /// (Brooding Saurian; CR 613.1b): each permanent goes to its owner.
        they_own: bool,
    },
    /// `exchange life totals with target opponent` (CR 701.12c); a
    /// following `if you do,` prints "If you lost life this way, ...".
    ExchangeLife {
        with: Recipient,
    },
    /// `exchange life total with this power`, `exchange life total of
    /// target opponent with this toughness` (CR 701.12d): "Exchange your
    /// life total with Evra's power.", "Exchange target opponent's life
    /// total with this creature's toughness."
    ExchangeLifePt {
        who: Recipient,
        with: Recipient,
        toughness: bool,
    },
    /// `they can't attack you or planeswalkers this turn`: "they can't
    /// attack you or planeswalkers you control this turn" (Sandswirl
    /// Wanderglyph).
    CantAttackYouThisTurn {
        who: Recipient,
    },
    /// `they can't attack this turn`: "they can't attack this turn" (Peace
    /// in Our Time).
    CantAttackThisTurn {
        who: Recipient,
    },
    /// `owner may top target 1 dealing 2 damage else bottom`: "Its owner
    /// may put it on top of their library. If they do, Clash of Elements
    /// deals 2 damage to them. If they didn't put the card on top of their
    /// library, they put it on the bottom." (the owner decides, CR
    /// 608.2d; compiled to `PlayerMay`, `Otherwise`, and `IfYouDo`).
    OwnerMayTop {
        what: Recipient,
        damage: u32,
    },
    /// `opponents cast only from hand until your next turn`: "Until your
    /// next turn, your opponents can't cast spells from anywhere other than
    /// their hands." (Avatar's Wrath).
    OpponentsCastFromHandOnly,
    /// `you control target opponent during their next turn` (CR 723), `...
    /// during their next combat phase` (`combat_only`).
    ControlPlayer {
        who: Recipient,
        combat_only: bool,
    },
    /// `2 target player cross reveal top card`: "Two target players each
    /// reveal the top card of
    /// their library. They each lose life equal to the mana value of the
    /// card revealed by the other player. Then they each put the card they
    /// revealed into their hand." (Parker Luck).
    CrossReveal {
        who: Recipient,
    },
    /// `2 target player exchange life totals`: "Two target players
    /// exchange life totals." (CR 701.12c).
    ExchangeLifeBetween {
        who: Recipient,
    },
    /// `return all creature card from your graveyard to battlefield`:
    /// "Return all creature cards from your graveyard to the battlefield."
    GraveyardToBattlefield {
        filter: Filter,
        /// `... to battlefield tapped`: "... to the battlefield tapped".
        tapped: bool,
        /// `each player returns each creature card from their graveyard to
        /// battlefield with additional 1 -1/-1 counter`: "Each player
        /// returns each creature card from their graveyard to the
        /// battlefield with an additional -1/-1 counter on it." (Pyrrhic
        /// Revival): each enters with the counters.
        counters: Option<(CounterKind, u32)>,
        /// `put all creature card from all graveyards onto battlefield
        /// under your control`: "Put all creature cards from all
        /// graveyards onto the battlefield under your control." (every
        /// graveyard, under the controller's control).
        all_graveyards: bool,
        /// `return each andlist artifact or creature card ...`: "Return
        /// each artifact and creature card ..." (Fix What's Broken);
        /// wording only.
        each: bool,
        /// `each player returns all creature card from their graveyard not
        /// this way to battlefield`: "each player returns all creature
        /// cards from their graveyard that weren't put there this way to
        /// the battlefield" (Bringer of the Last Gift).
        each_player: bool,
    },
    /// `return all instant or sorcery card from your graveyard to hand`:
    /// "Return all instant and sorcery cards from your graveyard to your
    /// hand."
    GraveyardToHand {
        filter: Filter,
        /// `each player returns all creature card from their graveyard to
        /// hand`: "Each player returns all creature cards from their
        /// graveyard to their hand." (Empty the Catacombs): every
        /// player's graveyard, each card to its owner's hand.
        each_player: bool,
    },
    /// `recruit` (CR 701.70a): "Recruit." `you recruit` prints "you
    /// recruit" (after a trigger naming another player).
    Recruit {
        you: bool,
    },
    /// `support 2` (CR 701.41a): a +1/+1 counter on each of up to N target
    /// creatures, other than the source in a triggered ability (support on
    /// a permanent); the recipients are those targets.
    Support(Vec<Recipient>),
    /// `populate` (CR 701.36).
    Populate,
    /// `harness this`: "Harness The Mind Stone." (its ∞ ability active).
    Harness,
    /// `turn face up exiled card put creature onto battlefield`: "turn the
    /// exiled card face up. If it's a creature card, put it onto the
    /// battlefield under your control." (Clone Shell, Summoner's Egg; CR
    /// 406.3, 607.2a).
    TurnFaceUpExiled,
    /// `turn face up 1 creature you control chosen`: "turn a creature you
    /// control face up" (Bustle): the controller chooses a permanent
    /// matching the filter as it resolves (not targeted) and turns it face
    /// up without paying a cost (CR 708.8).
    TurnFaceUpChosen {
        filter: Filter,
    },
    /// `this gains hexproof from chosen color until end of turn`, `... and
    /// can't be blocked by chosen color creature this turn`: "This
    /// creature gains hexproof from that color until end of turn and
    /// can't be blocked by creatures of that color this turn." (Sungold
    /// Sentinel, after `choose color`): the color chosen as the ability
    /// resolves (CR 608.2d).
    HexproofFromChosenColor {
        to: Recipient,
        unblockable: bool,
    },
    /// `this becomes color of choice and gains hexproof from that color`:
    /// "Until end of turn, Mondo Gecko becomes the color of your choice
    /// and gains hexproof from that color."
    ColorOfChoiceHexproof {
        to: Recipient,
    },
    /// `return those exiled cards to hand`: "return those cards to your
    /// hand" (Ignorant Bliss's delayed trigger): the cards the source
    /// exiled face down, still in exile (CR 607.2a).
    ReturnThoseExiled,
    /// `dig face down 5 them`: "Look at the top five cards of your library.
    /// Exile one of them face down and put the rest on the bottom of your
    /// library in a random order." (Discover the Impossible); `dig face
    /// down 4 then any order`: "look at the top four cards of your
    /// library, exile one face down, then put the rest on the bottom of
    /// your library in any order" (Clone Shell). Hideaway's body (CR
    /// 702.75a, 406.3): the controller chooses the card and may look at it;
    /// it is linked to the source, "the exiled card" (CR 607.2a). "In any
    /// order" is wording only (a random order is one of its orders).
    DigFaceDown {
        count: u32,
        then: bool,
        them: bool,
        any_order: bool,
    },
    /// `end the turn` (CR 724.1).
    EndTurn,
    /// `incubate 2` (CR 701.53): the token is "Incubator". `you incubate
    /// 2` (`you`): "you incubate 2" (Assimilate Essence; wording only).
    /// `incubate 3 x times`: "incubate 3 X times" (Progenitor Exarch),
    /// that many separate incubates (`times`, `Num::N(1)` otherwise).
    Incubate {
        count: Num,
        you: bool,
        times: Num,
    },
    /// `discover 4` (CR 701.57).
    Discover(Num),
    /// `discover again`: "discover again for the same value" in a
    /// "whenever you discover" trigger (the trigger's amount).
    DiscoverAgain,
    /// Modular's "put its +1/+1 counters on [recipient]" (internal).
    /// Soulbond's pairing (internal; CR 702.95a).
    Soulbond {
        triggering: bool,
    },
    MoveSourceCounters {
        to: Recipient,
    },
    /// Cumulative upkeep's payment (internal).
    CumulativeUpkeep(ManaCost),
    CumulativeUpkeepCost(Box<Cost>),
    /// `Ability::CumulativeUpkeepDo`'s payment (internal).
    CumulativeUpkeepDo(Vec<Sentence>),
    /// `target Mount you control becomes saddled`: "... becomes saddled
    /// until end of turn" (CR 702.171b).
    BecomeSaddledTarget {
        what: Recipient,
    },
    /// `this becomes prepared`: "this creature becomes prepared" (CR
    /// 722.3a); not `on`, `target creature becomes unprepared`.
    BecomePrepared {
        what: Recipient,
        on: bool,
    },
    /// `it becomes plotted`: "It becomes plotted." after the card was
    /// exiled (CR 702.170).
    BecomePlotted {
        what: Recipient,
    },
    /// `plot that spell as it resolves`: "exile that spell instead of
    /// putting it into your graveyard as it resolves. If you do, it
    /// becomes plotted." (Lilah, Undefeated Slickshot).
    PlotOnResolve {
        what: Recipient,
    },
    /// `exile it from graveyard with stash counter`: "exile it from their
    /// graveyard with a stash counter on it" (Tinybones, Bauble Burglar);
    /// `exile that card with dream counter as it resolves` (`on_resolve`):
    /// "exile that card with a dream counter on it instead of putting it
    /// into your graveyard as it resolves" (Goliath Daydreamer). The
    /// triggering card or spell only.
    ExileWithCounter {
        what: Recipient,
        kind: antikythera_core::card::CounterKind,
        on_resolve: bool,
    },
    /// `unlock a locked door of <recipient>`, `unlock a locked door of a
    /// Room you control` (`own`), `lock or unlock a door of <recipient>`
    /// (`lock`): a Room's doors as an effect (CR 709.5).
    Door {
        what: Recipient,
        own: bool,
        lock: bool,
    },
    /// `this connives` (CR 701.50).
    Connive {
        what: Recipient,
    },
    /// `target attacking creature connives count where attacking
    /// creature`: "connives X, where X is ..." (CR 701.50e).
    ConniveN {
        what: Recipient,
        n: Num,
    },
    /// `dig 4 take creature card may revealing rest bottom`: "Look at the
    /// top four cards of your library. You may reveal a creature card from
    /// among them and put it into your hand. Put the rest on the bottom of
    /// your library in any order." `dig 3 reveal take all land card rest
    /// graveyard`: "Reveal the top three cards ... Put all land cards
    /// revealed this way into your hand and the rest into your
    /// graveyard." `take card` (no filter) is "Put one of them into your
    /// hand".
    Dig {
        count: Num,
        filter: Option<Filter>,
        optional: bool,
        all: bool,
        rest_graveyard: bool,
        /// "Reveal the top N cards" rather than "Look at".
        reveal_top: bool,
        /// "You may reveal a creature card from among them and put it".
        revealing: bool,
        /// `take 2`, `take any`: up to that many ("Put up to two instant
        /// and/or sorcery cards", "any number of creature cards";
        /// `ANY_NUMBER`); without a filter, exactly that many ("Put two of
        /// those cards into your hand").
        take: u32,
        /// `take X card`: exactly that many, a number expression ("Put X
        /// cards from among them into your hand", Stargaze); `take` unused.
        take_num: Option<Num>,
        /// `take 2 creature card with total mana value 6 or less`: the
        /// cards taken have printed mana values adding up to at most this
        /// ("Put up to two creature cards with total mana value 6 or less
        /// from among them onto the battlefield and the rest ...").
        total_mv: Option<Num>,
        /// `take creature card and land card`: "a creature card and/or a
        /// land card".
        also: Option<Filter>,
        /// `take Angel card and Demon card and Dragon card`: "an Angel
        /// card, a Demon card, and/or a Dragon card" (Kaalia, Zenith
        /// Seeker): one card more after `also`.
        also2: Option<Filter>,
        /// `rest bottom random`: "in a random order".
        random: bool,
        /// `dig 3 then take card rest graveyard`: "look at the top three
        /// cards of your library, then put one of them into your hand and
        /// the rest into your graveyard" (one sentence).
        then: bool,
        /// `take card may top`: "You may put one of those cards back on
        /// top of your library" (it stays there; the rest go).
        top: bool,
        /// `take creature card may onto battlefield [tapped]`: "You may
        /// put a creature card from among them onto the battlefield
        /// [tapped]"; `Some(tapped)`.
        onto: Option<bool>,
        /// `revealing that card`, wording only: "... and put that card
        /// into your hand".
        that_card: bool,
        /// `short`, wording only: "Put one into your hand and the other
        /// ..." (without "of them").
        short: bool,
        /// `reword`, wording only: "two of them" for "two of those cards",
        /// "one of those cards" for "one of them", and "Then put the rest"
        /// after a card revealed and put into your hand.
        reword: bool,
        /// `revealed`, wording only: "and the rest of the revealed cards
        /// into your graveyard" (Kruphix's Insight).
        rest_revealed: bool,
        /// `rest shuffle`: "Then shuffle." (the rest stay in the library).
        shuffle: bool,
        /// `take creature card at random`: "Put a random creature card
        /// from among them ...".
        at_random: bool,
        /// `split land card creature card`: the cards taken that are land
        /// cards go onto the battlefield tapped, the others into the hand
        /// ("Put all land cards revealed this way onto the battlefield
        /// tapped and put all creature cards revealed this way into your
        /// hand."); the second filter names the others.
        split: Option<(Filter, Filter)>,
        /// `among`, wording only, with `take all`: "Put all enchantment
        /// cards from among them into your hand" for "... revealed this
        /// way ...".
        among: bool,
        /// `instead ... if <cond>`: a later sentence changes the dig when
        /// the condition holds (CR 608.2c).
        alt: Option<Box<DigAlt>>,
        /// `dig 2 until take all land card ...`: "Reveal cards from the top
        /// of your library until you reveal two land cards." (the count is
        /// of cards matching the filter).
        until: bool,
        /// `revealing field ...`: the revealed card may go onto the
        /// battlefield instead.
        field: Option<Box<DigField>>,
        /// `then any land card onto battlefield tapped`: after the take, any
        /// number of the cards left matching this go onto the battlefield
        /// (tapped with `true`) before the rest go ("Then put any number of
        /// land cards from among them onto the battlefield tapped and the
        /// rest into your graveyard.").
        second: Option<Box<(Filter, bool)>>,
        /// `take nonland card may exile plotted rest hand`: "You may exile a
        /// nonland card from among them. If you do, it becomes plotted. Put
        /// the rest into your hand." (`rest_hand`: the rest into the hand).
        exile_plot: bool,
        rest_hand: bool,
        /// `rest exile`: "Exile the rest." (Devourer of Destiny).
        rest_exile: bool,
        /// `onto battlefield counters 3 if mana value 3 or less`: "If that
        /// card has mana value 3 or less, it enters with three additional
        /// +1/+1 counters on it." (Turntimber Symbiosis).
        onto_counters: Option<(u8, u32)>,
        /// `onto battlefield tapped else hand`: "If you don't, put a card
        /// from among them into your hand." (Planar Genesis).
        else_hand: bool,
        /// `take creature card may exile rest bottom random`: "You may
        /// exile a creature card from among them. Put the rest on the
        /// bottom of your library in a random order." (Feral Encounter):
        /// the card taken is exiled, the resolution's card ("the exiled
        /// card").
        exile: bool,
        /// `take nonland with mana value at most count ... card may cast
        /// free rest bottom random`: "You may cast a spell from among them
        /// with mana value less than or equal to ... without paying its
        /// mana cost. Put the rest ..." (Cosmic Cube): the card taken is
        /// cast from the library as the effect finishes.
        cast: bool,
        /// `take 2 card cloak rest bottom random`: "cloak two of them" (CR
        /// 701.58a; Hide in Plain Sight).
        cloak: bool,
        /// `dig X until take all creature card into graveyard rest bottom
        /// random`: "Put all creature cards revealed this way into your
        /// graveyard, then put the rest ..." (Old Stickfingers).
        graveyard: bool,
        /// `onto battlefield transform`: "If it's a double-faced card, you
        /// may transform it." after the card is put onto the battlefield
        /// (Nick Fury, Agent of S.H.I.E.L.D.; CR 701.27c).
        transform: bool,
        /// `joined`: the rest in the same sentence as an optional take
        /// onto the battlefield: "Put up to two land cards from among them
        /// onto the battlefield tapped and the rest on the bottom of your
        /// library in a random order." (Expand the Sphere; wording only).
        joined: bool,
        /// `take each type card may exile ...`: "For each card type, you
        /// may exile a card of that type from among them." (`each color`:
        /// "For each of those colors, ... a card of that color from among
        /// the revealed cards", the colors among permanents you control).
        per: Option<antikythera_core::card::DigPer>,
    },
    /// `look at top 3`: "look at the top three cards of your library, then
    /// put them back in any order"; `look at top 3 of target player`:
    /// "... of target player's library, then put them back in any order";
    /// `only` ends after the look ("Look at the top three cards of target
    /// player's library."); with a subject (`by`), that player looks:
    /// `that player looks at top 3 of you` ("That player looks at the top
    /// three cards of your library, then puts them back in any order").
    LookAtTop {
        count: Num,
        of: Option<Recipient>,
        by: Option<Recipient>,
        only: bool,
    },
    /// `piles reveal 5 chosen by opponent` ("Reveal the top five cards of
    /// your library and separate them into two piles. An opponent chooses
    /// one of those piles. Put that pile into your hand and the other into
    /// your graveyard."), `piles look 4 face-down chosen by opponent the
    /// piles` (Riddles in the Dark), `piles reveal 5 separated by
    /// opponent` (Fact or Fiction), `piles look 4 face-down separated by
    /// target opponent` (Fortune's Favor).
    Piles {
        count: Num,
        reveal: bool,
        face_down: bool,
        /// `separated by opponent` (`EachOpponent`: "an opponent") or by
        /// a target; none, the controller.
        separator: Option<Recipient>,
        opponent_chooses: bool,
        /// `the piles`: "one of the piles" rather than "of those piles".
        the_piles: bool,
        /// `one to hand rest bottom` (Truth or Tale), `piles exiled ...
        /// onto battlefield` (Boneyard Parley), `piles exile 3 twice`
        /// (Hostile Negotiations), `piles exile 5 ... play free` (Brilliant
        /// Ultimatum).
        form: antikythera_core::card::PileForm,
    },
    /// `split top 3 into hand, top, bottom` ("Look at the top three cards
    /// of your library. Put one of those cards into your hand, one on top
    /// of your library, and one on the bottom of your library."), `split
    /// top 2 of target opponent into exile then` ("Look at the top two
    /// cards of target opponent's library, then exile one of them."),
    /// `split top 3 reveal opponent into graveyard rest hand` ("Reveal the
    /// top three cards of your library. An opponent chooses one of them.
    /// Put that card into your graveyard and the rest into your hand."):
    /// one card to each destination in turn, chosen; the rest to `rest`
    /// or left in place.
    DigSplit {
        count: Num,
        of: Option<Recipient>,
        reveal: bool,
        opponent: bool,
        piles: Vec<antikythera_core::card::SplitDest>,
        rest: Option<antikythera_core::card::SplitDest>,
        then: bool,
        /// `alternate`: you and a chosen opponent pick in turn ("Then
        /// choose an opponent. They put one on the bottom of your library.
        /// Then you put one into your hand. ...", Memories Returning).
        alternate: bool,
    },
    /// `reveal top card` ("reveal the top card of your library"), `look at
    /// top card` ("look at the top card of your library"), `<who> reveals
    /// top card` ("target player reveals the top card of their library"),
    /// `reveal top card of <who>` ("Reveal the top card of target
    /// opponent's library"): the card is `it` / `that card` after it.
    RevealTop {
        who: Option<Recipient>,
        look: bool,
        of: bool,
    },
    /// `exile until nonland card`: "exile cards from the top of your
    /// library until you exile a nonland card"; `<who> exiles until
    /// nonland card`: "... until they exile a nonland card". The matching
    /// card is `that card` after it.
    ExileUntilCard {
        who: Option<Recipient>,
        filter: Filter,
    },
    /// `exile until total mana value 4`: "Exile cards from the top of
    /// your library until you exile cards with total mana value 4 or
    /// greater."; `each opponent exiles until total mana value 5`: "Each
    /// opponent exiles cards from the top of their library until they
    /// have exiled cards with total mana value 5 or greater this way."
    ExileUntilTotal {
        who: Option<Recipient>,
        total: Num,
        /// `... until total mana value 20 that player`: "until that player
        /// has exiled cards with total mana value 20 or greater" (Tasha's
        /// Hideous Laughter, no "this way"); wording only.
        that_player: bool,
    },
    /// `may cast cards exiled this way this turn free`: "Until end of
    /// turn, you may cast cards exiled this way without paying their mana
    /// costs." (`those`: `may cast those cards this turn free`, "... cast
    /// those cards ..."): every card the resolution exiled, still in
    /// exile, may be cast from there this turn (CR 601.3).
    ///
    /// `may play cards exiled this way next turn`: "Until the end of your
    /// next turn, you may play cards exiled this way." (lands too; the
    /// durations are impulse's); `owner may play cards exiled this way next
    /// turn`: "For each of those cards, its owner may play it until the end
    /// of their next turn." (each card's owner's permission, CR 108.3);
    /// `owner may play cards exiled this way joined remains`, after `<who>
    /// exiles 1 card from hand and`: "... and may play that card for as
    /// long as it remains exiled"; a rider (`Rider`) last.
    MayCastExiled {
        those: bool,
        /// `may cast exiled cards this turn`: "You may cast the exiled
        /// cards this turn." (the cards exiled this way).
        the_exiled: bool,
        /// `may play own and lesser cards exiled this way this turn free`:
        /// "Until end of turn, you may play the card you own exiled this
        /// way and each other card exiled this way with lesser mana value
        /// than it without paying their mana costs." (Triple Triad).
        lesser: bool,
        /// `may cast spells from among them this turn`: "Until end of
        /// turn, you may cast spells from among them." (Apex of Power;
        /// the cards exiled this way, wording only).
        among: bool,
        /// `may play them this turn free`: "You may play them this turn
        /// without paying their mana costs." (Golos, Tireless Pilgrim; the
        /// cards exiled this way, wording only).
        them: bool,
        free: bool,
        play: bool,
        until: antikythera_core::card::PlayUntil,
        owner: bool,
        joined: bool,
        /// `players may play cards exiled this way before next turn`:
        /// "players may play cards they exiled this way" (with `owner`;
        /// the duration printed first by the sentence, Memory Vessel).
        players: bool,
        rider: Option<Rider>,
        /// `may cast red spells from among them this turn`: "You may cast
        /// red spells from among them this turn." (Chandra, Dressed to
        /// Kill), with `among`: only matching cards.
        spells: Option<Filter>,
        /// `may play one of those cards next turn`: "Until the end of your
        /// next turn, you may play one of those cards." (Flameskull);
        /// `may cast one instant or sorcery spell from among those exiled
        /// cards next turn`: "... you may cast an instant or sorcery spell
        /// from among those exiled cards." (Chandra, Hope's Beacon): one
        /// card only, its play ending the others' permissions.
        one: bool,
    },
    /// Casting from among the cards the resolution exiled or revealed
    /// (CR 608.2g): `cast now that card` ("You may cast that card."),
    /// `cast now that card by discarding` ("... by discarding a card
    /// rather than paying its mana cost"), `cast free it with mana value
    /// up to 8` ("You may cast it without paying its mana cost if that
    /// spell's mana value is 8 or less."; `below <count>`: "if the spell's
    /// mana value is less than ..."), `cast free up to 2 spells from among
    /// exiled cards` ("You may cast up to two spells from among the
    /// exiled cards without paying their mana costs."), `cast free any
    /// number instant or sorcery spells from among them`.
    CastAmong {
        words: AmongWords,
        count: Option<u8>,
        filter: Option<Filter>,
        mv: Option<Num>,
        below: bool,
        cost: antikythera_core::card::AmongCost,
    },
    /// `may cast that card this turn`: "You may cast that card this
    /// turn."; `may play that card next turn first`: "Until the end of
    /// your next turn, you may play that card."; `free`: "... without
    /// paying its mana cost"; `it`: "it" for "that card".
    /// `may cast this while exiled`: "You may cast this card for as long
    /// as it remains exiled." (after `exile this from hand` paid).
    MayCastThisFromExile,
    MayPlayCard {
        until: antikythera_core::card::PlayUntil,
        cast: bool,
        free: bool,
        first: bool,
        it: bool,
        /// `may play that card from exile this turn`: "You may play that
        /// card from exile this turn." (Norin, Swift Survivalist; wording
        /// only).
        from_exile: bool,
        /// `remains`: `forever` printed "for as long as it remains exiled"
        /// ("For as long as that card remains exiled, you may cast it"
        /// with `first`); wording only.
        remains: bool,
        /// `owner may play that card remains first`: "For as long as that
        /// card remains exiled, its owner may play it" (the permission is
        /// the card's owner's).
        owner: bool,
        /// `may play exiled card this turn`: "you may play the exiled card
        /// this turn" (Reno and Rude; wording only, the resolution's card
        /// as for "that card").
        exiled: bool,
        /// `may cast exiled nonland card ...`: "the exiled nonland card"
        /// (Black Widow, Super Spy; wording only).
        nonland: bool,
        /// `until end of turn` for `this turn`: "you may cast ... until
        /// end of turn"; `while you control this creature`: "for as long
        /// as you control this creature" rather than the name (wording
        /// only).
        eot: bool,
        /// `any type`: "..., and mana of any type can be spent to cast that
        /// spell"; `costs {2} more`: "A spell cast this way costs {2} more
        /// to cast." (`CastRider`).
        rider: Option<Rider>,
    },
    /// `may cast target Zombie creature card from your graveyard this
    /// turn`: "You may cast target Zombie creature card from your
    /// graveyard this turn." (`play`: "You may play ..."), paying its
    /// costs with the usual timing (CR 601.3).
    MayPlayTarget {
        what: Recipient,
        until: antikythera_core::card::PlayUntil,
        cast: bool,
        /// `may cast this card from graveyard as adventure next turn`:
        /// "you may cast it from your graveyard as an Adventure until the
        /// end of your next turn" (only the Adventure half, CR 715.3).
        adventure: bool,
        /// `owner may play target 1 remains`: "For each of those cards,
        /// its owner may play it for as long as it remains exiled." (the
        /// targets, wherever they went; each card's owner's permission).
        owner: bool,
        /// `remains` for `forever`: "for as long as it remains exiled".
        remains: bool,
        rider: Option<Rider>,
    },
    /// `reveal until nonland card` ("reveal cards from the top of your
    /// library until you reveal a nonland card"), `<who> reveals until
    /// land card` ("... until they reveal a land card"): the matching card
    /// is `that card` after it, the revealed cards `all revealed`.
    RevealUntil {
        who: Option<Recipient>,
        filter: Filter,
        /// `<who> reveals until creature card is revealed`: "That player
        /// reveals cards from the top of their library until a creature
        /// card is revealed. The player puts ..." (Blessed Reincarnation;
        /// wording only).
        passive: bool,
        /// `<who> reveals until creature card worded the player`: the
        /// active wording, the next "puts" naming "The player" (Polymorph;
        /// wording only).
        the_player: bool,
        /// `<who> reveals until 4 land card`: "until they reveal four land
        /// cards" (Mind Funeral): until that many match.
        count: Option<Num>,
    },
    /// `put its counters on <what>` ("put its counters on target creature
    /// you control": the source's, as it last existed), `move all counters
    /// from <what> onto <what>`, `move 1 +1/+1 counter from this onto
    /// <what>` (CR 122.5).
    MoveCounters {
        from: Recipient,
        to: Recipient,
        kind: Option<CounterKind>,
        count: Option<u32>,
        /// `move all counters from this onto ...` written so: "move all
        /// counters from The Ozolith onto target creature" where `put its
        /// counters on` prints "put its counters on" (wording only).
        moved: bool,
    },
    /// `<who> shuffles` ("Then that player shuffles", CR 701.24); `<who>
    /// shuffles library` ("Target player shuffles their library").
    Shuffle {
        who: Recipient,
        library: bool,
        /// `you may have that player shuffle`: "You may have that player
        /// shuffle." (wording only).
        have: bool,
        /// `<who> shuffles the rest` after a reveal-until: "then shuffles
        /// the rest into their library" (Transmogrify; the revealed cards
        /// never left the library, wording only). With `library`: `<who>
        /// shuffles all other revealed`, "then shuffles all other cards
        /// revealed this way into their library" (Polymorph), the same.
        rest: bool,
    },
    /// `if it is land card, <sentence>` ("If it's a land card, ..."), `if
    /// it isnt land card, ...` ("If it isn't a land card"), `if that card
    /// is Goblin card, ...` ("If that card is a Goblin card"), after a
    /// card is revealed or looked at; `card` is whether "card" is written
    /// ("If it's a land, ...").
    IfCard {
        filter: Filter,
        negated: bool,
        card: bool,
        that: bool,
        /// `if it shares creature type with this, ...`: "If it shares a
        /// creature type with this creature, ..." (kinship).
        shares_type: bool,
        /// `if revealed creature card, ...`: "If a creature card is
        /// revealed this way, ..." (the card must have been revealed).
        revealed: bool,
        /// `if exiled instant or sorcery card, ...`: "If an instant or
        /// sorcery card is exiled this way, ..." (the resolution's card, in
        /// exile; Taster of Wares).
        exiled: bool,
        /// `<sentence> if it is <filter>`: the condition printed after
        /// ("You may put that card onto the battlefield if it's a
        /// permanent card with mana value 3 or less.", Matter Reshaper;
        /// wording only).
        after: bool,
        /// `if the token isnt creature, ...` after a token is created:
        /// "If the token isn't a creature, ..." (Ultron, Artificial
        /// Malevolence; the token just created, as it is).
        token: bool,
        then: Vec<Sentence>,
    },
    /// `if you dont, <sentence>` / `if you cant, <sentence>`: "If you
    /// don't, ..." after an optional action ("You may pay {U}. If you
    /// don't, ..."), "If you can't, ..." after one that must happen if it
    /// can ("return a land card from your graveyard to your hand. If you
    /// can't, ..."): only if it didn't happen (CR 608.2c).
    IfYouDont {
        cant: bool,
        then: Vec<Sentence>,
        /// What "don't" names: wording only.
        words: DontWords,
    },
    /// `if you dont put it into hand, <sentence>`: "If you don't put the
    /// card into your hand, ..." after `if it is ...` (an "otherwise").
    IfYouDontPut {
        to: antikythera_core::card::CardDest,
        then: Vec<Sentence>,
        /// `if you dont put it itself into hand`: "If you don't put it
        /// into your hand" (Bucolic Ranch); wording only.
        it: bool,
        /// `if you dont put it onto battlefield this way`: "If you didn't
        /// put a card onto the battlefield this way" (Rulik Mons, Warren
        /// Chief); wording only.
        this_way: bool,
    },
    /// `reveal it`: "reveal it", the card looked at before (`reveal that
    /// card`: "reveal that card").
    RevealIt {
        that: bool,
    },
    /// `draw 1 card and reveal it`: "Draw a card and reveal it." (it is
    /// `it` after).
    DrawReveal,
    /// `draw another card`: "draw another card", a second draw after an
    /// earlier one (Hymn of the Faller's void clause). One card for the
    /// controller, like `draw 1 card`.
    DrawAnother,
    /// `discard it`: "discard it", the card drawn and revealed before.
    DiscardIt,
    /// `put it into hand`, `put that card onto battlefield tapped`, `put
    /// all revealed into hand`, `<who> puts those revealed into
    /// graveyard`, `put the revealed on bottom of library`: the card or
    /// cards revealed or looked at before.
    PutCard {
        what: CardWords,
        to: antikythera_core::card::CardDest,
        who: Option<Recipient>,
        /// `into graveyard of that player`: "into that player's
        /// graveyard" (the card's owner's, where it goes anyway).
        that_player: bool,
        /// `into graveyard of their`: "into their graveyard" (Draugr
        /// Thought-Thief), the same; wording only. With `onto battlefield
        /// under your control`: "onto the battlefield under your control"
        /// (Druidic Satchel; where it goes anyway, CR 110.2a).
        their: bool,
        /// `on bottom of library random`: "in a random order".
        random: bool,
        /// `put that card into hand and the rest on bottom of library
        /// random`: "Put that card into your hand and the rest on the
        /// bottom of your library in a random order." (the other revealed
        /// cards still in the library; `true`: in a random order).
        rest: Option<(antikythera_core::card::CardDest, bool)>,
        /// `onto battlefield tapped and attacking`: "... onto the
        /// battlefield tapped and attacking" (CR 508.4; Raph & Mikey).
        attacking: bool,
    },
    /// `impulse 2 next turn first`: "Exile the top two cards of your
    /// library. Until the end of your next turn, you may play those
    /// cards." `impulse 1 this turn`: "... You may play that card this
    /// turn."; `it` prints "it" for "that card"; `next end step` is "until
    /// your next end step".
    ExilePlayable {
        count: Num,
        until: antikythera_core::card::PlayUntil,
        /// The duration before "you may play".
        first: bool,
        it: bool,
        /// `choose`: "Choose one of them. ... you may play that card."
        choose: bool,
        /// `choose one`: "Choose one." for "Choose one of them." (Chandra,
        /// Flameshaper; wording only).
        choose_one: bool,
        /// `choose then`: "Exile the top two cards of your library, then
        /// choose one of them." (Magmatic Channeler; wording only).
        choose_then: bool,
        /// `of target opponent`: "Target opponent exiles the top card of
        /// their library. You may play that card this turn."
        from: Option<Recipient>,
        /// `from target opponent` rather than `of`: "Exile the top three
        /// cards of target opponent's library." (you exile them).
        possessive: bool,
        /// `this way`: "you may play cards exiled this way".
        this_way: bool,
        /// `remains` for `forever`: "for as long as they remain exiled"
        /// ("For as long as that card remains exiled, you may play it"
        /// with `first`); wording only.
        remains: bool,
        /// `face down`: "... library face down. You may look at and play
        /// those cards" (CR 406.3): only the controller knows them.
        face_down: bool,
        /// `look` with `face down`: "Look at the top two cards of your
        /// library and exile them face down." (the permission then says
        /// "play", not "look at and play"); wording only.
        look_first: bool,
        /// `look those face down`: "... and exile those cards face down"
        /// rather than "them"; wording only.
        look_those: bool,
        /// `look then face down`: "look at the top card of that player's
        /// library, then exile it face down" (Edward Kenway) rather than
        /// "and exile it"; wording only.
        look_then: bool,
        /// `if you control Kavu` at the end: "you may play it if you
        /// control a Kavu", judged whenever the card could be played.
        cond: Option<StaticCond>,
        /// `any type`: "..., and mana of any type can be spent to cast
        /// them".
        rider: Option<Rider>,
        /// `instead count 3 if additional cost paid`: "If this spell's
        /// additional cost was paid, exile the top three cards instead."
        /// after the first sentence (CR 608.2c; Burning Curiosity).
        alt: Option<Box<(InsteadCond, Num)>>,
        /// `by controller of that source`: "Its controller looks at the top
        /// card of that opponent's library and exiles it face down. They
        /// may play that card ..." (that player exiles and may play).
        by: Option<Recipient>,
        /// `spells`: "you may cast spells from among those cards" (cast
        /// only).
        spells: bool,
        /// `while you control this creature`: "for as long as you control
        /// this creature" rather than the name (wording only).
        this_creature: bool,
        /// `equal`: "exile cards equal to <count> from the top of ..."
        /// (Rakdos, the Muscle; wording only).
        equal: bool,
        /// `dig 9`: "look at the top nine cards of ..., exile <count> of
        /// them face down, then put the rest on the bottom of their library
        /// in a random order. You may play the exiled cards ..." (0: none).
        dig: u8,
        /// `dig 3 graveyard`: "... then put the rest into their graveyard"
        /// (Thief of Sanity).
        dig_graveyard: bool,
    },
    /// `exile top 3 cards`: "Exile the top three cards of your library."
    /// (`exile top 1 card`: "the top card"); `each opponent exiles top 1
    /// card`: "Each opponent exiles the top card of their library."
    /// `face down` adds "face down" (CR 406.3: nobody may look at it),
    /// `face down look` "face down and look at it" (the controller may).
    ExileTop {
        count: Num,
        who: Option<Recipient>,
        face: antikythera_core::card::ExileFace,
        /// `exile top 1 card of each player`: "exile the top card of each
        /// player's library" (`who` is the players, printed after).
        of: bool,
        /// `exile top count where ... cards of their`: "exile the top X
        /// cards of their library" (Kotis: the player dealt damage;
        /// wording only).
        their: bool,
    },
    /// `choose one { mode: ... }` as a triggered ability's effect: "When
    /// this creature enters, choose one —" (CR 603.3c).
    Modes(Vec<Mode>),
    /// `choose two { mode: ... }` (three or four unnamed modes) as an
    /// effect: "When this creature enters, choose two —" (CR 700.2d), two
    /// different modes chosen as the ability goes on the stack.
    ModesTwo(Vec<Mode>),
    /// `choose one or more { ... }`, `choose up to 1 { ... }`, `choose one
    /// unchosen { ... }` as a triggered or activated ability's effect.
    ModesOf(ModeHead, Vec<Mode>),
    /// `choose one or more if hand 0 or less { ... }` as a triggered or
    /// activated ability's effect: "choose one. If you have no cards in
    /// hand, choose one or more instead." (Captain James T. Kirk): the
    /// sets of more than one mode only while the condition holds as the
    /// modes are chosen (CR 700.2).
    ModesIf(StaticCond, Vec<Mode>),
    /// `target 1 doesn't untap next untap step`: "It doesn't untap during
    /// its controller's next untap step."; `... next untap steps`: "Those
    /// creatures don't untap during their controllers' next untap steps."
    /// `target player skips next draw step` ("Target player skips their
    /// next draw step"), `target opponent skips next combat phase`, `...
    /// combat phase this turn`.
    SkipNext {
        who: Recipient,
        what: antikythera_core::card::SkipWhat,
        /// `skip next turn` with no subject: "Skip your next turn."
        /// (Magosi, the Waterveil); wording only.
        bare: bool,
    },
    SkipNextUntap {
        to: Recipient,
        steps: bool,
    },
    /// `you take extra turn`: "Take an extra turn after this one."; `target
    /// player takes 2 extra turns`: "Target player takes two extra turns
    /// after this one." (CR 500.7).
    ExtraTurns {
        who: Recipient,
        /// `you take count each coin heads extra turns`: "Take an extra
        /// turn after this one for each coin that comes up heads." (Ral
        /// Zarek).
        n: Num,
        /// `... without power-up`: "During that turn, power-up abilities
        /// can't be activated." (Kang the Conqueror).
        no_powerup: bool,
    },
    /// `after this phase, additional combat phase`: "After this phase,
    /// there is an additional combat phase."; `after this main phase,
    /// additional combat phase then main phase` ("... followed by an
    /// additional main phase"), `after this main phase, 2 additional
    /// combat phases` ("there are two additional combat phases"); the
    /// trailing order `additional combat phase after this phase then main
    /// phase` ("there is an additional combat phase after this phase
    /// followed by an additional main phase", after an `if`). CR 500.8.
    AdditionalPhases {
        combats: u8,
        main: bool,
        /// "After this phase, there is ..." rather than "there is ...
        /// after this phase".
        leading: bool,
        /// "this main phase" rather than "this phase" (wording only).
        main_phase: bool,
    },
    /// `additional end step after this step` ("There is an additional
    /// end step after this step.", CR 500.10), `you get that much additional upkeep
    /// steps after this phase` ("you get that many additional upkeep
    /// steps after this phase"), `that player gets additional upkeep step
    /// after this step`. `who` is wording only.
    ExtraSteps {
        step: Step,
        n: Num,
        after_phase: bool,
        who: Option<Recipient>,
    },
    /// `only land creature can attack during that combat phase` (Bumi,
    /// Unleashed): after `after this phase, additional combat phase`.
    AddedCombatAttackers(Filter),
    /// `that creature can't be regenerated`: "That creature can't be
    /// regenerated this turn."
    CantBeRegenerated {
        to: Recipient,
    },
    /// `the damage can't be prevented`: "The damage can't be prevented."
    /// (this spell's damage, CR 615.12).
    DamageUnpreventable,
    /// `excess damage to its controller instead`: "Excess damage is dealt
    /// to that creature's controller instead." (CR 120.4a).
    ExcessToController,
    /// `this assigns no combat damage this turn`: "This creature assigns
    /// no combat damage this turn."
    AssignsNoCombatDamage {
        to: Recipient,
    },
    /// `target creature blocks this if able`: "Target creature blocks this
    /// creature this turn if able."
    BlocksIfAble {
        blocker: Recipient,
        attacker: Recipient,
    },
    /// `target creature can't block this`: "Target creature can't block
    /// this creature this turn."
    CantBlockThis {
        blocker: Recipient,
        attacker: Recipient,
    },
    /// `<what> gains equip {3} and ability { ... } and loses all other
    /// abilities [indefinitely]`: "it gains equip {3} and \"Equipped
    /// creature gets +3/+3\" and loses all other abilities" (The
    /// Irencrag): its abilities are removed, then these granted (layer 6,
    /// by timestamp), until end of turn or with `indefinitely` for good.
    /// `keeps`: written without `and loses all other abilities` ("he ...
    /// gains \"You may play lands from your graveyard\" and \"You may
    /// play an additional land on each of your turns.\"", Nog, Ambitious
    /// Cadet): only the grants.
    GainsAndLoses {
        to: Recipient,
        abilities: Vec<Ability>,
        indefinite: bool,
        keeps: bool,
    },
    /// `<what> loses all land types [and abilities] [and has ability { ...
    /// }]`: "it loses all land types and abilities and has \"{T}: Add
    /// {C}.\"" (Ultima, Origin of Oblivion): its land types go (layer 4),
    /// then its abilities (layer 6), then it gains the ability (layer 6,
    /// a later timestamp), until end of turn or the sentence's duration.
    LosesLandTypes {
        to: Recipient,
        abilities: bool,
        has: Option<Box<Ability>>,
    },
    /// `<what> gains ability { <ability line> }`: "gains \"...\" until end of
    /// turn".
    GrantAbility {
        ability: Box<Ability>,
        to: Recipient,
    },
    /// `switch pt of target creature`: "Switch target creature's power
    /// and toughness until end of turn."
    SwitchPt {
        to: Recipient,
    },
    /// `target instant or sorcery card from your graveyard gains
    /// flashback`: "Target instant or sorcery card in your graveyard gains
    /// flashback until end of turn. The flashback cost is equal to its
    /// mana cost." (`that_card`, `gains flashback that card`: "... equal
    /// to that card's mana cost.").
    GrantFlashback {
        to: Recipient,
        that_card: bool,
        /// `gains harmonize`: "... gains harmonize until end of turn. Its
        /// harmonize cost is equal to its mana cost."
        harmonize: bool,
        /// `gains flashback {0}`: "... gains flashback {0} until end of
        /// turn" (Archmage's Newt).
        free: bool,
        /// `gains embalm`: "Target creature card in your graveyard gains
        /// embalm until end of turn. The embalm cost is equal to its mana
        /// cost." (Cursecloth Wrappings; CR 702.128a).
        embalm: bool,
    },
    /// `grant graveyard cast to creature cards`: "Creature cards in your
    /// graveyard gain \"You may cast this card from your graveyard\" until
    /// end of turn." (CR 611.2c: the cards there as it resolves).
    GrantGraveyardCast(Filter),
    /// `grant flashback to instant or sorcery cards`: "Each instant and
    /// sorcery card in your graveyard gains flashback until end of turn.
    /// The flashback cost is equal to its mana cost." (Past in Flames).
    GrantFlashbackAll(Filter),
    /// `graveyard cast this turn creature cards by forage finality`:
    /// "Until end of turn, you may cast creature spells from your graveyard
    /// by foraging in addition to paying their other costs. If you cast a
    /// spell this way, that creature enters with a finality counter on
    /// it." (`antikythera_core::card::Effect::GraveCastTurn`).
    GraveCastTurn {
        /// `is Vampire` last: "... and is a Vampire in addition to its
        /// other types" (`GraveRider::subtype`).
        subtype: Option<String>,
        cards: Filter,
        rider: antikythera_core::card::GraveRider,
    },
    /// `until end of turn may look top and play from top lands and
    /// spells`: "Until end of turn, you may look at the top card of your
    /// library any time, and you may play lands and cast spells from the
    /// top of your library." (The Belligerent); `... play from top cards
    /// pay life` (Gwenom): "... and you may play cards from the top of your
    /// library. If you cast a spell this way, pay life equal to its mana
    /// value rather than pay its mana cost." The permission lasts the turn.
    TopPermission(Box<TopPlayAst>),
    /// `loyalty abilities any time this turn of Jace planeswalker you
    /// control`: "Until end of turn, you may activate loyalty abilities of
    /// Jace planeswalkers you control on any player's turn any time you
    /// could cast an instant." (Jace's Machinations).
    LoyaltyAnyTime(Filter),
    /// `loyalty abilities twice this turn of <filter>`: "You may activate
    /// the loyalty abilities of planeswalkers you control twice this turn
    /// rather than only once." (`Effect::LoyaltyTwice`).
    LoyaltyTwice(Filter),
    /// `loyalty abilities again this turn`: "For each planeswalker you
    /// control, you may activate one of its loyalty abilities once this
    /// turn as though none of its loyalty abilities have been activated
    /// this turn." (The Chain Veil).
    LoyaltyAgain,
    /// `may look face-down this turn`: "Until end of turn, you may look at
    /// face-down creatures you don't control any time." (CR 708.5).
    LookFaceDownThisTurn,
    /// `may look remains it` after a face-down exile (`exile top 1 card
    /// face down`, `exile 1 card from hand face down`): "You may look at
    /// it for as long as it remains exiled." (Rogue Class; 1 `that card`:
    /// "... look at that card ...", Hauken's Insight; 2 `those cards`:
    /// "... look at those cards for as long as they remain exiled.",
    /// Jester's Scepter). CR 406.3: the exile's controller may look at
    /// the cards (the exile becomes `ExileFace::Look`).
    MayLookRemains(u8),
    /// `target permanent you control gains protection from artifact or
    /// from color of choice`: "gains protection from artifacts or from the
    /// color of your choice until end of turn" (CR 702.16): the controller
    /// chooses one as it resolves.
    ProtectionOr {
        to: Recipient,
        filter: Filter,
    },
    /// `each land you control gains all basic land types`: "Lands you
    /// control gain all basic land types until end of turn." (layer 4,
    /// CR 305.6: each basic land type's mana ability comes with it).
    AllLandTypes {
        to: Recipient,
    },
    /// `target creature gains all creature types` (`all`), `target
    /// creature loses all creature types`, until end of turn (layer 4).
    CreatureTypes {
        to: Recipient,
        all: bool,
    },
    /// `put land card from hand onto battlefield [tapped]`; `put creature
    /// card and land card from hand onto battlefield`: "a creature card
    /// and/or a land card", one of each (or neither).
    PutFromHand {
        filter: Filter,
        tapped: bool,
        also: Option<Filter>,
        /// `... onto battlefield tapped and attacking` (CR 508.4).
        attacking: bool,
        /// `... onto battlefield blocking that creature`: "you may put a
        /// creature card from your hand onto the battlefield blocking that
        /// creature" (Aetherplasm, CR 509.1: never declared as a blocker;
        /// the triggering attacker becomes blocked by it).
        blocking: bool,
    },
    /// `each opponent gets 1 poison counter`.
    AddPoison {
        count: Num,
        who: Recipient,
    },
    /// `you get 2 energy`: "you get {E}{E}".
    AddEnergy {
        count: Num,
        who: Recipient,
    },
    /// `pay 2 energy`, inside `may`.
    PayEnergy(u32),
    /// `if creature card was exiled this way, <sentence>`, `if the
    /// sacrificed creature was Human, <sentence>`: what the resolution, or
    /// the costs paid for it, did (CR 608.2c).
    IfThisWay(ThisWayCond, Vec<Sentence>),
    /// `it enters tapped and attacking` after `if that card put is ...`:
    /// "If that card is an enchantment card, it enters tapped and
    /// attacking." (CR 508.4): the card the resolution just put onto the
    /// battlefield is tapped and attacking what the source attacks.
    EntersTappedAttacking,
    /// `if excess damage dealt this way, <sentence>`: "If excess damage
    /// was dealt this way, ..." (CR 120.4a).
    /// `if excess damage dealt this way, ...`; `if excess damage dealt to
    /// that permanent this way, ...` (`true`): "If excess damage was dealt
    /// to that permanent this way, ..." (Violent Echoes; wording only).
    IfExcessDamage(Vec<Sentence>, bool),
    /// `put it from graveyard onto battlefield tapped`, after `if you
    /// discard land card this way`: "put it from your graveyard onto the
    /// battlefield tapped" (Silvan Reveler): the card discarded this way,
    /// still in the graveyard (`ChooseAct::DiscardedToBattlefield`).
    PutDiscardedIt,
    /// `exile it from graveyard`, after `if the discarded card was ...`:
    /// "exile it from your graveyard" (Leonardo da Vinci): the card
    /// discarded this way, still in the graveyard
    /// (`ChooseAct::DiscardedToExile`); "that created card" is then the
    /// exiled card.
    ExileDiscardedIt,
    /// `put that card from graveyard into hand`, after `if you graveyarded
    /// ... card this way`: "put that card into your hand" (Enlightened
    /// Confidant): the card this resolution put into the graveyard from
    /// the library (milled or surveilled), still there
    /// (`ChooseAct::MilledToHand`).
    PutMilledThatCardToHand,
    /// `either if that target 1 is with power 2 or less, if you control
    /// other Lizard, <sentence>`: "If that creature's power is 2 or less or
    /// if you control another Lizard, ..."; `either same if you control
    /// Squirrel, if you returned Squirrel card to hand this way, ...`: "If
    /// you control a Squirrel or returned a Squirrel card to your hand this
    /// way, ..." (the subject said once). Each check is a conditional
    /// effect (`IfTarget`, `IfCondition`, `IfThisWay`, `IfYouDo`) with no
    /// sentence of its own; the sentence happens if any holds.
    Either {
        conds: Vec<Effect>,
        then: Vec<Sentence>,
        same: bool,
    },
    /// `tap 1 other untapped Citizen you control chosen`, `exile 2
    /// creature card from your graveyard chosen`, `return up to 2 land you
    /// control chosen`: the controller chooses what to act on.
    ChooseAct {
        act: antikythera_core::card::ChooseAct,
        count: Num,
        up_to: bool,
        filter: Filter,
        /// `MilledToHand` only: "from among them" rather than "from among
        /// the milled cards".
        among_them: bool,
        /// `MilledToHand` only: `from among those cards`, "from among
        /// those cards" (Rick Jones).
        among_those: bool,
        /// `MilledToHand` only: `from among milled this way cards`, "from
        /// among the cards milled this way". With `Choose`: `choose
        /// exactly 2 ...`, "choose exactly two ..." (wording only). With
        /// `GraveyardToBattlefield`: written `put ... from your graveyard
        /// onto battlefield`, "put ... onto the battlefield" (wording only).
        this_way: bool,
        /// `MilledToHand` only: written `return ... from among them to
        /// hand`, "return ... from among them to your hand". With
        /// `AttachToTarget`: `to that target 1`, "to that creature".
        returns: bool,
        /// `target 1 puts all Goblin card from among milled this way cards
        /// into hand chosen`, wording only: "then puts each Goblin card
        /// milled this way into their hand" (every card goes to its
        /// owner's hand; with `all` no one chooses). With
        /// `ReturnFromGraveyard`, `you return up to 2 creature card from
        /// your graveyard to hand chosen`: "Then you return up to two
        /// creature cards ..." (Unseal the Necropolis), `Some(You)`.
        by: Option<Recipient>,
    },
    /// `sacrifice 1 artifact chosen or discard 1 card`: one of these, as
    /// the controller chooses.
    OneOf(Vec<Effect>),
    /// `target creature gains choice of lifelink or indestructible`:
    /// "gains your choice of lifelink or indestructible until end of
    /// turn".
    GrantChoice {
        to: Recipient,
        keywords: Vec<Keyword>,
    },
    /// `discard 2 cards unless you discard creature card`, `that player
    /// discards 2 cards unless they discard land card`.
    DiscardUnless {
        who: Option<Recipient>,
        count: Num,
        filter: Filter,
    },
    /// `discard hand` ("discard your hand"), `discard all cards in hand`
    /// ("discard all the cards in your hand"), `<who> discards all Trap
    /// card` ("discards all Trap cards").
    DiscardAll {
        who: Option<Recipient>,
        filter: Option<Filter>,
        /// With no filter: "all the cards in your hand" rather than "your
        /// hand".
        all_cards: bool,
        /// `discards 1 with that name card`: "discards a card with that
        /// name" (one of them).
        one: bool,
    },
    /// `if they can't, you draw 1 card` (after `that player discards 1
    /// with that name card`): "If they can't, you draw a card."
    /// (`Effect::ForEachCouldnt` for one player). `if the player can't, ...`
    /// (`true`): "If the player can't, they lose 5 life." (Cruel Reality),
    /// wording only.
    IfTheyCant(Vec<Sentence>, bool),
}

/// `<filter> was exiled this way`, `you discarded card this way`, `the
/// sacrificed creature was Human`.
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct ThisWayCond {
    pub verb: antikythera_core::card::ThisWay,
    pub filter: Option<Filter>,
    /// The filter names cards ("a creature card"), not permanents.
    pub card: bool,
    /// "wasn't".
    pub negated: bool,
    pub wording: ThisWayWording,
}

/// How a `ThisWay` is written and printed: "exiled", "sacrificed", ...;
/// a card put into a hand was "returned".
pub fn this_way_word(v: antikythera_core::card::ThisWay) -> &'static str {
    use antikythera_core::card::ThisWay;
    match v {
        ThisWay::Exiled => "exiled",
        ThisWay::Sacrificed => "sacrificed",
        ThisWay::Destroyed => "destroyed",
        ThisWay::Discarded => "discarded",
        ThisWay::Milled => "milled",
        ThisWay::PutInHand => "returned",
        ThisWay::Tapped => "tapped",
        ThisWay::Shuffled => "shuffled",
        ThisWay::Revealed => "revealed",
        ThisWay::PutInGraveyard => "graveyarded",
        ThisWay::Damaged | ThisWay::DamagedPlayer => "damaged",
        ThisWay::PutOntoBattlefield => "put",
        ThisWay::Searched => "searched",
        ThisWay::ExcessDamaged => "excess damaged",
        ThisWay::Countered => "countered",
        ThisWay::Drawn => "drawn",
        ThisWay::PutOnTop => "topped",
        ThisWay::Attached => "attached",
    }
}

/// Whether `StaticCond::ThatPlayer` can hold `c`: a condition whose
/// wording starts "you control", "you have exactly", "you didn't cast" or
/// "you had another", so that it prints for "they" or "that player".
pub fn that_player_cond(c: &StaticCond) -> bool {
    match c {
        StaticCond::YouControl { .. } | StaticCond::HandExactly(_) => true,
        StaticCond::Or(a, b) => {
            matches!(
                (&**a, &**b),
                (StaticCond::HandExactly(_), StaticCond::HandExactly(_))
            )
        }
        StaticCond::Not(a) => matches!(
            &**a,
            StaticCond::CastThisTurn {
                at_least: 1,
                other: false,
                ..
            }
        ),
        // "that player had another land enter the battlefield under their
        // control this turn" (Tunnel Ignus).
        StaticCond::EnteredWith { filter, had: true } => {
            filter.relation == antikythera_core::card::Relation::Other
        }
        _ => false,
    }
}

/// The `ThisWay` a word names. Not `tapped`: "the tapped creature's
/// power" is station's count only, which the engine reads as toughness
/// for a creature that "stations permanents using its toughness"
/// (Tapestry Warden, CR 702.184a); written by hand it would too.
pub fn this_way_verb(w: &str) -> Option<antikythera_core::card::ThisWay> {
    use antikythera_core::card::ThisWay;
    [
        ThisWay::Exiled,
        ThisWay::Sacrificed,
        ThisWay::Destroyed,
        ThisWay::Discarded,
        ThisWay::Milled,
        ThisWay::PutInHand,
        ThisWay::Shuffled,
        ThisWay::Revealed,
        ThisWay::PutInGraveyard,
        ThisWay::Damaged,
        ThisWay::Drawn,
        ThisWay::PutOnTop,
    ]
    .into_iter()
    .find(|v| this_way_word(*v) == w)
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum ThisWayWording {
    /// "If a creature card was exiled this way".
    Was,
    /// `at least one creature card was exiled this way`: "If at least one
    /// creature card was exiled this way" (Soul-Shackled Zombie).
    AtLeastOne,
    /// `at least one Angel card is milled this way`: "If at least one
    /// Angel card is milled this way" (Renegade Reaper), the present
    /// tense.
    AtLeastOneIs,
    /// "If an artifact is destroyed this way".
    Is,
    /// `card is put into exile this way`: "If a card is put into exile
    /// this way" (Corpse Appraiser): `Is` of an exile.
    IsPutIntoExile,
    /// `... is milled this way late`: `Is` printed after the sentence it
    /// governs, "You gain 2 life if a Lesson card is milled this way."
    /// (Sparring Dummy).
    IsLate,
    /// "If you discarded a card this way", "If you put an artifact card
    /// into your hand this way".
    You,
    /// `you discard land card this way`: the present tense, "If you
    /// discard a land card this way" (Silvan Reveler).
    YouNow,
    /// `that player discards artifact card this way`: "If that player
    /// discards an artifact card this way" (Lumengrid Augur): the
    /// discarding player is the target; any card this resolution
    /// discarded counts.
    ThatPlayerNow,
    /// `you returned Squirrel card to hand this way`: "returned a
    /// Squirrel card to your hand this way" (Cache Grab), put into the
    /// hand.
    Returned,
    /// `you return nonland card to hand this way`: the present tense, "If
    /// you return a nonland card to your hand this way" (Vengeful Rebirth).
    ReturnedNow,
    /// `you drew cards this way`: "If you draw one or more cards this way"
    /// (Transcendent Archaic): a card put into the hand, from the library.
    Drew,
    /// `you drew 3 or more cards this way`: "If you draw three or more
    /// cards this way" (Sarek, Federation Ambassador).
    DrewAtLeast(u8),
    /// "If the sacrificed creature was a Human": the noun.
    The(String),
    /// `the sacrificed creature was red late`: `The` printed after the
    /// sentence it governs, "Lyzolda deals 2 damage to any target if the
    /// sacrificed creature was red." (Lyzolda, the Blood Witch).
    TheLate(String),
    /// `the exiled card is mana value 1 or less`: "If the card's mana
    /// value is 1 or less" (Soul Search): the noun; the filter is the
    /// mana value alone.
    TheMv(String),
    /// `that card put is enchantment card`: "If that card is an enchantment
    /// card" (Summoner's Grimoire), about the card just put onto the
    /// battlefield.
    ThatCardIs,
    /// `it put is Equipment`: "If it's an Equipment" (The Invincible Iron
    /// Man), the same check printed with "it".
    ItIs,
    /// `that artifact is graveyarded this way`: "If that artifact is put
    /// into a graveyard this way" (Tuktuk Scrapper, after "destroy target
    /// artifact"): any card the resolution moved so, the target being
    /// the only one; the noun as written.
    ThatIs(String),
    /// `that creature dies this way`: "If that creature dies this way"
    /// (Kalitas, Bloodchief of Ghet, after "Destroy target creature"):
    /// put into a graveyard from the battlefield by the resolution.
    ThatDies(String),
    /// `creature an opponent controls is excess damaged this way`: "If
    /// the creature the opponent controls is dealt excess damage this
    /// way" (The Last Agni Kai, CR 120.4a): `that much` inside is the
    /// excess dealt to the matching permanents.
    IsDealtExcess,
    /// `you exiled 4 or more cards this way [late]`: "if you exiled four
    /// or more cards this way" (Portent of Calamity): at least that many
    /// (no filter); `late` prints it after the sentence it governs.
    YouAtLeast { n: u8, late: bool },
    /// `two cards that share card type were milled this way`: "If two
    /// cards that share a card type were milled this way" (The Tale of
    /// Tamiyo; `ThisWayCond::shared_type`); no filter.
    TwoShareType,
    /// `two cards that share card type are discarded this way`: the
    /// present tense, "If two cards that share a card type are discarded
    /// this way" (Rowdy Crew).
    TwoShareTypeAre,
    /// `two nonland cards that share a color were milled this way`: "If
    /// two nonland cards that share a color were milled this way"
    /// (Sphinx's Tutelage; `ThisWayCond::shared_color`): two of the
    /// objects moved so, each matching the filter, share a color.
    TwoShareColor,
    /// `when many Equipment attached this way, ...`: "When one or more
    /// Equipment become attached to that creature this way, ..." (Thorin,
    /// Mountain-king), after `attach ... to target creature`.
    BecomeAttached,
}

/// How a converge count names the object it reads (`CountExpr::SpentColors`):
/// wording only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpentOf {
    /// "this spell" on an instant or sorcery, "it" otherwise.
    #[default]
    Default,
    /// "this spell".
    Spell,
    /// "this creature".
    Creature,
    /// `colors spent that spell`: "that spell", the spell that triggered
    /// the ability (not converge: it reads that spell, not the source).
    That,
}

/// An exert ability's targets and effects (`Ability::Exert`): a lone
/// `WhenYouDo` sentence holds the targets.
pub fn exert_parts(effects: &[Sentence]) -> (&[Target], &[Sentence]) {
    match effects {
        [s] if s.effects.len() == 1 => match &s.effects[0] {
            Effect::WhenYouDo {
                targets, effects, ..
            } => (targets, effects),
            _ => (&[], effects),
        },
        _ => (&[], effects),
    }
}

/// How `Recipient::Declined` names its players.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub struct Declined {
    /// "each player who ..." rather than "each opponent who ...".
    pub player: bool,
    pub tense: DeclinedTense,
    /// `each opponent who didn't sacrifice or discard`: "...
    /// who didn't sacrifice a permanent or discard a card this way".
    pub tail: bool,
}

/// "didn't", "doesn't", or "can't".
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum DeclinedTense {
    Didnt,
    Doesnt,
    Cant,
    /// "each player who does": those who did (`Recipient::Accepted`).
    Does,
}

impl Declined {
    /// The words after "who": "didn't", "doesn't", "can't", or "didn't
    /// sacrifice a permanent or discard a card this way".
    pub fn verb(self) -> &'static str {
        match (self.tense, self.tail) {
            (DeclinedTense::Didnt, true) => {
                "didn't sacrifice a permanent or discard a card this way"
            }
            (DeclinedTense::Didnt, false) => "didn't",
            (DeclinedTense::Doesnt, _) => "doesn't",
            (DeclinedTense::Cant, _) => "can't",
            // `each player who discarded` (Borderland Explorer).
            (DeclinedTense::Does, true) => "discarded a card this way",
            (DeclinedTense::Does, false) => "does",
        }
    }
}

impl Effect {
    /// The sentence a check `Effect::Either` joins says, if this is one.
    pub fn either_body_mut(&mut self) -> Option<&mut Vec<Sentence>> {
        match self {
            Effect::IfTarget(_, _, inner, _)
            | Effect::IfCondition(_, inner, IfWording::Lead)
            | Effect::IfThisWay(_, inner)
            | Effect::IfYouDo(inner) => Some(inner),
            _ => None,
        }
    }
}

/// `Ability::ActivatedOr`'s second cost: `cost` with its last part (a
/// sacrifice, a discard, or life) replaced by `other` (one such part).
/// `None` when either isn't of that shape.
pub fn or_cost_second(cost: &Cost, other: &Cost) -> Option<Cost> {
    fn part_only(c: &Cost) -> Option<CostItem> {
        let [item] = c.order.as_slice() else {
            return None;
        };
        let bare = Cost {
            order: c.order.clone(),
            sacrifice: c.sacrifice.clone(),
            chosen: c.chosen,
            discard: c.discard,
            discard_filter: c.discard_filter.clone(),
            discard_random: c.discard_random,
            life: c.life,
            ..Cost::default()
        };
        (matches!(
            item,
            CostItem::Sacrifice | CostItem::Discard | CostItem::Life
        ) && bare == *c)
            .then_some(*item)
    }
    // "{3}, {T} or {U}, {T}: ..." (Crystal Shard): two whole costs of mana
    // and {T}, the second the other ability's.
    let mana_tap = |c: &Cost| {
        c.order.first() == Some(&CostItem::Mana)
            && *c
                == Cost {
                    mana: c.mana.clone(),
                    tap: c.tap,
                    order: c.order.clone(),
                    ..Cost::default()
                }
    };
    if mana_tap(cost) && mana_tap(other) {
        return Some(other.clone());
    }
    part_only(other)?;
    let mut out = cost.clone();
    match out.order.pop()? {
        CostItem::Sacrifice => {
            out.sacrifice = None;
            out.chosen = antikythera_core::card::ChosenCost::default();
        }
        CostItem::Discard => {
            out.discard = 0;
            out.discard_filter = None;
            out.discard_random = false;
        }
        CostItem::Life => out.life = 0,
        _ => return None,
    }
    if other.sacrifice.is_some() {
        if out.sacrifice.is_some() {
            return None;
        }
        out.sacrifice.clone_from(&other.sacrifice);
        out.chosen = other.chosen;
    }
    if other.discard > 0 {
        if out.discard > 0 {
            return None;
        }
        out.discard = other.discard;
        out.discard_filter.clone_from(&other.discard_filter);
        out.discard_random = other.discard_random;
    }
    out.life += other.life;
    out.order.extend(other.order.iter().copied());
    Some(out)
}

/// The targets a cost change looks for (`Ability::CostChange::target`):
/// `that target this`, `that target you or <filter>`, `that target
/// <filter>`, `for each target [<filter>]` (none of `this`, `you`,
/// `filter`: any target).
#[derive(Clone, Eq, PartialEq, Debug, Default)]
pub struct CostTarget {
    pub this: bool,
    pub you: bool,
    pub filter: Option<Filter>,
    pub each: bool,
}
